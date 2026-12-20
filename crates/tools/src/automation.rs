//! Automation helpers: delegated subagents and sequential multi-tool plans.

use agent_core::json::Json;
use agent_core::text::truncate_chars;
use agent_core::{AppError, Result};

use crate::{optional_str, required_str, Outcome, SubagentRequest, ToolContext, ToolRegistry};

pub(crate) fn subagent(context: &ToolContext<'_>, input: &Json) -> Result<Outcome> {
    let prompt = required_str(input, "prompt")?;
    if prompt.chars().count() > 12_000 {
        return Err(AppError::invalid(
            "subagent prompt is too long (maximum 12,000 characters)",
        ));
    }
    let agent_id =
        optional_str(input, "agent_id").or_else(|| context.agent_id.map(ToOwned::to_owned));
    let name = optional_str(input, "name");
    let runner = context.subagent.ok_or_else(|| {
        AppError::tool(
            "subagent delegation is only available inside an agent runtime (start agentd or use the personal-agent CLI)",
        )
    })?;
    let result = runner.run(&SubagentRequest {
        prompt: prompt.to_string(),
        agent_id: agent_id.clone(),
        name: name.clone(),
    })?;
    let shown = truncate_chars(&result.content, 24_000);
    let mut content = String::new();
    content.push_str(&format!(
        "Subagent{} finished:\n{}",
        result
            .agent_id
            .as_deref()
            .map(|id| format!(" ({id})"))
            .unwrap_or_default(),
        shown
    ));
    if result.content.chars().count() > 24_000 {
        content.push_str(
            "\n… (subagent reply truncated; data contains the full text in the runtime response)",
        );
    }
    Ok(Outcome::new(
        content,
        Json::object_from([
            ("agent_id", Json::from(&result.agent_id)),
            ("conversation_id", Json::from(&result.conversation_id)),
            ("content", Json::from(&result.content)),
        ]),
    ))
}

pub(crate) fn execute(
    registry: &ToolRegistry,
    context: &ToolContext<'_>,
    input: &Json,
) -> Result<Outcome> {
    if context.depth > 3 {
        return Err(AppError::tool("tool nesting depth limit exceeded"));
    }
    let stop_on_error = input.get_bool("stop_on_error").unwrap_or(true);
    let steps = if let Some(steps) = input.get("steps") {
        let items = steps
            .as_array()
            .ok_or_else(|| AppError::invalid("'steps' must be an array"))?;
        if items.is_empty() {
            return Err(AppError::invalid("'steps' must not be empty"));
        }
        if items.len() > 20 {
            return Err(AppError::invalid("at most 20 steps are allowed"));
        }
        items
            .iter()
            .enumerate()
            .map(|(index, step)| parse_step(index, step))
            .collect::<Result<Vec<_>>>()?
    } else if let Some(tool) = input.get_str("tool") {
        vec![Step {
            tool: tool.trim().to_string(),
            input: input.get("input").cloned().unwrap_or_else(Json::object),
            label: None,
        }]
    } else {
        return Err(AppError::invalid(
            "provide 'steps' (an array) or 'tool' plus optional 'input'",
        ));
    };

    let child = ToolContext {
        db: context.db,
        knowledge: context.knowledge,
        workspace_root: context.workspace_root,
        data_dir: context.data_dir,
        allowed_tools: context.allowed_tools,
        depth: context.depth + 1,
        subagent: context.subagent,
        agent_id: context.agent_id,
    };
    let mut results = Vec::new();
    let mut content = String::new();
    let mut all_ok = true;
    for (index, step) in steps.iter().enumerate() {
        if step.tool == "execute" {
            return Err(AppError::invalid(
                "execute cannot contain another execute step",
            ));
        }
        let result = registry.call(&child, &step.tool, &step.input);
        all_ok &= result.ok;
        let label = step
            .label
            .as_deref()
            .map(|label| format!(" ({label})"))
            .unwrap_or_default();
        content.push_str(&format!(
            "\n{}. {}{} — {}\n",
            index + 1,
            step.tool,
            label,
            if result.ok { "ok" } else { "failed" }
        ));
        let preview = truncate_chars(&result.content, 1500);
        if !preview.trim().is_empty() {
            for line in preview.lines() {
                content.push_str("   ");
                content.push_str(line);
                content.push('\n');
            }
        }
        results.push(Json::object_from([
            ("index", Json::from(index + 1)),
            ("tool", Json::from(&step.tool)),
            ("label", Json::from(&step.label)),
            ("ok", Json::from(result.ok)),
            ("content", Json::from(truncate_chars(&result.content, 4000))),
            ("error", Json::from(&result.error)),
        ]));
        if !result.ok && stop_on_error {
            content.push_str(&format!("\nStopped after step {} failed.\n", index + 1));
            break;
        }
    }
    let summary = format!(
        "Executed {} of {} step(s) — {}.",
        results.len(),
        steps.len(),
        if all_ok {
            "all succeeded"
        } else {
            "some failed"
        }
    );
    Ok(Outcome::new(
        format!("{summary}\n{content}"),
        Json::object_from([
            ("ok", Json::from(all_ok)),
            ("executed", Json::from(results.len())),
            ("total_steps", Json::from(steps.len())),
            ("results", Json::Array(results)),
        ]),
    ))
}

struct Step {
    tool: String,
    input: Json,
    label: Option<String>,
}

fn parse_step(index: usize, step: &Json) -> Result<Step> {
    if step.as_object().is_none() {
        return Err(AppError::invalid(format!(
            "step {} must be an object",
            index + 1
        )));
    }
    let tool = step
        .get_str("tool")
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| AppError::invalid(format!("step {} requires a tool", index + 1)))?;
    let input = step.get("input").cloned().unwrap_or_else(Json::object);
    if input.as_object().is_none() {
        return Err(AppError::invalid(format!(
            "step {} input must be an object",
            index + 1
        )));
    }
    Ok(Step {
        tool: tool.to_string(),
        input,
        label: optional_str(step, "label"),
    })
}
