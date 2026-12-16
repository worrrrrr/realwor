//! Small, explicit JSON argument validation helpers.
//!
//! The tools validate their arguments by hand instead of deriving serde
//! structs so that every failure produces a precise, model-readable
//! [`ToolError::InvalidArguments`] message and so that unknown arguments are
//! rejected (the JSON schemas set `additionalProperties: false`).

use realwor_agent_core::ToolError;
use serde_json::{Map, Value};

fn invalid(tool: &str, message: impl AsRef<str>) -> ToolError {
    ToolError::InvalidArguments(format!("`{tool}`: {}", message.as_ref()))
}

/// Require the arguments to be a JSON object.
pub(crate) fn object<'a>(
    arguments: &'a Value,
    tool: &str,
) -> Result<&'a Map<String, Value>, ToolError> {
    arguments
        .as_object()
        .ok_or_else(|| invalid(tool, "arguments must be a JSON object"))
}

/// Reject keys that are not part of the tool's schema.
pub(crate) fn reject_unknown(
    args: &Map<String, Value>,
    allowed: &[&str],
    tool: &str,
) -> Result<(), ToolError> {
    for key in args.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(invalid(
                tool,
                format!(
                    "unknown argument `{key}`; allowed arguments are: {}",
                    allowed.join(", ")
                ),
            ));
        }
    }
    Ok(())
}

/// Required string argument.
pub(crate) fn required_str<'a>(
    args: &'a Map<String, Value>,
    key: &str,
    tool: &str,
) -> Result<&'a str, ToolError> {
    match args.get(key) {
        Some(Value::String(value)) => Ok(value),
        Some(_) => Err(invalid(tool, format!("`{key}` must be a string"))),
        None => Err(invalid(tool, format!("missing required argument `{key}`"))),
    }
}

/// Optional string argument. An explicit JSON `null` is treated as absent.
pub(crate) fn optional_str<'a>(
    args: &'a Map<String, Value>,
    key: &str,
    tool: &str,
) -> Result<Option<&'a str>, ToolError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value)),
        Some(_) => Err(invalid(tool, format!("`{key}` must be a string"))),
    }
}

/// Optional boolean argument with a default.
pub(crate) fn optional_bool(
    args: &Map<String, Value>,
    key: &str,
    tool: &str,
    default: bool,
) -> Result<bool, ToolError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err(invalid(tool, format!("`{key}` must be a boolean"))),
    }
}

fn integer_arg(
    args: &Map<String, Value>,
    key: &str,
    tool: &str,
    min: u64,
    max: u64,
) -> Result<Option<u64>, ToolError> {
    let value = match args.get(key) {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Number(number)) => number.as_u64().ok_or_else(|| {
            invalid(
                tool,
                format!("`{key}` must be a non-negative integer between {min} and {max}"),
            )
        })?,
        Some(_) => {
            return Err(invalid(
                tool,
                format!("`{key}` must be an integer between {min} and {max}"),
            ))
        }
    };
    if value < min || value > max {
        return Err(invalid(
            tool,
            format!("`{key}` must be between {min} and {max} (got {value})"),
        ));
    }
    Ok(Some(value))
}

/// Optional integer argument with a default and inclusive bounds.
pub(crate) fn optional_u64(
    args: &Map<String, Value>,
    key: &str,
    tool: &str,
    default: u64,
    min: u64,
    max: u64,
) -> Result<u64, ToolError> {
    Ok(integer_arg(args, key, tool, min, max)?.unwrap_or(default))
}

/// Optional integer argument that stays `None` when absent.
pub(crate) fn optional_u64_opt(
    args: &Map<String, Value>,
    key: &str,
    tool: &str,
    min: u64,
    max: u64,
) -> Result<Option<u64>, ToolError> {
    integer_arg(args, key, tool, min, max)
}

/// Optional array-of-strings argument. An explicit `null` is treated as
/// absent; the distinction between absent and an empty array is preserved.
pub(crate) fn optional_string_array(
    args: &Map<String, Value>,
    key: &str,
    tool: &str,
) -> Result<Option<Vec<String>>, ToolError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(items)) => {
            let mut values = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                match item {
                    Value::String(value) => values.push(value.clone()),
                    _ => return Err(invalid(tool, format!("`{key}[{index}]` must be a string"))),
                }
            }
            Ok(Some(values))
        }
        Some(_) => Err(invalid(
            tool,
            format!("`{key}` must be an array of strings"),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn required_and_optional_parsing() {
        let args = json!({
            "path": "a.txt",
            "flag": true,
            "count": 3,
            "list": ["a", "b"],
            "nothing": null
        });
        let args = object(&args, "t").unwrap();
        assert_eq!(required_str(args, "path", "t").unwrap(), "a.txt");
        assert!(optional_bool(args, "flag", "t", false).unwrap());
        assert_eq!(optional_u64(args, "count", "t", 1, 1, 10).unwrap(), 3);
        assert_eq!(optional_u64(args, "missing", "t", 7, 1, 10).unwrap(), 7);
        assert_eq!(
            optional_string_array(args, "list", "t").unwrap(),
            Some(vec!["a".to_owned(), "b".to_owned()])
        );
        assert_eq!(optional_str(args, "nothing", "t").unwrap(), None);
        reject_unknown(args, &["path", "flag", "count", "list", "nothing"], "t").unwrap();
    }

    #[test]
    fn invalid_arguments_are_rejected_with_kind() {
        let args = json!({"path": 1, "flag": "yes", "count": -1, "list": [1]});
        let args = object(&args, "t").unwrap();
        assert!(matches!(
            required_str(args, "path", "t"),
            Err(ToolError::InvalidArguments(_))
        ));
        assert!(optional_bool(args, "flag", "t", false).is_err());
        assert!(optional_u64(args, "count", "t", 0, 5, 1).is_err());
        assert!(optional_string_array(args, "list", "t").is_err());
        assert!(required_str(args, "missing", "t").is_err());
        assert!(reject_unknown(args, &["path"], "t").is_err());
        assert!(matches!(
            object(&json!([]), "t"),
            Err(ToolError::InvalidArguments(_))
        ));
    }
}
