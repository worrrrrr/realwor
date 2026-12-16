//! Tool registry and registration-time permission metadata.
//!
//! Tools themselves are permission-unaware: agent-core's [`Tool`] contract
//! says the runtime must check [`PermissionPolicy`](realwor_agent_core::PermissionPolicy)
//! before calling [`Tool::call`]. The runtime therefore pairs every registered
//! tool with a [`ToolPermission`] plan that turns a concrete tool call
//! (arguments included) into the permission requests the policy must allow.
//!
//! # Enforcement invariant
//!
//! For every tool call the runtime:
//!
//! 1. looks the tool up by name; an unknown name never reaches a tool;
//! 2. asks the registered [`ToolPermission`] for the required
//!    [`PermissionRequest`]s;
//! 3. evaluates every request with the policy and invokes the tool only if all
//!    requests are allowed (and re-checks that no deny rule appeared after a
//!    user approval — see [`AgentRuntime`](crate::AgentRuntime));
//! 4. if the plan returned no requests, still obtains a baseline policy
//!    decision (a read of the workspace root), so no tool is invoked without a
//!    policy decision;
//! 5. treats a malformed permission plan, a policy denial and a failed user
//!    approval as "do not run the tool".
//!
//! The baseline decision is an allow in normal modes (reads inside the
//! workspace are auto-allowed) unless a deny rule matches. It is not a
//! substitute for a real plan: a tool registered with [`NoPermissionRequired`]
//! (or [`ToolRegistry::register_without_permissions`]) is declared by the
//! integrator to perform no operation covered by the policy (no filesystem
//! access, no command execution). That declaration is trusted configuration
//! and is not verified by the runtime. The runtime can guarantee only that
//! every *declared* requirement was allowed; a plan that omits a path or
//! program the tool actually touches is an integration bug. Register every
//! tool that can access paths, processes or the network with a plan covering
//! its arguments.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use realwor_agent_core::{
    AgentError, Capability, PermissionRequest, RunId, Tool, ToolCallId, ToolSpec,
};

/// Information about one model-requested tool call, handed to a
/// [`ToolPermission`] so it can derive the permission requests for the call.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolCallInfo {
    /// Run that requested the call.
    pub run_id: RunId,
    /// Model-supplied call id (shared with the resulting tool result).
    pub call_id: ToolCallId,
    /// Registered tool name.
    pub name: String,
    /// Arguments as parsed from the model's JSON.
    pub arguments: serde_json::Value,
    /// Canonical workspace root of the run's permission policy. Resolvers may
    /// use it as the default working directory or path for optional arguments.
    pub workspace_root: PathBuf,
}

/// Error returned when required permissions cannot be derived from a tool
/// call's arguments.
///
/// The runtime fails closed: the tool is not invoked and the model receives an
/// error tool result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PermissionSpecError {
    message: String,
}

