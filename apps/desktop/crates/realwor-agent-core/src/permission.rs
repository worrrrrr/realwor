//! Permission modes, requests and the path/capability policy.
//!
//! # Modes
//!
//! | Mode | Read | Write | Execute |
//! |------|------|-------|---------|
//! | [`PermissionMode::ReadOnly`] | auto inside workspace, ask outside | **denied** | **denied** |
//! | [`PermissionMode::WorkspaceWrite`] | auto inside workspace, ask outside | auto inside workspace, **denied** outside | ask |
//! | [`PermissionMode::FullAccess`] | auto | auto | auto |
//!
//! "Ask" means the runtime must obtain a user decision through
//! [`PermissionPolicy::resolve_user_choice`]. "Denied" is a hard ceiling: no
//! allow rule, remembered decision or user choice can override it (switch the
//! policy to a more permissive mode if the user really wants that access).
//!
//! # Rules and deny-wins
//!
//! [`PermissionPolicy`] stores an ordered list of [`PermissionRule`]s. A rule
//! can be allow or deny, may be limited to one [`Capability`], and has a
//! [`RuleScope`]: any target, a filesystem path prefix, or a command prefix.
//! Evaluation order is:
//!
//! 1. malformed requests (capability/target mismatch, empty program or path)
//!    are denied;
//! 2. the target path is resolved (relative paths against the workspace root;
//!    existing components are canonicalized so symlinks and Windows junctions
//!    cannot hide an escape);
//! 3. **any matching deny rule denies** — deny always wins over allow rules,
//!    auto-allow and remembered "allow always" decisions, in every mode;
//! 4. the mode ceiling (capability and workspace write scope) denies what the
//!    mode does not permit at all;
//! 5. a matching allow rule allows;
//! 6. otherwise the mode's auto-allow or ask behaviour applies.
//!
//! "Allow always" ([`UserPermissionChoice::AllowAlways`]) records an allow
//! rule for the exact requested target: a [`RuleScope::PathPrefix`] for a path
//! (an allowed directory covers its subtree) or a [`RuleScope::CommandPrefix`]
//! for a command (the program plus the argument prefix). Because remembered
//! rules are checked in step 5, they can satisfy "ask" cases (for example
//! reading outside the workspace or running a previously approved command) but
//! can never raise a mode ceiling or beat a deny rule.
//!
//! Command rules are a usability feature, not a security boundary: they match
//! the literal program string (case-insensitively on Windows) and an argument
//! prefix, so shells, wrappers and aliases can bypass them. Execute access in
//! particular should be treated as high trust. This module performs path and
//! capability checks only; it does not touch the filesystem beyond resolving
//! paths for comparison and never executes commands.
//!
//! The working directory of a command target is recorded for the runtime and
//! the tool, but it is not a sandbox: once a command is approved, the policy
//! does not constrain what the process may read or write. `WorkspaceWrite`
//! mode gates every command behind approval regardless of its working
//! directory, and after approval the runtime should treat it as high trust.

use std::fmt;
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::ids::{RunId, ToolCallId};

/// Maximum number of symbolic-link expansions while resolving one path.
const MAX_SYMLINK_EXPANSIONS: u32 = 40;

/// Permission ceiling for a session or run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    /// Read-only: reads are allowed inside the workspace and need approval
    /// outside it; writes and execution are always denied.
    ReadOnly,
    /// Writes are allowed inside the workspace and denied outside it; reads
    /// outside the workspace and every command execution need approval.
    WorkspaceWrite,
    /// Everything is allowed unless an explicit deny rule matches.
    FullAccess,
}

impl PermissionMode {
    /// Whether this mode's ceiling permits a capability at all.
    ///
    /// `WorkspaceWrite` returns `true` for [`Capability::Execute`] because the
    /// mode permits execution *after approval*; it still returns `true` for
    /// [`Capability::Write`], while the separate workspace-scope check denies
    /// writes outside the workspace.
    pub fn allows(self, capability: Capability) -> bool {
        match self {
            Self::ReadOnly => matches!(capability, Capability::Read),
            Self::WorkspaceWrite => true,
            Self::FullAccess => true,
        }
    }
}

impl fmt::Display for PermissionMode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::ReadOnly => "read_only",
            Self::WorkspaceWrite => "workspace_write",
            Self::FullAccess => "full_access",
        })
    }
}

/// Kind of operation a permission request asks to perform.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    /// Read a filesystem path.
    Read,
    /// Create, modify, or delete a filesystem path.
    Write,
    /// Run a command.
    Execute,
}

impl fmt::Display for Capability {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Execute => "execute",
        })
    }
}

/// What a permission request applies to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PermissionTarget {
    /// A filesystem path. Relative paths are interpreted against the
    /// workspace root, not the process working directory.
    Path {
        /// Requested path (relative or absolute).
        path: PathBuf,
    },
    /// A command execution.
    Command {
        /// Program to execute (for example `git`).
        program: String,
        /// Arguments passed to the program, in order.
        #[serde(default)]
        args: Vec<String>,
        /// Working directory for the command. Informational for the policy
        /// (command scope matching uses the program and arguments); the tool
        /// is responsible for honoring it.
        cwd: PathBuf,
    },
}

impl PermissionTarget {
    /// Create a path target.
    pub fn path(path: impl Into<PathBuf>) -> Self {
        Self::Path { path: path.into() }
    }

    /// Create a command target.
    pub fn command(
        program: impl Into<String>,
        args: impl IntoIterator<Item = impl Into<String>>,
        cwd: impl Into<PathBuf>,
    ) -> Self {
        Self::Command {
            program: program.into(),
            args: args.into_iter().map(Into::into).collect(),
            cwd: cwd.into(),
        }
    }
}

/// A request to perform an action, evaluated by [`PermissionPolicy`].
///
/// `capability` and `target` must agree: `Read`/`Write` require a path target
/// and `Execute` requires a command target. Constructors on this type produce
/// well-formed requests. The correlation fields are optional metadata used by
/// the runtime and by permission events.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionRequest {
    /// Operation kind.
    pub capability: Capability,
    /// Target of the operation.
    pub target: PermissionTarget,
    /// Run that triggered the request, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<RunId>,
    /// Tool call that triggered the request, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<ToolCallId>,
    /// Tool name that triggered the request, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    /// Human-readable explanation shown to the user, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl PermissionRequest {
    fn new(capability: Capability, target: PermissionTarget) -> Self {
        Self {
            capability,
            target,
            run_id: None,
            tool_call_id: None,
            tool_name: None,
            reason: None,
        }
    }

    /// Ask to read a path.
    pub fn read_path(path: impl Into<PathBuf>) -> Self {
        Self::new(Capability::Read, PermissionTarget::path(path))
    }

    /// Ask to write (create, modify, delete) a path.
    pub fn write_path(path: impl Into<PathBuf>) -> Self {
        Self::new(Capability::Write, PermissionTarget::path(path))
    }

    /// Ask to execute a command in a working directory.
    pub fn execute(
        program: impl Into<String>,
        args: impl IntoIterator<Item = impl Into<String>>,
        cwd: impl Into<PathBuf>,
    ) -> Self {
        Self::new(
            Capability::Execute,
            PermissionTarget::command(program, args, cwd),
        )
    }

    /// Associate the request with a run.
    pub fn with_run_id(mut self, run_id: RunId) -> Self {
        self.run_id = Some(run_id);
        self
    }

    /// Associate the request with a tool call and tool name.
    pub fn with_tool_call(
        mut self,
        tool_call_id: ToolCallId,
        tool_name: impl Into<String>,
    ) -> Self {
        self.tool_call_id = Some(tool_call_id);
        self.tool_name = Some(tool_name.into());
        self
    }

    /// Set the human-readable reason shown to the user.
    pub fn with_reason(mut self, reason: impl Into<String>) -> Self {
        self.reason = Some(reason.into());
        self
    }
}

/// Effect of a permission rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleEffect {
    /// Permit matching requests (unless a deny rule also matches).
    Allow,
    /// Deny matching requests; always wins over allow rules.
    Deny,
}