impl PermissionSpecError {
    /// Create an error with a human-readable explanation.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    /// The explanation.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for PermissionSpecError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for PermissionSpecError {}

/// Derives the permission requests that must be allowed before a tool call may
/// execute.
///
/// Implementations are trusted runtime configuration, not model output. They
/// should inspect every argument that can influence file or command access and
/// return a request for each distinct target. Returning an empty list declares
/// that the call needs no policy-governed access beyond the runtime's baseline
/// decision (see the module docs); an error makes the runtime deny the call.
pub trait ToolPermission: Send + Sync {
    /// Permission requests required for `call`, in evaluation order.
    fn permission_requests(
        &self,
        call: &ToolCallInfo,
    ) -> Result<Vec<PermissionRequest>, PermissionSpecError>;
}

/// Declares that a tool performs no policy-governed operation (no filesystem
/// read/write, no command execution). Its plan yields no requests; the runtime
/// still obtains a baseline policy decision (a read of the workspace root)
/// before invoking the tool. This is a trust declaration: only use it for
/// tools that cannot touch files, processes or the network.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoPermissionRequired;

impl ToolPermission for NoPermissionRequired {
    fn permission_requests(
        &self,
        _call: &ToolCallInfo,
    ) -> Result<Vec<PermissionRequest>, PermissionSpecError> {
        Ok(Vec::new())
    }
}

/// A permission plan backed by a closure.
///
/// Use this for tools whose mapping from arguments to permission requests is
/// not a simple path or command shape.
pub struct FnPermission<F>(F);

impl<F> FnPermission<F>
where
    F: Fn(&ToolCallInfo) -> Result<Vec<PermissionRequest>, PermissionSpecError> + Send + Sync,
{
    /// Wrap a permission-resolving closure.
    pub fn new(resolver: F) -> Self {
        Self(resolver)
    }
}

impl<F> ToolPermission for FnPermission<F>
where
    F: Fn(&ToolCallInfo) -> Result<Vec<PermissionRequest>, PermissionSpecError> + Send + Sync,
{
    fn permission_requests(
        &self,
        call: &ToolCallInfo,
    ) -> Result<Vec<PermissionRequest>, PermissionSpecError> {
        (self.0)(call)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MissingPath {
    /// A missing or null field is an error.
    Error,
    /// A missing or null field produces no request.
    Skip,
}

/// Permission plan for tools with path arguments.
///
/// Each configured argument field may hold a single path string or an array of
/// path strings; every path becomes one [`PermissionRequest`] with the plan's
/// capability (`Read` or `Write`). The policy resolves relative paths against
/// the workspace root, canonicalizes existing components and applies deny-wins
/// exactly as for any other request.
///
/// Missing fields are an error by default. [`PathPermission::workspace_default`]
/// substitutes the workspace root (useful for tools whose `path` argument
/// defaults to the workspace) and [`PathPermission::optional`] skips the field
/// instead.
#[derive(Clone, Debug)]
pub struct PathPermission {
    capability: Capability,
    fields: Vec<String>,
    missing: MissingPath,
    workspace_default: bool,
    reason: Option<String>,
}

impl PathPermission {
    fn new(capability: Capability, field: impl Into<String>) -> Self {
        Self {
            capability,
            fields: vec![field.into()],
            missing: MissingPath::Error,
            workspace_default: false,
            reason: None,
        }
    }

    /// Require [`Capability::Read`] on the path in `field` (for example `path`).
    pub fn read(field: impl Into<String>) -> Self {
        Self::new(Capability::Read, field)
    }

    /// Require [`Capability::Write`] on the path in `field` (for example `path`).
    pub fn write(field: impl Into<String>) -> Self {
        Self::new(Capability::Write, field)
    }

    /// Add another argument field holding paths for the same capability. All
    /// fields are evaluated in the order they were added.
    pub fn with_field(mut self, field: impl Into<String>) -> Self {
        self.fields.push(field.into());
        self
    }

    /// Substitute the workspace root when the (first) field is missing or
    /// `null`, instead of reporting an error. Useful for tools where `path`
    /// defaults to the workspace, such as `list_dir`, `glob` and `grep`.
    pub fn workspace_default(mut self) -> Self {
        self.missing = MissingPath::Skip;
        self.workspace_default = true;
        self
    }

    /// Skip the request when the field is missing or `null` instead of
    /// reporting an error.
    pub fn optional(mut self) -> Self {
        self.missing = MissingPath::Skip;
        self.workspace_default = false;
        self
    }

    /// Attach a human-readable reason shown on approval prompts.
    pub fn with_reason(mut self, reason: impl Into<String>) -> Self {
        self.reason = Some(reason.into());
        self
    }

    fn request_for(&self, path: impl Into<PathBuf>) -> PermissionRequest {
        let request = match self.capability {
            Capability::Read => PermissionRequest::read_path(path),
            Capability::Write => PermissionRequest::write_path(path),
            // `PathPermission` is only constructed for Read/Write above.
            Capability::Execute => unreachable!("PathPermission never holds Execute"),
        };
        match &self.reason {
            Some(reason) => request.with_reason(reason.clone()),
            None => request,
        }
    }
}

impl ToolPermission for PathPermission {
    fn permission_requests(
        &self,
        call: &ToolCallInfo,
    ) -> Result<Vec<PermissionRequest>, PermissionSpecError> {
        let mut requests = Vec::new();
        for field in &self.fields {
            match call.arguments.get(field) {
                None | Some(serde_json::Value::Null) => match self.missing {
                    MissingPath::Error => {
                        return Err(PermissionSpecError::new(format!(
                            "tool `{}` is missing required path argument `{field}`",
                            call.name
                        )));
                    }
                    MissingPath::Skip => {
                        if self.workspace_default {
                            requests.push(self.request_for(call.workspace_root.clone()));
                        }
                    }
                },
                Some(serde_json::Value::String(path)) => {
                    requests.push(self.request_for(PathBuf::from(path)));
                }
                Some(serde_json::Value::Array(items)) => {
                    for item in items {
                        let Some(path) = item.as_str() else {
                            return Err(PermissionSpecError::new(format!(
                                "tool `{}` argument `{field}` must contain only path strings",
                                call.name
                            )));
                        };
                        requests.push(self.request_for(PathBuf::from(path)));
                    }
                }
                Some(other) => {
                    return Err(PermissionSpecError::new(format!(
                        "tool `{}` argument `{field}` must be a path string or an array of paths, found {other}",
                        call.name
                    )));
                }
            }
        }
        Ok(requests)
    }
}

/// Permission plan for tools that execute a program.
///
/// The plan reads the program name, argument array and working directory from
/// the configured argument fields. A missing argument array means no arguments
/// and a missing working directory defaults to the workspace root. Tools that
/// embed the program differently (for example a tool whose command is a
/// `program` string) can rename the fields with
/// [`CommandPermission::with_fields`].
///
/// The resulting [`PermissionRequest::execute`] is evaluated like any other
/// request: `ReadOnly` denies it, `WorkspaceWrite` asks the user and
/// `FullAccess` allows it (unless a deny rule matches). Command rules are a
/// usability feature, not a sandbox; see the agent-core permission docs.
#[derive(Clone, Debug)]
pub struct CommandPermission {
    program_field: String,
    args_field: String,
    cwd_field: String,
    reason: Option<String>,
}

impl Default for CommandPermission {
    fn default() -> Self {
        Self::new()
    }
}

impl CommandPermission {
    /// Plan reading `program`, `args` and `cwd` from the arguments.
    pub fn new() -> Self {
        Self {
            program_field: "program".into(),
            args_field: "args".into(),
            cwd_field: "cwd".into(),
            reason: None,
        }
    }

    /// Read the program, arguments and working directory from custom fields.
    pub fn with_fields(
        mut self,
        program_field: impl Into<String>,
        args_field: impl Into<String>,
        cwd_field: impl Into<String>,
    ) -> Self {
        self.program_field = program_field.into();
        self.args_field = args_field.into();
        self.cwd_field = cwd_field.into();
        self
    }

    /// Attach a human-readable reason shown on approval prompts.
    pub fn with_reason(mut self, reason: impl Into<String>) -> Self {
        self.reason = Some(reason.into());
        self
    }
}

impl ToolPermission for CommandPermission {
    fn permission_requests(
        &self,
        call: &ToolCallInfo,
    ) -> Result<Vec<PermissionRequest>, PermissionSpecError> {
        let program = match call.arguments.get(&self.program_field) {
            Some(serde_json::Value::String(program)) if !program.trim().is_empty() => {
                program.clone()
            }
            Some(serde_json::Value::String(_)) => {
                return Err(PermissionSpecError::new(format!(
                    "tool `{}` argument `{}` must be a non-empty program",
                    call.name, self.program_field
                )));
            }
            Some(_) => {
                return Err(PermissionSpecError::new(format!(
                    "tool `{}` argument `{}` must be a program string",
                    call.name, self.program_field
                )));
            }
            None => {
                return Err(PermissionSpecError::new(format!(
                    "tool `{}` is missing required program argument `{}`",
                    call.name, self.program_field
                )));
            }
        };
        let args = match call.arguments.get(&self.args_field) {
            None | Some(serde_json::Value::Null) => Vec::new(),
            Some(serde_json::Value::Array(items)) => {
                let mut args = Vec::with_capacity(items.len());
                for item in items {
                    let Some(arg) = item.as_str() else {
                        return Err(PermissionSpecError::new(format!(
                            "tool `{}` argument `{}` must contain only strings",
                            call.name, self.args_field
                        )));
                    };
                    args.push(arg.to_owned());
                }
                args
            }
            Some(_) => {
                return Err(PermissionSpecError::new(format!(
                    "tool `{}` argument `{}` must be an array of strings",
                    call.name, self.args_field
                )));
            }
        };
        let cwd = match call.arguments.get(&self.cwd_field) {
            None | Some(serde_json::Value::Null) => call.workspace_root.clone(),
            Some(serde_json::Value::String(cwd)) if !cwd.trim().is_empty() => PathBuf::from(cwd),
            Some(serde_json::Value::String(_)) => {
                return Err(PermissionSpecError::new(format!(
                    "tool `{}` argument `{}` must be a non-empty working directory",
                    call.name, self.cwd_field
                )));
            }
            Some(_) => {
                return Err(PermissionSpecError::new(format!(
                    "tool `{}` argument `{}` must be a working directory string",
                    call.name, self.cwd_field
                )));
            }
        };
        let request = PermissionRequest::execute(program, args, cwd);
        let request = match &self.reason {
            Some(reason) => request.with_reason(reason.clone()),
            None => request,
        };
        Ok(vec![request])
    }
}

/// Combines several permission plans; their requests are concatenated in order.
///
/// Use this when one tool needs more than a path or a command, for example a
/// tool that both reads one path and executes a command.
#[derive(Default)]
pub struct PermissionList {
    plans: Vec<Box<dyn ToolPermission>>,
}

impl PermissionList {
    /// Create an empty list, which declares no requirements beyond the
    /// runtime's baseline policy decision.
    pub fn new() -> Self {
        Self::default()
    }

    /// Append a plan.
    pub fn push(mut self, plan: impl ToolPermission + 'static) -> Self {
        self.plans.push(Box::new(plan));
        self
    }
}

impl ToolPermission for PermissionList {
    fn permission_requests(
        &self,
        call: &ToolCallInfo,
    ) -> Result<Vec<PermissionRequest>, PermissionSpecError> {
        let mut requests = Vec::new();
        for plan in &self.plans {
            requests.extend(plan.permission_requests(call)?);
        }
        Ok(requests)
    }
}

/// A tool registered with the [`ToolRegistry`].
pub struct RegisteredTool {
    tool: Arc<dyn Tool>,
    permission: Box<dyn ToolPermission>,
}

impl RegisteredTool {
    /// The tool implementation.
    pub fn tool(&self) -> &Arc<dyn Tool> {
        &self.tool
    }

    /// Derive the permission requests required for one call. The runtime fills
    /// in the run/tool-call correlation fields; callers constructing requests
    /// only need the capability and target.
    pub fn permission_requests(
        &self,
        call: &ToolCallInfo,
    ) -> Result<Vec<PermissionRequest>, PermissionSpecError> {
        self.permission.permission_requests(call)
    }
}

/// Name-indexed collection of tools plus their permission plans.
///
/// The registry advertises specs to the model in sorted name order so requests
/// are deterministic.
#[derive(Default)]
pub struct ToolRegistry {
    entries: BTreeMap<String, RegisteredTool>,
}

impl ToolRegistry {
    /// Create an empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a tool with its permission plan.
    ///
    /// The registry key is the tool's [`ToolSpec::name`]. Empty names and
    /// duplicate names are rejected so a second registration can never silently
    /// replace a tool (and its permission plan).
    pub fn register(
        &mut self,
        tool: Arc<dyn Tool>,
        permission: impl ToolPermission + 'static,
    ) -> Result<(), AgentError> {
        let name = tool.spec().name;
        if name.trim().is_empty() {
            return Err(AgentError::InvalidInput(
                "tool name must not be empty".into(),
            ));
        }
        if self.entries.contains_key(&name) {
            return Err(AgentError::InvalidInput(format!(
                "tool `{name}` is already registered"
            )));
        }
        self.entries.insert(
            name,
            RegisteredTool {
                tool,
                permission: Box::new(permission),
            },
        );
        Ok(())
    }

    /// Register a tool that performs no policy-governed operation. Its calls
    /// still receive the runtime's baseline policy check. See the module-level
    /// trust note before using this.
    pub fn register_without_permissions(&mut self, tool: Arc<dyn Tool>) -> Result<(), AgentError> {
        self.register(tool, NoPermissionRequired)
    }

    /// Look up a registered tool by name.
    pub fn get(&self, name: &str) -> Option<&RegisteredTool> {
        self.entries.get(name)
    }

    /// Whether a tool with this name is registered.
    pub fn contains(&self, name: &str) -> bool {
        self.entries.contains_key(name)
    }

    /// Number of registered tools.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no tools are registered.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Tool specs advertised to the model, sorted by name.
    pub fn specs(&self) -> Vec<ToolSpec> {
        self.entries
            .values()
            .map(|entry| entry.tool.spec())
            .collect()
    }

    /// Registered tool names, sorted.
    pub fn names(&self) -> Vec<&str> {
        self.entries.keys().map(String::as_str).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use realwor_agent_core::{ToolContext, ToolError, ToolResult};

    struct NoopTool;

    impl Tool for NoopTool {
        fn spec(&self) -> ToolSpec {
            ToolSpec::no_parameters("noop", "Do nothing")
        }

        fn call(
            &self,
            _arguments: serde_json::Value,
            _context: &ToolContext,
        ) -> Result<ToolResult, ToolError> {
            Ok(ToolResult::success("ok"))
        }
    }

    fn info(name: &str, arguments: serde_json::Value) -> ToolCallInfo {
        ToolCallInfo {
            run_id: RunId::from("run_t"),
            call_id: ToolCallId::from("call_t"),
            name: name.into(),
            arguments,
            workspace_root: PathBuf::from("/workspace"),
        }
    }

    #[test]
    fn registry_rejects_empty_and_duplicate_names() {
        let mut registry = ToolRegistry::new();
        let tool: Arc<dyn Tool> = Arc::new(NoopTool);
        registry.register_without_permissions(tool.clone()).unwrap();
        assert_eq!(registry.len(), 1);
        assert!(registry.contains("noop"));
        let error = registry.register_without_permissions(tool).unwrap_err();
        assert!(matches!(error, AgentError::InvalidInput(_)));
        assert!(error.to_string().contains("already registered"));
    }

    #[test]
    fn path_permission_builds_a_request_per_path() {
        let plan = PathPermission::write("path");
        let requests = plan
            .permission_requests(&info("write_file", serde_json::json!({"path": "a.txt"})))
            .unwrap();
        assert_eq!(requests, vec![PermissionRequest::write_path("a.txt")]);

        let plan = PathPermission::read("paths");
        let requests = plan
            .permission_requests(&info(
                "read_many",
                serde_json::json!({"paths": ["a.txt", "b.txt"]}),
            ))
            .unwrap();
        assert_eq!(
            requests,
            vec![
                PermissionRequest::read_path("a.txt"),
                PermissionRequest::read_path("b.txt")
            ]
        );
    }

    #[test]
    fn path_permission_handles_missing_fields() {
        let error = PathPermission::read("path")
            .permission_requests(&info("read_file", serde_json::json!({})))
            .unwrap_err();
        assert!(error.to_string().contains("missing required path argument"));

        let defaulted = PathPermission::read("path")
            .workspace_default()
            .permission_requests(&info("list_dir", serde_json::json!({})))
            .unwrap();
        assert_eq!(defaulted, vec![PermissionRequest::read_path("/workspace")]);

        let skipped = PathPermission::read("path")
            .optional()
            .permission_requests(&info("grep", serde_json::json!({"path": null})))
            .unwrap();
        assert!(skipped.is_empty());

        let bad_type = PathPermission::read("path")
            .permission_requests(&info("read_file", serde_json::json!({"path": 3})))
            .unwrap_err();
        assert!(bad_type.to_string().contains("must be a path string"));
    }

    #[test]
    fn command_permission_defaults_cwd_and_args() {
        let plan = CommandPermission::new();
        let requests = plan
            .permission_requests(&info(
                "run",
                serde_json::json!({"program": "echo", "args": ["hi"]}),
            ))
            .unwrap();
        assert_eq!(
            requests,
            vec![PermissionRequest::execute("echo", ["hi"], "/workspace")]
        );

        let plan = CommandPermission::new().with_fields("command", "args", "cwd");
        let requests = plan
            .permission_requests(&info(
                "shell",
                serde_json::json!({"command": "ls", "cwd": "/workspace/sub"}),
            ))
            .unwrap();
        assert_eq!(
            requests,
            vec![PermissionRequest::execute(
                "ls",
                Vec::<String>::new(),
                "/workspace/sub"
            )]
        );

        let error = plan
            .permission_requests(&info("shell", serde_json::json!({"args": ["x"]})))
            .unwrap_err();
        assert!(error.to_string().contains("missing required program"));
    }

    #[test]
    fn permission_list_concatenates_requests_in_order() {
        let plan = PermissionList::new()
            .push(PathPermission::read("path"))
            .push(CommandPermission::new());
        let requests = plan
            .permission_requests(&info(
                "combo",
                serde_json::json!({"path": "a.txt", "program": "git", "args": ["status"]}),
            ))
            .unwrap();
        assert_eq!(requests.len(), 2);
        assert!(matches!(
            requests[0].capability,
            realwor_agent_core::Capability::Read
        ));
        assert!(matches!(
            requests[1].capability,
            realwor_agent_core::Capability::Execute
        ));
    }
}