/// Which targets a rule applies to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RuleScope {
    /// Match every target.
    Any,
    /// Match path targets whose resolved path is `path` or inside it.
    /// Path rules do not apply to command targets.
    PathPrefix {
        /// Path prefix. Relative paths are resolved against the workspace root
        /// when the rule is added and stored canonicalized.
        path: PathBuf,
    },
    /// Match command targets whose program equals `program` and whose argument
    /// list starts with `args_prefix`. An empty `args_prefix` matches every
    /// invocation of the program. Command rules do not apply to path targets.
    CommandPrefix {
        /// Program name or path. Compared literally (case-insensitively on
        /// Windows).
        program: String,
        /// Exact argument prefix. Empty means any arguments.
        #[serde(default)]
        args_prefix: Vec<String>,
    },
}

impl RuleScope {
    /// Scope that matches every target.
    pub fn any() -> Self {
        Self::Any
    }

    /// Scope matching a path and its subtree.
    pub fn path_prefix(path: impl Into<PathBuf>) -> Self {
        Self::PathPrefix { path: path.into() }
    }

    /// Scope matching a program with an argument prefix.
    pub fn command_prefix(
        program: impl Into<String>,
        args_prefix: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self::CommandPrefix {
            program: program.into(),
            args_prefix: args_prefix.into_iter().map(Into::into).collect(),
        }
    }
}

/// A single allow or deny rule.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionRule {
    /// Allow or deny.
    pub effect: RuleEffect,
    /// Targets the rule applies to.
    pub scope: RuleScope,
    /// Capability the rule applies to; `None` means every capability.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capability: Option<Capability>,
}

impl PermissionRule {
    /// Create a rule with an explicit effect, scope and capability.
    pub fn new(effect: RuleEffect, scope: RuleScope, capability: Option<Capability>) -> Self {
        Self {
            effect,
            scope,
            capability,
        }
    }

    /// Create an allow rule.
    pub fn allow(scope: RuleScope, capability: Option<Capability>) -> Self {
        Self::new(RuleEffect::Allow, scope, capability)
    }

    /// Create a deny rule.
    pub fn deny(scope: RuleScope, capability: Option<Capability>) -> Self {
        Self::new(RuleEffect::Deny, scope, capability)
    }
}

/// Why a request was denied.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DenialReason {
    /// The request exceeds the mode's hard ceiling.
    ModeCeiling {
        /// Current mode.
        mode: PermissionMode,
        /// Capability that the mode does not permit.
        capability: Capability,
    },
    /// A write target lies outside the workspace in a non-`FullAccess` mode.
    OutsideWorkspace {
        /// Resolved target path.
        path: PathBuf,
        /// Resolved workspace root.
        workspace_root: PathBuf,
    },
    /// A deny rule matched. Deny rules win over every allow mechanism.
    DeniedByRule {
        /// Capability filter of the matching rule, if any.
        capability: Option<Capability>,
        /// Scope of the matching rule.
        scope: RuleScope,
    },
    /// The request was malformed (capability/target mismatch or empty field).
    InvalidRequest {
        /// What is wrong with the request.
        message: String,
    },
    /// The target path could not be resolved safely and was denied.
    InvalidPath {
        /// Underlying resolution error.
        message: String,
    },
    /// The user explicitly denied the request.
    UserDenied,
}

impl fmt::Display for DenialReason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ModeCeiling { mode, capability } => {
                write!(formatter, "{capability} is not permitted in {mode} mode")
            }
            Self::OutsideWorkspace {
                path,
                workspace_root,
            } => write!(
                formatter,
                "path {} is outside workspace {}",
                path.display(),
                workspace_root.display()
            ),
            Self::DeniedByRule { .. } => formatter.write_str("denied by a permission rule"),
            Self::InvalidRequest { message } => {
                write!(formatter, "invalid permission request: {message}")
            }
            Self::InvalidPath { message } => {
                write!(formatter, "path could not be resolved: {message}")
            }
            Self::UserDenied => formatter.write_str("denied by the user"),
        }
    }
}

/// Why a request needs a user decision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AskReason {
    /// A read target lies outside the workspace.
    OutsideWorkspace {
        /// Resolved target path.
        path: PathBuf,
    },
    /// The mode requires approval for command execution.
    ExecuteRequiresApproval,
}

/// Result of evaluating a request, before or after user interaction.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum PermissionDecision {
    /// The operation may proceed.
    Allow,
    /// The operation must not proceed.
    Deny {
        /// Why it was denied.
        reason: DenialReason,
    },
    /// The runtime must ask the user and resolve the request with
    /// [`PermissionPolicy::resolve_user_choice`].
    Ask {
        /// Why approval is needed.
        reason: AskReason,
    },
}

impl PermissionDecision {
    /// Whether this decision is [`PermissionDecision::Allow`].
    pub fn is_allow(&self) -> bool {
        matches!(self, Self::Allow)
    }

    /// Whether this decision is [`PermissionDecision::Deny`].
    pub fn is_denied(&self) -> bool {
        matches!(self, Self::Deny { .. })
    }

    /// Whether this decision is [`PermissionDecision::Ask`].
    pub fn is_ask(&self) -> bool {
        matches!(self, Self::Ask { .. })
    }
}

/// Answer given by the user to an [`PermissionDecision::Ask`] request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UserPermissionChoice {
    /// Allow this one request only.
    AllowOnce,
    /// Allow this request and remember an allow rule for the same target.
    AllowAlways,
    /// Deny this request (not remembered).
    Deny,
}

/// Error from constructing a policy or manipulating its rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PermissionError {
    /// The workspace root could not be canonicalized or is not a directory.
    InvalidWorkspaceRoot {
        /// The root that was supplied.
        path: PathBuf,
        /// Why it was rejected.
        message: String,
    },
    /// A path could not be resolved safely.
    PathResolution {
        /// The path that failed.
        path: PathBuf,
        /// Why it failed.
        message: String,
    },
    /// The current mode's ceiling forbids this capability.
    ModeCeiling {
        /// Current mode.
        mode: PermissionMode,
        /// Forbidden capability.
        capability: Capability,
    },
    /// The current mode forbids writing this path.
    OutsideWorkspace {
        /// Resolved target path.
        path: PathBuf,
        /// Resolved workspace root.
        workspace_root: PathBuf,
    },
    /// A rule was malformed (for example an empty program or path).
    InvalidRule(String),
    /// The request was malformed.
    InvalidRequest(String),
}

impl fmt::Display for PermissionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidWorkspaceRoot { path, message } => write!(
                formatter,
                "invalid workspace root {}: {message}",
                path.display()
            ),
            Self::PathResolution { path, message } => {
                write!(
                    formatter,
                    "cannot resolve path {}: {message}",
                    path.display()
                )
            }
            Self::ModeCeiling { mode, capability } => {
                write!(formatter, "{capability} is not permitted in {mode} mode")
            }
            Self::OutsideWorkspace {
                path,
                workspace_root,
            } => write!(
                formatter,
                "path {} is outside workspace {}",
                path.display(),
                workspace_root.display()
            ),
            Self::InvalidRule(message) => write!(formatter, "invalid permission rule: {message}"),
            Self::InvalidRequest(message) => {
                write!(formatter, "invalid permission request: {message}")
            }
        }
    }
}

impl std::error::Error for PermissionError {}

/// Permission policy for a workspace and mode.
///
/// The policy is cheap to clone and owns only the canonical workspace root, the
/// mode and the rule list. It performs path resolution on the calling thread
/// and never performs I/O other than `canonicalize`/`metadata`/`read_link` for
/// path checks. Runtime code should hold it behind a lock because
/// [`PermissionPolicy::resolve_user_choice`] and [`PermissionPolicy::set_mode`]
/// mutate it.
#[derive(Clone, Debug)]
pub struct PermissionPolicy {
    mode: PermissionMode,
    workspace_root: PathBuf,
    rules: Vec<PermissionRule>,
}

impl PermissionPolicy {
    /// Create a policy for `mode` rooted at `workspace_root`.
    ///
    /// The root must exist and be a directory; it is canonicalized once and
    /// stored without a Windows verbatim (`\\?\`) prefix. All relative request
    /// and rule paths are resolved against this root.
    pub fn new(
        mode: PermissionMode,
        workspace_root: impl AsRef<Path>,
    ) -> Result<Self, PermissionError> {
        let path = workspace_root.as_ref();
        let canonical =
            fs::canonicalize(path).map_err(|error| PermissionError::InvalidWorkspaceRoot {
                path: path.to_path_buf(),
                message: format!("cannot resolve workspace root: {error}"),
            })?;
        let canonical = strip_verbatim(canonical);
        let metadata =
            fs::metadata(&canonical).map_err(|error| PermissionError::InvalidWorkspaceRoot {
                path: path.to_path_buf(),
                message: format!("cannot read workspace root metadata: {error}"),
            })?;
        if !metadata.is_dir() {
            return Err(PermissionError::InvalidWorkspaceRoot {
                path: path.to_path_buf(),
                message: "workspace root is not a directory".into(),
            });
        }
        Ok(Self {
            mode,
            workspace_root: canonical,
            rules: Vec::new(),
        })
    }

    /// Current permission mode.
    pub fn mode(&self) -> PermissionMode {
        self.mode
    }

    /// Change the mode. This is an explicit user action; existing rules are
    /// kept (so deny rules and remembered allows still apply) and are
    /// re-evaluated against the new ceiling.
    pub fn set_mode(&mut self, mode: PermissionMode) {
        self.mode = mode;
    }

    /// Canonical workspace root (without a Windows verbatim prefix).
    pub fn workspace_root(&self) -> &Path {
        &self.workspace_root
    }

    /// Configured rules, in the order they were added.
    pub fn rules(&self) -> &[PermissionRule] {
        &self.rules
    }

    /// Remove all allow and deny rules. The mode and workspace root remain.
    pub fn clear_rules(&mut self) {
        self.rules.clear();
    }

    /// Resolve a path the same way the policy does for permission checks:
    /// relative paths are joined to the workspace root, `.`/`..` are applied
    /// against already-resolved prefixes, and every existing prefix is
    /// canonicalized (following symlinks and Windows junctions). The final
    /// path need not exist.
    pub fn canonicalize_path(&self, path: &Path) -> Result<PathBuf, PermissionError> {
        resolve_path(&self.workspace_root, path)
    }

    /// Resolve `path` and report whether it lies at or inside the workspace.
    pub fn is_within_workspace(&self, path: &Path) -> Result<bool, PermissionError> {
        let resolved = resolve_path(&self.workspace_root, path)?;
        Ok(path_within(&self.workspace_root, &resolved))
    }

    /// Add a rule. A path-prefix scope is resolved and canonicalized now, so
    /// later filesystem changes (for example replacing a directory with a
    /// symlink) cannot silently widen a previously added rule.
    ///
    /// `PathPrefix` scopes are resolved relative to the workspace root, exactly
    /// like request paths. Duplicate rules are ignored.
    pub fn add_rule(&mut self, mut rule: PermissionRule) -> Result<(), PermissionError> {
        self.prepare_rule(&mut rule)?;
        if !self.rules.contains(&rule) {
            self.rules.push(rule);
        }
        Ok(())
    }

    /// Evaluate a request against the current mode and rules.
    ///
    /// This never mutates the policy and never prompts. See the
    /// [module documentation](self) for the evaluation order.
    pub fn evaluate(&self, request: &PermissionRequest) -> PermissionDecision {
        if let Err(reason) = validate_request(request) {
            return PermissionDecision::Deny { reason };
        }

        let resolved_path = match &request.target {
            PermissionTarget::Path { path } => match resolve_path(&self.workspace_root, path) {
                Ok(path) => Some(path),
                Err(error) => {
                    return PermissionDecision::Deny {
                        reason: DenialReason::InvalidPath {
                            message: error.to_string(),
                        },
                    }
                }
            },
            PermissionTarget::Command { .. } => None,
        };

        // Deny rules always win, regardless of mode or allow rules.
        if let Some(rule) = self.matching_rule(request, resolved_path.as_deref(), RuleEffect::Deny)
        {
            return PermissionDecision::Deny {
                reason: DenialReason::DeniedByRule {
                    capability: rule.capability,
                    scope: rule.scope.clone(),
                },
            };
        }

        // Mode ceiling: capabilities the mode never grants.
        if !self.mode.allows(request.capability) {
            return PermissionDecision::Deny {
                reason: DenialReason::ModeCeiling {
                    mode: self.mode,
                    capability: request.capability,
                },
            };
        }

        // Workspace write ceiling: outside FullAccess, writes must stay inside.
        if let (Capability::Write, Some(path)) = (request.capability, resolved_path.as_deref()) {
            if self.mode != PermissionMode::FullAccess && !path_within(&self.workspace_root, path) {
                return PermissionDecision::Deny {
                    reason: DenialReason::OutsideWorkspace {
                        path: path.to_path_buf(),
                        workspace_root: self.workspace_root.clone(),
                    },
                };
            }
        }

        // Remembered / configured allow rules satisfy "ask" cases.
        if self
            .matching_rule(request, resolved_path.as_deref(), RuleEffect::Allow)
            .is_some()
        {
            return PermissionDecision::Allow;
        }

        match (self.mode, request.capability) {
            (PermissionMode::FullAccess, _) => PermissionDecision::Allow,
            (PermissionMode::ReadOnly, Capability::Read)
            | (PermissionMode::WorkspaceWrite, Capability::Read) => {
                match resolved_path.as_deref() {
                    Some(path) if path_within(&self.workspace_root, path) => {
                        PermissionDecision::Allow
                    }
                    Some(path) => PermissionDecision::Ask {
                        reason: AskReason::OutsideWorkspace {
                            path: path.to_path_buf(),
                        },
                    },
                    // Unreachable for a validated Read request; fail closed.
                    None => PermissionDecision::Deny {
                        reason: DenialReason::ModeCeiling {
                            mode: self.mode,
                            capability: request.capability,
                        },
                    },
                }
            }
            // A validated write is inside the workspace here (outside writes
            // were denied above).
            (PermissionMode::WorkspaceWrite, Capability::Write) => PermissionDecision::Allow,
            (PermissionMode::WorkspaceWrite, Capability::Execute) => PermissionDecision::Ask {
                reason: AskReason::ExecuteRequiresApproval,
            },
            // Capabilities outside the ceiling were already denied.
            (mode, capability) => PermissionDecision::Deny {
                reason: DenialReason::ModeCeiling { mode, capability },
            },
        }
    }

    /// Remember an "allow always" grant for the request's exact target.
    ///
    /// Adds an allow rule scoped to the canonical target path (an allowed
    /// directory covers its subtree) or to the command's program and argument
    /// prefix. Fails if the request is malformed or if the mode ceiling or
    /// workspace write ceiling forbids the request; deny rules are not
    /// overridden by the new rule (they still win during evaluation).
    pub fn remember_allow_always(
        &mut self,
        request: &PermissionRequest,
    ) -> Result<(), PermissionError> {
        if let Err(reason) = validate_request(request) {
            return Err(PermissionError::InvalidRequest(reason.to_string()));
        }
        if !self.mode.allows(request.capability) {
            return Err(PermissionError::ModeCeiling {
                mode: self.mode,
                capability: request.capability,
            });
        }

        let scope = match &request.target {
            PermissionTarget::Path { path } => {
                let resolved = resolve_path(&self.workspace_root, path)?;
                if request.capability == Capability::Write
                    && self.mode != PermissionMode::FullAccess
                    && !path_within(&self.workspace_root, &resolved)
                {
                    return Err(PermissionError::OutsideWorkspace {
                        path: resolved,
                        workspace_root: self.workspace_root.clone(),
                    });
                }
                RuleScope::PathPrefix { path: resolved }
            }
            PermissionTarget::Command { program, args, .. } => RuleScope::CommandPrefix {
                program: program.clone(),
                args_prefix: args.clone(),
            },
        };

        let rule = PermissionRule {
            effect: RuleEffect::Allow,
            scope,
            capability: Some(request.capability),
        };
        self.add_rule(rule)
    }

    /// Apply a user's answer to a request that [`PermissionPolicy::evaluate`]
    /// marked as [`PermissionDecision::Ask`].
    ///
    /// * If the request is already hard-denied or malformed, the denial is
    ///   returned unchanged and the choice is ignored (deny-wins cannot be
    ///   overridden from here).
    /// * If it is already allowed, `Allow` is returned.
    /// * Otherwise `AllowOnce` returns `Allow` without changing the policy,
    ///   `Deny` returns `Deny(UserDenied)`, and `AllowAlways` records an allow
    ///   rule via [`PermissionPolicy::remember_allow_always`] and returns
    ///   `Allow` only if the rule was successfully stored.
    pub fn resolve_user_choice(
        &mut self,
        request: &PermissionRequest,
        choice: UserPermissionChoice,
    ) -> PermissionDecision {
        match self.evaluate(request) {
            PermissionDecision::Deny { reason } => PermissionDecision::Deny { reason },
            PermissionDecision::Allow => PermissionDecision::Allow,
            PermissionDecision::Ask { .. } => match choice {
                UserPermissionChoice::AllowOnce => PermissionDecision::Allow,
                UserPermissionChoice::AllowAlways => match self.remember_allow_always(request) {
                    Ok(()) => PermissionDecision::Allow,
                    Err(error) => PermissionDecision::Deny {
                        reason: DenialReason::InvalidRequest {
                            message: error.to_string(),
                        },
                    },
                },
                UserPermissionChoice::Deny => PermissionDecision::Deny {
                    reason: DenialReason::UserDenied,
                },
            },
        }
    }

    fn prepare_rule(&self, rule: &mut PermissionRule) -> Result<(), PermissionError> {
        match &mut rule.scope {
            RuleScope::Any => {}
            RuleScope::PathPrefix { path } => {
                if path.as_os_str().is_empty() {
                    return Err(PermissionError::InvalidRule(
                        "path scope must not be empty".into(),
                    ));
                }
                *path = resolve_path(&self.workspace_root, path)?;
            }
            RuleScope::CommandPrefix { program, .. } => {
                if program.trim().is_empty() {
                    return Err(PermissionError::InvalidRule(
                        "command scope requires a non-empty program".into(),
                    ));
                }
            }
        }
        Ok(())
    }

    fn matching_rule(
        &self,
        request: &PermissionRequest,
        resolved_path: Option<&Path>,
        effect: RuleEffect,
    ) -> Option<&PermissionRule> {
        self.rules
            .iter()
            .find(|rule| rule.effect == effect && rule_matches(rule, request, resolved_path))
    }
}

/// Validate the shape of a request. Returns the denial reason when malformed.
fn validate_request(request: &PermissionRequest) -> Result<(), DenialReason> {
    match (request.capability, &request.target) {
        (Capability::Read | Capability::Write, PermissionTarget::Path { path }) => {
            if path.as_os_str().is_empty() {
                return Err(DenialReason::InvalidRequest {
                    message: "path target must not be empty".into(),
                });
            }
            Ok(())
        }
        (Capability::Read | Capability::Write, PermissionTarget::Command { .. }) => {
            Err(DenialReason::InvalidRequest {
                message: format!("capability {} requires a path target", request.capability),
            })
        }
        (Capability::Execute, PermissionTarget::Command { program, cwd, .. }) => {
            if program.trim().is_empty() {
                return Err(DenialReason::InvalidRequest {
                    message: "execute target requires a non-empty program".into(),
                });
            }
            if cwd.as_os_str().is_empty() {
                return Err(DenialReason::InvalidRequest {
                    message: "execute target requires a non-empty working directory".into(),
                });
            }
            Ok(())
        }
        (Capability::Execute, PermissionTarget::Path { .. }) => Err(DenialReason::InvalidRequest {
            message: "capability execute requires a command target".into(),
        }),
    }
}

fn rule_matches(
    rule: &PermissionRule,
    request: &PermissionRequest,
    resolved_path: Option<&Path>,
) -> bool {
    if let Some(capability) = rule.capability {
        if capability != request.capability {
            return false;
        }
    }
    match (&rule.scope, &request.target) {
        (RuleScope::Any, _) => true,
        (RuleScope::PathPrefix { path }, PermissionTarget::Path { .. }) => {
            resolved_path.is_some_and(|target| path_within(path, target))
        }
        (
            RuleScope::CommandPrefix {
                program,
                args_prefix,
            },
            PermissionTarget::Command {
                program: actual_program,
                args,
                ..
            },
        ) => program_matches(program, actual_program) && args.starts_with(args_prefix.as_slice()),
        _ => false,
    }
}

/// Resolve a path for permission checks.
///
/// The path is made absolute against the workspace root when relative, then
/// walked component by component. Existing components are canonicalized, so
/// symlinks and Windows junctions are followed before any subsequent `..` is
/// applied. A missing component ends filesystem lookups; the rest of the path
/// is applied lexically, which is safe because nothing below a missing
/// directory can exist yet. Dangling symlinks are followed via `read_link`
/// because `canonicalize` fails for them (writing through such a link could
/// otherwise escape the workspace).
fn resolve_path(workspace_root: &Path, path: &Path) -> Result<PathBuf, PermissionError> {
    if path.as_os_str().is_empty() {
        return Err(PermissionError::PathResolution {
            path: path.to_path_buf(),
            message: "empty path".into(),
        });
    }
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        workspace_root.join(path)
    };
    if !absolute.is_absolute() {
        return Err(PermissionError::PathResolution {
            path: path.to_path_buf(),
            message: "path cannot be made absolute".into(),
        });
    }
    resolve_absolute(&absolute, 0)
}

fn resolve_absolute(path: &Path, expansions: u32) -> Result<PathBuf, PermissionError> {
    if expansions > MAX_SYMLINK_EXPANSIONS {
        return Err(PermissionError::PathResolution {
            path: path.to_path_buf(),
            message: "too many levels of symbolic links".into(),
        });
    }

    let components: Vec<Component<'_>> = path.components().collect();
    let mut resolved = PathBuf::new();
    let mut index = 0;

    while index < components.len() {
        match &components[index] {
            Component::Prefix(_) | Component::RootDir => {
                resolved.push(components[index].as_os_str());
                index += 1;
            }
            Component::CurDir => {
                index += 1;
            }
            Component::ParentDir => {
                if matches!(
                    resolved.components().next_back(),
                    Some(Component::Normal(_))
                ) {
                    resolved.pop();
                } else if !resolved.has_root() {
                    resolved.push("..");
                }
                index += 1;
            }
            Component::Normal(name) => {
                let candidate = resolved.join(name);
                match fs::symlink_metadata(&candidate) {
                    Ok(metadata) => match fs::canonicalize(&candidate) {
                        Ok(canonical) => {
                            resolved = strip_verbatim(canonical);
                            index += 1;
                        }
                        Err(_) if metadata.file_type().is_symlink() => {
                            // A dangling symlink: follow it manually so a
                            // write through it is checked against the target.
                            let target = fs::read_link(&candidate).map_err(|read_error| {
                                PermissionError::PathResolution {
                                    path: candidate.clone(),
                                    message: format!("cannot read symlink: {read_error}"),
                                }
                            })?;
                            let mut expanded = if target.is_absolute() {
                                target
                            } else {
                                resolved.join(target)
                            };
                            for rest in &components[index + 1..] {
                                expanded.push(rest.as_os_str());
                            }
                            return resolve_absolute(&expanded, expansions + 1);
                        }
                        Err(error) => {
                            return Err(PermissionError::PathResolution {
                                path: candidate,
                                message: format!("cannot resolve path component: {error}"),
                            });
                        }
                    },
                    Err(error) if error.kind() == ErrorKind::NotFound => {
                        // Nothing below a missing component can exist, so the
                        // rest of the path is resolved lexically.
                        resolved.push(name);
                        for rest in &components[index + 1..] {
                            match rest {
                                Component::CurDir => {}
                                Component::ParentDir => {
                                    if matches!(
                                        resolved.components().next_back(),
                                        Some(Component::Normal(_))
                                    ) {
                                        resolved.pop();
                                    } else if !resolved.has_root() {
                                        resolved.push("..");
                                    }
                                }
                                Component::Prefix(_) | Component::RootDir => {
                                    resolved.push(rest.as_os_str())
                                }
                                Component::Normal(part) => resolved.push(part),
                            }
                        }
                        return Ok(resolved);
                    }
                    Err(error) => {
                        return Err(PermissionError::PathResolution {
                            path: candidate,
                            message: format!("cannot inspect path component: {error}"),
                        });
                    }
                }
            }
        }
    }

    Ok(resolved)
}

fn strip_verbatim(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            return PathBuf::from(rest.to_owned());
        }
    }
    path
}

#[cfg(windows)]
fn component_key(component: Component<'_>) -> String {
    component.as_os_str().to_string_lossy().to_lowercase()
}

/// Component-wise containment check. Case-insensitive on Windows.
fn path_within(root: &Path, candidate: &Path) -> bool {
    #[cfg(windows)]
    {
        let mut root_components = root.components().map(component_key);
        let mut candidate_components = candidate.components().map(component_key);
        loop {
            match root_components.next() {
                None => return true,
                Some(root_component) => {
                    if candidate_components.next().as_deref() != Some(root_component.as_str()) {
                        return false;
                    }
                }
            }
        }
    }
    #[cfg(not(windows))]
    {
        candidate.starts_with(root)
    }
}

fn program_matches(expected: &str, actual: &str) -> bool {
    #[cfg(windows)]
    {
        expected.to_lowercase() == actual.to_lowercase()
    }
    #[cfg(not(windows))]
    {
        expected == actual
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

    struct TestDir {
        path: PathBuf,
    }

    impl TestDir {
        fn new(label: &str) -> Self {
            let unique = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
            let base = std::env::temp_dir().join(format!(
                "realwor-agent-core-test-{}-{}-{}",
                std::process::id(),
                label,
                unique
            ));
            fs::create_dir_all(&base).unwrap();
            let path = strip_verbatim(fs::canonicalize(&base).unwrap());
            Self { path }
        }

        fn join(&self, relative: &str) -> PathBuf {
            self.path.join(relative)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    struct Fixture {
        dir: TestDir,
        workspace: PathBuf,
        outside: PathBuf,
        outside_file: PathBuf,
        inside_file: PathBuf,
    }

    impl Fixture {
        fn new(mode: PermissionMode) -> (Self, PermissionPolicy) {
            let dir = TestDir::new("fixture");
            let workspace = dir.join("ws");
            let outside = dir.join("outside");
            fs::create_dir_all(workspace.join("sub")).unwrap();
            fs::create_dir_all(&outside).unwrap();
            let inside_file = workspace.join("inside.txt");
            let outside_file = outside.join("secret.txt");
            fs::write(&inside_file, "inside").unwrap();
            fs::write(&outside_file, "secret").unwrap();
            let policy = PermissionPolicy::new(mode, &workspace).unwrap();
            (
                Self {
                    dir,
                    workspace,
                    outside,
                    outside_file,
                    inside_file,
                },
                policy,
            )
        }
    }

    fn request(capability: Capability, target: PermissionTarget) -> PermissionRequest {
        PermissionRequest {
            capability,
            target,
            run_id: None,
            tool_call_id: None,
            tool_name: None,
            reason: None,
        }
    }

    fn outside_denial(fixture: &Fixture, path: PathBuf) -> PermissionDecision {
        PermissionDecision::Deny {
            reason: DenialReason::OutsideWorkspace {
                path,
                workspace_root: fixture.workspace.clone(),
            },
        }
    }

    fn try_symlink_dir(link: &Path, target: &Path) -> std::io::Result<()> {
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(target, link)
        }
        #[cfg(windows)]
        {
            std::os::windows::fs::symlink_dir(target, link)
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = (link, target);
            Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "symlinks are not supported on this platform",
            ))
        }
    }

    fn try_symlink_file(link: &Path, target: &Path) -> std::io::Result<()> {
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(target, link)
        }
        #[cfg(windows)]
        {
            std::os::windows::fs::symlink_file(target, link)
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = (link, target);
            Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "symlinks are not supported on this platform",
            ))
        }
    }

    #[cfg(windows)]
    fn try_create_junction(link: &Path, target: &Path) -> std::io::Result<()> {
        let output = std::process::Command::new("cmd")
            .arg("/C")
            .arg("mklink")
            .arg("/J")
            .arg(link)
            .arg(target)
            .output()?;
        if output.status.success() {
            Ok(())
        } else {
            Err(std::io::Error::other(
                String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            ))
        }
    }

    #[test]
    fn mode_capability_matrix() {
        assert!(PermissionMode::ReadOnly.allows(Capability::Read));
        assert!(!PermissionMode::ReadOnly.allows(Capability::Write));
        assert!(!PermissionMode::ReadOnly.allows(Capability::Execute));

        assert!(PermissionMode::WorkspaceWrite.allows(Capability::Read));
        assert!(PermissionMode::WorkspaceWrite.allows(Capability::Write));
        assert!(PermissionMode::WorkspaceWrite.allows(Capability::Execute));

        assert!(PermissionMode::FullAccess.allows(Capability::Read));
        assert!(PermissionMode::FullAccess.allows(Capability::Write));
        assert!(PermissionMode::FullAccess.allows(Capability::Execute));
    }

    #[test]
    fn read_only_allows_workspace_reads_and_hard_denies_writes_and_exec() {
        let (fixture, mut policy) = Fixture::new(PermissionMode::ReadOnly);
        assert_eq!(
            policy.evaluate(&PermissionRequest::read_path(&fixture.inside_file)),
            PermissionDecision::Allow
        );
        let write = PermissionRequest::write_path(&fixture.inside_file);
        let expected_write = PermissionDecision::Deny {
            reason: DenialReason::ModeCeiling {
                mode: PermissionMode::ReadOnly,
                capability: Capability::Write,
            },
        };
        assert_eq!(policy.evaluate(&write), expected_write);

        let exec = PermissionRequest::execute("git", ["status"], &fixture.workspace);
        let expected_exec = PermissionDecision::Deny {
            reason: DenialReason::ModeCeiling {
                mode: PermissionMode::ReadOnly,
                capability: Capability::Execute,
            },
        };
        assert_eq!(policy.evaluate(&exec), expected_exec);

        // Reads outside the workspace are allowed only after user approval.
        let outside_read = PermissionRequest::read_path(&fixture.outside_file);
        assert_eq!(
            policy.evaluate(&outside_read),
            PermissionDecision::Ask {
                reason: AskReason::OutsideWorkspace {
                    path: fixture.outside_file.clone()
                }
            }
        );

        // Allow rules and remembered decisions must not lift the hard ceiling.
        policy
            .add_rule(PermissionRule::allow(
                RuleScope::path_prefix(&fixture.workspace),
                Some(Capability::Write),
            ))
            .unwrap();
        policy
            .add_rule(PermissionRule::allow(RuleScope::any(), None))
            .unwrap();
        assert_eq!(policy.evaluate(&write), expected_write);
        assert_eq!(policy.evaluate(&exec), expected_exec);
        assert_eq!(
            policy.resolve_user_choice(&write, UserPermissionChoice::AllowOnce),
            expected_write
        );
        assert_eq!(
            policy.resolve_user_choice(&exec, UserPermissionChoice::AllowAlways),
            expected_exec
        );
        // The allow-any rule does permit reads, but still never writes or exec.
        assert_eq!(policy.evaluate(&outside_read), PermissionDecision::Allow);
    }

    #[test]
    fn read_only_reads_outside_workspace_ask_and_can_be_allowed() {
        let (fixture, mut policy) = Fixture::new(PermissionMode::ReadOnly);
        let outside_read = PermissionRequest::read_path(&fixture.outside_file);
        assert_eq!(
            policy.evaluate(&outside_read),
            PermissionDecision::Ask {
                reason: AskReason::OutsideWorkspace {
                    path: fixture.outside_file.clone()
                }
            }
        );

        assert_eq!(
            policy.resolve_user_choice(&outside_read, UserPermissionChoice::AllowOnce),
            PermissionDecision::Allow
        );
        assert!(policy.evaluate(&outside_read).is_ask());
        assert!(policy.rules().is_empty());

        assert_eq!(
            policy.resolve_user_choice(&outside_read, UserPermissionChoice::AllowAlways),
            PermissionDecision::Allow
        );
        assert_eq!(policy.evaluate(&outside_read), PermissionDecision::Allow);
        assert_eq!(policy.rules().len(), 1);
    }

    #[test]
    fn workspace_write_capabilities() {
        let (fixture, policy) = Fixture::new(PermissionMode::WorkspaceWrite);
        assert_eq!(
            policy.evaluate(&PermissionRequest::read_path(&fixture.inside_file)),
            PermissionDecision::Allow
        );
        assert_eq!(
            policy.evaluate(&PermissionRequest::write_path(&fixture.inside_file)),
            PermissionDecision::Allow
        );
        assert_eq!(
            policy.evaluate(&PermissionRequest::write_path(
                fixture.workspace.join("new.txt")
            )),
            PermissionDecision::Allow
        );
        assert_eq!(
            policy.evaluate(&PermissionRequest::read_path(&fixture.outside_file)),
            PermissionDecision::Ask {
                reason: AskReason::OutsideWorkspace {
                    path: fixture.outside_file.clone()
                }
            }
        );
        assert_eq!(
            policy.evaluate(&PermissionRequest::write_path(
                fixture.outside.join("new.txt")
            )),
            outside_denial(&fixture, fixture.outside.join("new.txt"))
        );
        assert_eq!(
            policy.evaluate(&PermissionRequest::execute(
                "git",
                ["status"],
                &fixture.workspace
            )),
            PermissionDecision::Ask {
                reason: AskReason::ExecuteRequiresApproval
            }
        );
    }

    #[test]
    fn full_access_allows_everything_unless_a_deny_rule_matches() {
        let (fixture, policy) = Fixture::new(PermissionMode::FullAccess);
        assert_eq!(
            policy.evaluate(&PermissionRequest::read_path(&fixture.outside_file)),
            PermissionDecision::Allow
        );
        assert_eq!(
            policy.evaluate(&PermissionRequest::write_path(
                fixture.outside.join("new.txt")
            )),
            PermissionDecision::Allow
        );
        assert_eq!(
            policy.evaluate(&PermissionRequest::execute(
                "rm",
                ["-rf", "/"],
                &fixture.workspace
            )),
            PermissionDecision::Allow
        );
        assert!(policy.rules().is_empty());
    }

    #[test]
    fn path_traversal_is_canonicalized_before_scope_checks() {
        let (fixture, policy) = Fixture::new(PermissionMode::WorkspaceWrite);

        let escaping = fixture
            .workspace
            .join("sub")
            .join("..")
            .join("..")
            .join("outside")
            .join("secret.txt");
        assert_eq!(
            policy.evaluate(&PermissionRequest::read_path(&escaping)),
            PermissionDecision::Ask {
                reason: AskReason::OutsideWorkspace {
                    path: fixture.outside_file.clone()
                }
            }
        );
        assert_eq!(
            policy.evaluate(&PermissionRequest::write_path(&escaping)),
            outside_denial(&fixture, fixture.outside_file.clone())
        );

        // `..` that stays inside the workspace is fine and normalized.
        let staying_inside = fixture.workspace.join("sub").join("..").join("inside.txt");
        assert_eq!(
            policy.evaluate(&PermissionRequest::read_path(&staying_inside)),
            PermissionDecision::Allow
        );
        assert_eq!(
            policy.evaluate(&PermissionRequest::write_path(&staying_inside)),
            PermissionDecision::Allow
        );
        assert_eq!(
            policy.canonicalize_path(&staying_inside).unwrap(),
            fixture.inside_file
        );

        // A relative path escapes via `..` just like an absolute one.
        let relative_escape = PathBuf::from("../outside/secret.txt");
        assert_eq!(
            policy.evaluate(&PermissionRequest::write_path(&relative_escape)),
            outside_denial(&fixture, fixture.outside_file.clone())
        );

        // A non-existent inside path is still resolved and auto-allowed.
        let new_inside = fixture
            .workspace
            .join("sub")
            .join("..")
            .join("fresh")
            .join("file.txt");
        assert_eq!(
            policy.evaluate(&PermissionRequest::write_path(&new_inside)),
            PermissionDecision::Allow
        );
        assert_eq!(
            policy.canonicalize_path(&new_inside).unwrap(),
            fixture.workspace.join("fresh").join("file.txt")
        );
    }

    #[test]
    fn sibling_with_common_name_prefix_is_not_inside_the_workspace() {
        let (fixture, _) = Fixture::new(PermissionMode::WorkspaceWrite);
        let sibling = fixture.dir.join("ws-evil");
        fs::create_dir_all(&sibling).unwrap();
        let evil_file = sibling.join("secret.txt");
        fs::write(&evil_file, "evil").unwrap();

        let read_policy =
            PermissionPolicy::new(PermissionMode::ReadOnly, &fixture.workspace).unwrap();
        assert_eq!(
            read_policy.evaluate(&PermissionRequest::read_path(&evil_file)),
            PermissionDecision::Ask {
                reason: AskReason::OutsideWorkspace {
                    path: evil_file.clone()
                }
            }
        );
        let write_policy =
            PermissionPolicy::new(PermissionMode::WorkspaceWrite, &fixture.workspace).unwrap();
        assert_eq!(
            write_policy.evaluate(&PermissionRequest::write_path(&evil_file)),
            outside_denial(&fixture, evil_file.clone())
        );
    }

    #[test]
    fn symlinks_cannot_be_used_to_escape_the_workspace() {
        let (fixture, policy) = Fixture::new(PermissionMode::WorkspaceWrite);
        let link = fixture.workspace.join("link");
        if let Err(error) = try_symlink_dir(&link, &fixture.outside) {
            eprintln!("skipping symlink escape test: cannot create directory symlink: {error}");
            return;
        }

        let read = PermissionRequest::read_path(link.join("secret.txt"));
        assert_eq!(
            policy.evaluate(&read),
            PermissionDecision::Ask {
                reason: AskReason::OutsideWorkspace {
                    path: fixture.outside_file.clone()
                }
            }
        );
        let write = PermissionRequest::write_path(link.join("new.txt"));
        assert_eq!(
            policy.evaluate(&write),
            outside_denial(&fixture, fixture.outside.join("new.txt"))
        );

        if try_symlink_file(
            &fixture.workspace.join("dangling"),
            &fixture.outside.join("created.txt"),
        )
        .is_ok()
        {
            let write = PermissionRequest::write_path(fixture.workspace.join("dangling"));
            assert_eq!(
                policy.evaluate(&write),
                outside_denial(&fixture, fixture.outside.join("created.txt"))
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn junctions_cannot_be_used_to_escape_the_workspace() {
        let (fixture, policy) = Fixture::new(PermissionMode::WorkspaceWrite);
        let junction = fixture.workspace.join("junction");
        if let Err(error) = try_create_junction(&junction, &fixture.outside) {
            eprintln!("skipping junction escape test: cannot create junction: {error}");
            return;
        }

        let read = PermissionRequest::read_path(junction.join("secret.txt"));
        assert_eq!(
            policy.evaluate(&read),
            PermissionDecision::Ask {
                reason: AskReason::OutsideWorkspace {
                    path: fixture.outside_file.clone()
                }
            }
        );
        let write = PermissionRequest::write_path(junction.join("new.txt"));
        assert_eq!(
            policy.evaluate(&write),
            outside_denial(&fixture, fixture.outside.join("new.txt"))
        );
    }

    #[test]
    fn deny_rules_win_over_allow_rules_auto_allow_and_user_choice() {
        let (fixture, mut policy) = Fixture::new(PermissionMode::WorkspaceWrite);
        let protected = fixture.workspace.join("protected");
        fs::create_dir_all(&protected).unwrap();
        let file = protected.join("file.txt");
        fs::write(&file, "keep").unwrap();

        // Allow rule added first, deny rule second, then the reverse order.
        for deny_first in [false, true] {
            policy.clear_rules();
            let allow = PermissionRule::allow(RuleScope::path_prefix(&protected), None);
            let deny = PermissionRule::deny(RuleScope::path_prefix(&protected), None);
            if deny_first {
                policy.add_rule(deny).unwrap();
                policy.add_rule(allow).unwrap();
            } else {
                policy.add_rule(allow).unwrap();
                policy.add_rule(deny).unwrap();
            }
            let request = PermissionRequest::read_path(&file);
            let decision = policy.evaluate(&request);
            assert!(matches!(
                decision,
                PermissionDecision::Deny {
                    reason: DenialReason::DeniedByRule { .. }
                }
            ));
            assert_eq!(
                policy.resolve_user_choice(&request, UserPermissionChoice::AllowAlways),
                decision
            );
        }

        // Deny wins in FullAccess as well, and for writes.
        policy.set_mode(PermissionMode::FullAccess);
        assert!(policy
            .evaluate(&PermissionRequest::read_path(&file))
            .is_denied());
        assert!(policy
            .evaluate(&PermissionRequest::write_path(&file))
            .is_denied());
        // Siblings are unaffected.
        assert_eq!(
            policy.evaluate(&PermissionRequest::read_path(&fixture.inside_file)),
            PermissionDecision::Allow
        );
    }

    #[test]
    fn workspace_write_denies_outside_writes_even_with_allow_rules() {
        let (fixture, mut policy) = Fixture::new(PermissionMode::WorkspaceWrite);
        let outside_write = PermissionRequest::write_path(fixture.outside.join("new.txt"));
        policy
            .add_rule(PermissionRule::allow(
                RuleScope::path_prefix(&fixture.outside),
                Some(Capability::Write),
            ))
            .unwrap();
        assert_eq!(
            policy.evaluate(&outside_write),
            outside_denial(&fixture, fixture.outside.join("new.txt"))
        );
        assert_eq!(
            policy.remember_allow_always(&outside_write),
            Err(PermissionError::OutsideWorkspace {
                path: fixture.outside.join("new.txt"),
                workspace_root: fixture.workspace.clone(),
            })
        );
        assert_eq!(
            policy.resolve_user_choice(&outside_write, UserPermissionChoice::AllowAlways),
            outside_denial(&fixture, fixture.outside.join("new.txt"))
        );

        // The same path-prefix allow rule does allow reads outside.
        let outside_read = PermissionRequest::read_path(&fixture.outside_file);
        assert!(policy.evaluate(&outside_read).is_ask());
        policy
            .add_rule(PermissionRule::allow(
                RuleScope::path_prefix(&fixture.outside),
                Some(Capability::Read),
            ))
            .unwrap();
        assert_eq!(policy.evaluate(&outside_read), PermissionDecision::Allow);
    }

    #[test]
    fn allow_always_remembers_outside_reads_but_not_siblings() {
        let (fixture, mut policy) = Fixture::new(PermissionMode::WorkspaceWrite);
        let outside_read = PermissionRequest::read_path(&fixture.outside_file);
        assert_eq!(
            policy.resolve_user_choice(&outside_read, UserPermissionChoice::AllowAlways),
            PermissionDecision::Allow
        );
        assert_eq!(policy.evaluate(&outside_read), PermissionDecision::Allow);

        // Allow-always for a file grants that exact path, not its directory.
        let sibling = fixture.outside.join("other.txt");
        assert_eq!(
            policy.evaluate(&PermissionRequest::read_path(&sibling)),
            PermissionDecision::Ask {
                reason: AskReason::OutsideWorkspace {
                    path: sibling.clone()
                }
            }
        );

        // Allowing a directory covers its subtree.
        let dir_read = PermissionRequest::read_path(&fixture.outside);
        assert_eq!(
            policy.resolve_user_choice(&dir_read, UserPermissionChoice::AllowAlways),
            PermissionDecision::Allow
        );
        assert_eq!(
            policy.evaluate(&PermissionRequest::read_path(&sibling)),
            PermissionDecision::Allow
        );
    }

    #[test]
    fn command_allow_always_matches_program_and_argument_prefix() {
        let (fixture, mut policy) = Fixture::new(PermissionMode::WorkspaceWrite);
        let git_status = PermissionRequest::execute("git", ["status"], &fixture.workspace);
        assert_eq!(
            policy.evaluate(&git_status),
            PermissionDecision::Ask {
                reason: AskReason::ExecuteRequiresApproval
            }
        );
        assert_eq!(
            policy.resolve_user_choice(&git_status, UserPermissionChoice::AllowAlways),
            PermissionDecision::Allow
        );
        assert_eq!(policy.evaluate(&git_status), PermissionDecision::Allow);
        assert_eq!(
            policy.evaluate(&PermissionRequest::execute(
                "git",
                ["status", "--short"],
                &fixture.workspace
            )),
            PermissionDecision::Allow
        );
        // A different argument prefix is not covered.
        let git_push = PermissionRequest::execute("git", ["push"], &fixture.workspace);
        assert!(policy.evaluate(&git_push).is_ask());
        assert_eq!(
            policy.resolve_user_choice(&git_push, UserPermissionChoice::AllowOnce),
            PermissionDecision::Allow
        );
        assert!(policy.evaluate(&git_push).is_ask());
        assert_eq!(
            policy.resolve_user_choice(&git_push, UserPermissionChoice::Deny),
            PermissionDecision::Deny {
                reason: DenialReason::UserDenied
            }
        );
        assert!(policy.evaluate(&git_push).is_ask());
    }

    #[test]
    fn command_deny_rules_match_program_and_argument_prefix() {
        let (fixture, mut policy) = Fixture::new(PermissionMode::FullAccess);
        assert_eq!(
            policy.evaluate(&PermissionRequest::execute(
                "rm",
                ["file.txt"],
                &fixture.workspace
            )),
            PermissionDecision::Allow
        );
        policy
            .add_rule(PermissionRule::deny(
                RuleScope::command_prefix("rm", Vec::<String>::new()),
                Some(Capability::Execute),
            ))
            .unwrap();
        for args in [vec!["file.txt"], vec!["-rf", "/"]] {
            assert!(matches!(
                policy.evaluate(&PermissionRequest::execute("rm", args, &fixture.workspace)),
                PermissionDecision::Deny {
                    reason: DenialReason::DeniedByRule { .. }
                }
            ));
        }
        // Program names are matched exactly, not as string prefixes.
        assert_eq!(
            policy.evaluate(&PermissionRequest::execute(
                "rmdir",
                ["x"],
                &fixture.workspace
            )),
            PermissionDecision::Allow
        );
        assert_eq!(
            policy.evaluate(&PermissionRequest::execute(
                "echo",
                ["rm"],
                &fixture.workspace
            )),
            PermissionDecision::Allow
        );

        // An argument prefix can narrow a deny rule.
        let (fixture, mut policy) = Fixture::new(PermissionMode::FullAccess);
        policy
            .add_rule(PermissionRule::deny(
                RuleScope::command_prefix("rm", ["-rf"]),
                Some(Capability::Execute),
            ))
            .unwrap();
        assert!(policy
            .evaluate(&PermissionRequest::execute(
                "rm",
                ["-rf", "/"],
                &fixture.workspace
            ))
            .is_denied());
        assert_eq!(
            policy.evaluate(&PermissionRequest::execute(
                "rm",
                ["file.txt"],
                &fixture.workspace
            )),
            PermissionDecision::Allow
        );
    }

    #[test]
    fn malformed_requests_are_denied() {
        let (fixture, mut policy) = Fixture::new(PermissionMode::FullAccess);
        let command = PermissionTarget::command("git", ["status"], &fixture.workspace);
        let bad_read = request(Capability::Read, command.clone());
        assert!(matches!(
            policy.evaluate(&bad_read),
            PermissionDecision::Deny {
                reason: DenialReason::InvalidRequest { .. }
            }
        ));
        let bad_execute = request(
            Capability::Execute,
            PermissionTarget::path(&fixture.inside_file),
        );
        assert!(matches!(
            policy.evaluate(&bad_execute),
            PermissionDecision::Deny {
                reason: DenialReason::InvalidRequest { .. }
            }
        ));

        let empty_program = PermissionRequest::execute("   ", ["status"], &fixture.workspace);
        assert!(policy.evaluate(&empty_program).is_denied());
        let empty_cwd = PermissionRequest::execute("git", ["status"], "");
        assert!(matches!(
            policy.evaluate(&empty_cwd),
            PermissionDecision::Deny {
                reason: DenialReason::InvalidRequest { .. }
            }
        ));
        let empty_path = PermissionRequest::read_path("");
        assert!(matches!(
            policy.evaluate(&empty_path),
            PermissionDecision::Deny {
                reason: DenialReason::InvalidRequest { .. }
            }
        ));
        // These malformed requests cannot be remembered either.
        assert!(policy.remember_allow_always(&bad_read).is_err());
        assert!(policy.remember_allow_always(&empty_path).is_err());
        let _ = command;
    }

    #[test]
    fn unresolvable_paths_fail_closed() {
        let (fixture, policy) = Fixture::new(PermissionMode::FullAccess);
        let request = PermissionRequest::read_path(fixture.workspace.join("bad\0name"));
        assert!(matches!(
            policy.evaluate(&request),
            PermissionDecision::Deny {
                reason: DenialReason::InvalidPath { .. }
            }
        ));
    }

    #[test]
    fn rules_are_canonicalized_when_added_and_validated() {
        let (fixture, mut policy) = Fixture::new(PermissionMode::WorkspaceWrite);
        fs::create_dir_all(fixture.workspace.join("protected")).unwrap();
        fs::write(fixture.workspace.join("protected").join("file.txt"), "x").unwrap();

        policy
            .add_rule(PermissionRule::deny(
                RuleScope::path_prefix("protected"),
                None,
            ))
            .unwrap();
        let stored = &policy.rules()[0];
        assert_eq!(
            stored.scope,
            RuleScope::PathPrefix {
                path: fixture.workspace.join("protected")
            }
        );
        // Even a non-normalized request path matches the canonical rule.
        let request = PermissionRequest::read_path(
            fixture
                .workspace
                .join("sub")
                .join("..")
                .join("protected")
                .join("file.txt"),
        );
        assert!(policy.evaluate(&request).is_denied());

        // Duplicate rules are ignored.
        let before = policy.rules().len();
        policy
            .add_rule(PermissionRule::deny(
                RuleScope::path_prefix("protected"),
                None,
            ))
            .unwrap();
        assert_eq!(policy.rules().len(), before);

        assert!(matches!(
            policy.add_rule(PermissionRule::deny(
                RuleScope::command_prefix("", Vec::<String>::new()),
                None
            )),
            Err(PermissionError::InvalidRule(_))
        ));
        assert!(matches!(
            policy.add_rule(PermissionRule::deny(RuleScope::path_prefix(""), None)),
            Err(PermissionError::InvalidRule(_))
        ));
    }

    #[test]
    fn policy_requires_an_existing_directory_as_workspace_root() {
        let dir = TestDir::new("root");
        let missing = dir.join("missing");
        assert!(matches!(
            PermissionPolicy::new(PermissionMode::ReadOnly, &missing),
            Err(PermissionError::InvalidWorkspaceRoot { .. })
        ));
        let file = dir.join("file.txt");
        fs::write(&file, "x").unwrap();
        assert!(matches!(
            PermissionPolicy::new(PermissionMode::ReadOnly, &file),
            Err(PermissionError::InvalidWorkspaceRoot { .. })
        ));
    }

    #[test]
    fn changing_mode_re_evaluates_existing_rules() {
        let (fixture, mut policy) = Fixture::new(PermissionMode::ReadOnly);
        let outside_write = PermissionRequest::write_path(fixture.outside.join("new.txt"));
        assert!(policy.evaluate(&outside_write).is_denied());
        policy.set_mode(PermissionMode::FullAccess);
        assert_eq!(policy.evaluate(&outside_write), PermissionDecision::Allow);
        assert_eq!(
            policy.evaluate(&PermissionRequest::execute(
                "git",
                ["status"],
                &fixture.workspace
            )),
            PermissionDecision::Allow
        );
        // Deny rules still apply after the switch.
        let (fixture, mut policy) = Fixture::new(PermissionMode::ReadOnly);
        policy
            .add_rule(PermissionRule::deny(
                RuleScope::path_prefix(&fixture.inside_file),
                None,
            ))
            .unwrap();
        policy.set_mode(PermissionMode::FullAccess);
        assert!(policy
            .evaluate(&PermissionRequest::read_path(&fixture.inside_file))
            .is_denied());
        policy.clear_rules();
        assert!(policy
            .evaluate(&PermissionRequest::read_path(&fixture.inside_file))
            .is_allow());
    }

    #[test]
    fn workspace_containment_and_canonicalization_helpers() {
        let (fixture, policy) = Fixture::new(PermissionMode::WorkspaceWrite);
        assert!(policy.is_within_workspace(&fixture.inside_file).unwrap());
        assert!(policy
            .is_within_workspace(Path::new("sub/new.txt"))
            .unwrap());
        assert!(!policy.is_within_workspace(&fixture.outside_file).unwrap());
        assert!(!policy
            .is_within_workspace(Path::new("../outside/secret.txt"))
            .unwrap());
        assert_eq!(
            policy
                .canonicalize_path(Path::new("sub/../inside.txt"))
                .unwrap(),
            fixture.inside_file
        );
        assert!(policy.workspace_root().is_dir());
    }

    #[test]
    fn permission_types_round_trip_through_json() {
        let request = PermissionRequest::write_path("/tmp/outside.txt")
            .with_run_id(RunId::from("run_1"))
            .with_tool_call(ToolCallId::from("call_1"), "write_file")
            .with_reason("save the file");
        let json = serde_json::to_string(&request).unwrap();
        let decoded: PermissionRequest = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, request);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["capability"], "write");
        assert_eq!(value["target"]["type"], "path");

        let command = PermissionRequest::execute("git", ["status"], "/tmp/ws");
        let decoded: PermissionRequest =
            serde_json::from_str(&serde_json::to_string(&command).unwrap()).unwrap();
        assert_eq!(decoded, command);
        let value = serde_json::to_value(&command).unwrap();
        assert_eq!(value["target"]["program"], "git");
        assert_eq!(value["target"]["args"][0], "status");

        let decisions = vec![
            PermissionDecision::Allow,
            PermissionDecision::Ask {
                reason: AskReason::OutsideWorkspace {
                    path: PathBuf::from("/tmp/x"),
                },
            },
            PermissionDecision::Ask {
                reason: AskReason::ExecuteRequiresApproval,
            },
            PermissionDecision::Deny {
                reason: DenialReason::ModeCeiling {
                    mode: PermissionMode::ReadOnly,
                    capability: Capability::Write,
                },
            },
            PermissionDecision::Deny {
                reason: DenialReason::OutsideWorkspace {
                    path: PathBuf::from("/tmp/x"),
                    workspace_root: PathBuf::from("/tmp/ws"),
                },
            },
            PermissionDecision::Deny {
                reason: DenialReason::DeniedByRule {
                    capability: Some(Capability::Read),
                    scope: RuleScope::PathPrefix {
                        path: PathBuf::from("/tmp/ws/secret"),
                    },
                },
            },
            PermissionDecision::Deny {
                reason: DenialReason::InvalidRequest {
                    message: "bad".into(),
                },
            },
            PermissionDecision::Deny {
                reason: DenialReason::InvalidPath {
                    message: "bad".into(),
                },
            },
            PermissionDecision::Deny {
                reason: DenialReason::UserDenied,
            },
        ];
        for decision in decisions {
            let json = serde_json::to_string(&decision).unwrap();
            let decoded: PermissionDecision = serde_json::from_str(&json).unwrap();
            assert_eq!(decoded, decision);
        }
        assert_eq!(
            serde_json::to_value(PermissionDecision::Allow).unwrap()["decision"],
            "allow"
        );

        let rule = PermissionRule::deny(
            RuleScope::command_prefix("rm", ["-rf"]),
            Some(Capability::Execute),
        );
        let decoded: PermissionRule =
            serde_json::from_str(&serde_json::to_string(&rule).unwrap()).unwrap();
        assert_eq!(decoded, rule);

        for choice in [
            UserPermissionChoice::AllowOnce,
            UserPermissionChoice::AllowAlways,
            UserPermissionChoice::Deny,
        ] {
            let decoded: UserPermissionChoice =
                serde_json::from_str(&serde_json::to_string(&choice).unwrap()).unwrap();
            assert_eq!(decoded, choice);
        }
    }

    #[test]
    fn memory_policy_and_errors_display_usefully() {
        let (fixture, policy) = Fixture::new(PermissionMode::FullAccess);
        // PermissionPolicy is Clone.
        let cloned = policy.clone();
        assert_eq!(cloned.workspace_root(), policy.workspace_root());
        let error =
            PermissionPolicy::new(PermissionMode::ReadOnly, fixture.dir.join("nope")).unwrap_err();
        assert!(error.to_string().contains("invalid workspace root"));
        let error = PermissionError::ModeCeiling {
            mode: PermissionMode::ReadOnly,
            capability: Capability::Write,
        };
        assert_eq!(
            error.to_string(),
            "write is not permitted in read_only mode"
        );
        assert!(DenialReason::UserDenied.to_string().contains("user"));
        // PermissionPolicy is Debug.
        assert!(format!("{policy:?}").contains("PermissionPolicy"));
    }
}
