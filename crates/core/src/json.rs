//! A compact, dependency-free JSON value, parser and serializer.

use std::collections::BTreeMap;
use std::fmt;

#[derive(Debug, Clone, PartialEq)]
enum ParserErrorKind {
    UnexpectedEnd,
    Unexpected(char),
    Expected(&'static str),
    InvalidNumber,
    InvalidEscape,
    InvalidUnicode,
    InvalidControl,
    TrailingData,
    TooDeep,
}

#[derive(Debug, Clone, PartialEq)]
pub struct JsonError {
    pub message: String,
    pub line: usize,
    pub column: usize,
}

impl JsonError {
    fn new(kind: ParserErrorKind, line: usize, column: usize) -> Self {
        let message = match kind {
            ParserErrorKind::UnexpectedEnd => "unexpected end of JSON input".to_string(),
            ParserErrorKind::Unexpected(ch) => format!("unexpected character '{ch}'"),
            ParserErrorKind::Expected(what) => format!("expected {what}"),
            ParserErrorKind::InvalidNumber => "invalid number".to_string(),
            ParserErrorKind::InvalidEscape => "invalid string escape".to_string(),
            ParserErrorKind::InvalidUnicode => "invalid unicode escape".to_string(),
            ParserErrorKind::InvalidControl => "unescaped control character in string".to_string(),
            ParserErrorKind::TrailingData => "trailing data after JSON value".to_string(),
            ParserErrorKind::TooDeep => "JSON nesting is too deep".to_string(),
        };
        JsonError {
            message,
            line,
            column,
        }
    }
}

impl fmt::Display for JsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "JSON error at line {}, column {}: {}",
            self.line, self.column, self.message
        )
    }
}

impl std::error::Error for JsonError {}

/// A JSON value. Numbers are stored as `f64`; integer-valued numbers are
/// serialized without a decimal point.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Json {
    #[default]
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}

impl Json {
    pub fn object() -> Self {
        Json::Object(BTreeMap::new())
    }

    pub fn array() -> Self {
        Json::Array(Vec::new())
    }

    pub fn object_from<I, K, V>(pairs: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<Json>,
    {
        let mut map = BTreeMap::new();
        for (key, value) in pairs {
            map.insert(key.into(), value.into());
        }
        Json::Object(map)
    }

    pub fn array_from<I, V>(values: I) -> Self
    where
        I: IntoIterator<Item = V>,
        V: Into<Json>,
    {
        Json::Array(values.into_iter().map(Into::into).collect())
    }

    pub fn parse(input: &str) -> std::result::Result<Json, JsonError> {
        let chars: Vec<char> = input.chars().collect();
        let mut parser = Parser {
            chars,
            pos: 0,
            depth: 0,
        };
        parser.skip_whitespace();
        let value = parser.parse_value()?;
        parser.skip_whitespace();
        if parser.pos < parser.chars.len() {
            return Err(parser.error(ParserErrorKind::TrailingData));
        }
        Ok(value)
    }

    pub fn stringify(&self) -> String {
        let mut out = String::new();
        self.write_compact(&mut out);
        out
    }

    pub fn pretty(&self) -> String {
        let mut out = String::new();
        self.write_pretty(&mut out, 0);
        out
    }

    fn write_compact(&self, out: &mut String) {
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
            Json::Number(value) => write_number(*value, out),
            Json::String(value) => write_escaped_string(value, out),
            Json::Array(values) => {
                out.push('[');
                for (index, value) in values.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    value.write_compact(out);
                }
                out.push(']');
            }
            Json::Object(map) => {
                out.push('{');
                for (index, (key, value)) in map.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    write_escaped_string(key, out);
                    out.push(':');
                    value.write_compact(out);
                }
                out.push('}');
            }
        }
    }

    fn write_pretty(&self, out: &mut String, indent: usize) {
        match self {
            Json::Array(values) if !values.is_empty() => {
                out.push_str("[\n");
                for (index, value) in values.iter().enumerate() {
                    if index > 0 {
                        out.push_str(",\n");
                    }
                    push_indent(out, indent + 1);
                    value.write_pretty(out, indent + 1);
                }
                out.push('\n');
                push_indent(out, indent);
                out.push(']');
            }
            Json::Object(map) if !map.is_empty() => {
                out.push_str("{\n");
                for (index, (key, value)) in map.iter().enumerate() {
                    if index > 0 {
                        out.push_str(",\n");
                    }
                    push_indent(out, indent + 1);
                    write_escaped_string(key, out);
                    out.push_str(": ");
                    value.write_pretty(out, indent + 1);
                }
                out.push('\n');
                push_indent(out, indent);
                out.push('}');
            }
            _ => self.write_compact(out),
        }
    }

    // ---- Object helpers -------------------------------------------------

    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(map) => map.get(key),
            _ => None,
        }
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Json> {
        match self {
            Json::Object(map) => map.get_mut(key),
            _ => None,
        }
    }

    /// Insert a field when `self` is an object; returns the previous value.
    pub fn insert(&mut self, key: impl Into<String>, value: impl Into<Json>) -> Option<Json> {
        match self {
            Json::Object(map) => map.insert(key.into(), value.into()),
            _ => None,
        }
    }

    /// Set an object field in place, returning `&mut Self` for chaining.
    pub fn set(&mut self, key: impl Into<String>, value: impl Into<Json>) -> &mut Self {
        if !matches!(self, Json::Object(_)) {
            *self = Json::object();
        }
        if let Json::Object(map) = self {
            map.insert(key.into(), value.into());
        }
        self
    }

    pub fn as_object(&self) -> Option<&BTreeMap<String, Json>> {
        match self {
            Json::Object(map) => Some(map),
            _ => None,
        }
    }

    pub fn as_object_mut(&mut self) -> Option<&mut BTreeMap<String, Json>> {
        match self {
            Json::Object(map) => Some(map),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Json]> {
        match self {
            Json::Array(values) => Some(values),
            _ => None,
        }
    }

    pub fn as_array_mut(&mut self) -> Option<&mut Vec<Json>> {
        match self {
            Json::Array(values) => Some(values),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::String(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Json::Number(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        self.as_f64().map(|value| value as i64)
    }

    pub fn as_u64(&self) -> Option<u64> {
        self.as_f64()
            .filter(|value| *value >= 0.0)
            .map(|value| value as u64)
    }

    pub fn as_usize(&self) -> Option<usize> {
        self.as_u64().map(|value| value as usize)
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Json::Null)
    }

    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(Json::as_str)
    }

    pub fn get_string(&self, key: &str) -> Option<String> {
        self.get_str(key).map(ToOwned::to_owned)
    }

    pub fn get_bool(&self, key: &str) -> Option<bool> {
        self.get(key).and_then(Json::as_bool)
    }

    pub fn get_i64(&self, key: &str) -> Option<i64> {
        self.get(key).and_then(Json::as_i64)
    }

    pub fn get_f64(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(Json::as_f64)
    }

    pub fn get_usize(&self, key: &str) -> Option<usize> {
        self.get(key).and_then(Json::as_usize)
    }

    pub fn get_array(&self, key: &str) -> Option<&[Json]> {
        self.get(key).and_then(Json::as_array)
    }

    pub fn get_object(&self, key: &str) -> Option<&BTreeMap<String, Json>> {
        self.get(key).and_then(Json::as_object)
    }

    pub fn get_str_array(&self, key: &str) -> Vec<String> {
        self.get_array(key)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Json::as_str)
                    .map(ToOwned::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    }
}

fn push_indent(out: &mut String, indent: usize) {
    for _ in 0..indent {
        out.push_str("  ");
    }
}

fn write_number(value: f64, out: &mut String) {
    if !value.is_finite() {
        out.push_str("null");
        return;
    }
    if value == 0.0 {
        out.push('0');
        return;
    }
    if value.fract() == 0.0 && value.abs() <= 9_007_199_254_740_992.0 {
        out.push_str(&format!("{}", value as i64));
    } else {
        out.push_str(&format!("{value}"));
    }
}

fn write_escaped_string(value: &str, out: &mut String) {
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", ch as u32)),
            ch => out.push(ch),
        }
    }
    out.push('"');
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    depth: usize,
}

impl Parser {
    fn skip_whitespace(&mut self) {
        while let Some(ch) = self.chars.get(self.pos) {
            if matches!(ch, ' ' | '\n' | '\r' | '\t') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<char> {
        let ch = self.peek();
        if ch.is_some() {
            self.pos += 1;
        }
        ch
    }

    fn line_column(&self) -> (usize, usize) {
        let mut line = 1;
        let mut column = 1;
        for ch in &self.chars[..self.pos.min(self.chars.len())] {
            if *ch == '\n' {
                line += 1;
                column = 1;
            } else {
                column += 1;
            }
        }
        (line, column)
    }

    fn error(&self, kind: ParserErrorKind) -> JsonError {
        let (line, column) = self.line_column();
        JsonError::new(kind, line, column)
    }

    fn parse_value(&mut self) -> std::result::Result<Json, JsonError> {
        self.skip_whitespace();
        let Some(ch) = self.peek() else {
            return Err(self.error(ParserErrorKind::UnexpectedEnd));
        };
        match ch {
            '{' => self.parse_object(),
            '[' => self.parse_array(),
            '"' => self.parse_string().map(Json::String),
            't' => self.parse_literal("true", Json::Bool(true)),
            'f' => self.parse_literal("false", Json::Bool(false)),
            'n' => self.parse_literal("null", Json::Null),
            '-' | '0'..='9' => self.parse_number(),
            other => Err(self.error(ParserErrorKind::Unexpected(other))),
        }
    }

    fn enter(&mut self) -> std::result::Result<(), JsonError> {
        self.depth += 1;
        if self.depth > 128 {
            return Err(self.error(ParserErrorKind::TooDeep));
        }
        Ok(())
    }

    fn parse_literal(
        &mut self,
        expected: &'static str,
        value: Json,
    ) -> std::result::Result<Json, JsonError> {
        for expected_ch in expected.chars() {
            match self.next() {
                Some(ch) if ch == expected_ch => {}
                Some(_) => return Err(self.error(ParserErrorKind::Expected(expected))),
                None => return Err(self.error(ParserErrorKind::UnexpectedEnd)),
            }
        }
        Ok(value)
    }

    fn parse_object(&mut self) -> std::result::Result<Json, JsonError> {
        self.enter()?;
        self.next(); // {
        let mut map = BTreeMap::new();
        self.skip_whitespace();
        if self.peek() == Some('}') {
            self.next();
            self.depth -= 1;
            return Ok(Json::Object(map));
        }
        loop {
            self.skip_whitespace();
            match self.next() {
                Some('"') => {
                    self.pos -= 1;
                }
                Some(_) => return Err(self.error(ParserErrorKind::Expected("a string key"))),
                None => return Err(self.error(ParserErrorKind::UnexpectedEnd)),
            }
            let key = self.parse_string()?;
            self.skip_whitespace();
            match self.next() {
                Some(':') => {}
                Some(_) => return Err(self.error(ParserErrorKind::Expected("':'"))),
                None => return Err(self.error(ParserErrorKind::UnexpectedEnd)),
            }
            let value = self.parse_value()?;
            map.insert(key, value);
            self.skip_whitespace();
            match self.next() {
                Some(',') => continue,
                Some('}') => break,
                Some(_) => return Err(self.error(ParserErrorKind::Expected("',' or '}'"))),
                None => return Err(self.error(ParserErrorKind::UnexpectedEnd)),
            }
        }
        self.depth -= 1;
        Ok(Json::Object(map))
    }

    fn parse_array(&mut self) -> std::result::Result<Json, JsonError> {
        self.enter()?;
        self.next(); // [
        let mut values = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(']') {
            self.next();
            self.depth -= 1;
            return Ok(Json::Array(values));
        }
        loop {
            values.push(self.parse_value()?);
            self.skip_whitespace();
            match self.next() {
                Some(',') => continue,
                Some(']') => break,
                Some(_) => return Err(self.error(ParserErrorKind::Expected("',' or ']'"))),
                None => return Err(self.error(ParserErrorKind::UnexpectedEnd)),
            }
        }
        self.depth -= 1;
        Ok(Json::Array(values))
    }

    fn parse_string(&mut self) -> std::result::Result<String, JsonError> {
        match self.next() {
            Some('"') => {}
            Some(_) => return Err(self.error(ParserErrorKind::Expected("'\"'"))),
            None => return Err(self.error(ParserErrorKind::UnexpectedEnd)),
        }
        let mut out = String::new();
        loop {
            match self.next() {
                Some('"') => return Ok(out),
                Some('\\') => {
                    let escaped = self
                        .next()
                        .ok_or_else(|| self.error(ParserErrorKind::UnexpectedEnd))?;
                    match escaped {
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        '/' => out.push('/'),
                        'b' => out.push('\u{08}'),
                        'f' => out.push('\u{0c}'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        'u' => {
                            let code = self.parse_hex4()?;
                            if (0xD800..=0xDBFF).contains(&code) {
                                // High surrogate: require a low surrogate.
                                if self.next() != Some('\\') || self.next() != Some('u') {
                                    return Err(self.error(ParserErrorKind::InvalidUnicode));
                                }
                                let low = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return Err(self.error(ParserErrorKind::InvalidUnicode));
                                }
                                let combined = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                                out.push(
                                    char::from_u32(combined).ok_or_else(|| {
                                        self.error(ParserErrorKind::InvalidUnicode)
                                    })?,
                                );
                            } else if (0xDC00..=0xDFFF).contains(&code) {
                                return Err(self.error(ParserErrorKind::InvalidUnicode));
                            } else {
                                out.push(
                                    char::from_u32(code).ok_or_else(|| {
                                        self.error(ParserErrorKind::InvalidUnicode)
                                    })?,
                                );
                            }
                        }
                        _ => return Err(self.error(ParserErrorKind::InvalidEscape)),
                    }
                }
                Some(ch) if (ch as u32) < 0x20 => {
                    return Err(self.error(ParserErrorKind::InvalidControl));
                }
                Some(ch) => out.push(ch),
                None => return Err(self.error(ParserErrorKind::UnexpectedEnd)),
            }
        }
    }

    fn parse_hex4(&mut self) -> std::result::Result<u32, JsonError> {
        let mut value = 0u32;
        for _ in 0..4 {
            let ch = self
                .next()
                .ok_or_else(|| self.error(ParserErrorKind::UnexpectedEnd))?;
            let digit = ch
                .to_digit(16)
                .ok_or_else(|| self.error(ParserErrorKind::InvalidUnicode))?;
            value = value * 16 + digit;
        }
        Ok(value)
    }

    fn parse_number(&mut self) -> std::result::Result<Json, JsonError> {
        let start = self.pos;
        if self.peek() == Some('-') {
            self.next();
        }
        match self.peek() {
            Some('0') => {
                self.next();
            }
            Some(ch) if ch.is_ascii_digit() => {
                while matches!(self.peek(), Some(ch) if ch.is_ascii_digit()) {
                    self.next();
                }
            }
            _ => return Err(self.error(ParserErrorKind::InvalidNumber)),
        }
        if self.peek() == Some('.') {
            self.next();
            if !matches!(self.peek(), Some(ch) if ch.is_ascii_digit()) {
                return Err(self.error(ParserErrorKind::InvalidNumber));
            }
            while matches!(self.peek(), Some(ch) if ch.is_ascii_digit()) {
                self.next();
            }
        }
        if matches!(self.peek(), Some('e') | Some('E')) {
            self.next();
            if matches!(self.peek(), Some('+') | Some('-')) {
                self.next();
            }
            if !matches!(self.peek(), Some(ch) if ch.is_ascii_digit()) {
                return Err(self.error(ParserErrorKind::InvalidNumber));
            }
            while matches!(self.peek(), Some(ch) if ch.is_ascii_digit()) {
                self.next();
            }
        }
        let text: String = self.chars[start..self.pos].iter().collect();
        let value: f64 = text
            .parse()
            .map_err(|_| self.error(ParserErrorKind::InvalidNumber))?;
        if !value.is_finite() {
            return Err(self.error(ParserErrorKind::InvalidNumber));
        }
        Ok(Json::Number(value))
    }
}

impl From<&str> for Json {
    fn from(value: &str) -> Self {
        Json::String(value.to_string())
    }
}

impl From<String> for Json {
    fn from(value: String) -> Self {
        Json::String(value)
    }
}

impl From<&String> for Json {
    fn from(value: &String) -> Self {
        Json::String(value.clone())
    }
}

impl From<bool> for Json {
    fn from(value: bool) -> Self {
        Json::Bool(value)
    }
}

impl From<f64> for Json {
    fn from(value: f64) -> Self {
        Json::Number(value)
    }
}

impl From<f32> for Json {
    fn from(value: f32) -> Self {
        Json::Number(value as f64)
    }
}

impl From<i64> for Json {
    fn from(value: i64) -> Self {
        Json::Number(value as f64)
    }
}

impl From<i32> for Json {
    fn from(value: i32) -> Self {
        Json::Number(value as f64)
    }
}

impl From<u64> for Json {
    fn from(value: u64) -> Self {
        Json::Number(value as f64)
    }
}

impl From<u32> for Json {
    fn from(value: u32) -> Self {
        Json::Number(value as f64)
    }
}

impl From<usize> for Json {
    fn from(value: usize) -> Self {
        Json::Number(value as f64)
    }
}

impl From<Vec<Json>> for Json {
    fn from(value: Vec<Json>) -> Self {
        Json::Array(value)
    }
}

impl From<Vec<String>> for Json {
    fn from(value: Vec<String>) -> Self {
        Json::Array(value.into_iter().map(Json::String).collect())
    }
}

impl From<Option<String>> for Json {
    fn from(value: Option<String>) -> Self {
        value.map(Json::String).unwrap_or(Json::Null)
    }
}

impl From<Option<f64>> for Json {
    fn from(value: Option<f64>) -> Self {
        value.map(Json::Number).unwrap_or(Json::Null)
    }
}

impl From<Option<&str>> for Json {
    fn from(value: Option<&str>) -> Self {
        value
            .map(|text| Json::String(text.to_string()))
            .unwrap_or(Json::Null)
    }
}

impl From<&Option<String>> for Json {
    fn from(value: &Option<String>) -> Self {
        value.clone().map(Json::String).unwrap_or(Json::Null)
    }
}

impl From<BTreeMap<String, Json>> for Json {
    fn from(value: BTreeMap<String, Json>) -> Self {
        Json::Object(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_nested_values_and_unicode() {
        let value = Json::object_from([
            ("name", Json::from("สวัสดี 🌏")),
            (
                "items",
                Json::array_from([Json::from(1), Json::from(true), Json::Null]),
            ),
            (
                "nested",
                Json::object_from([("key", Json::from("a\"b\\c\n"))]),
            ),
        ]);
        let text = value.stringify();
        assert_eq!(Json::parse(&text).unwrap(), value);
        assert!(value.pretty().contains("\n"));
    }

    #[test]
    fn parses_numbers_and_escapes() {
        let value = Json::parse(
            r#"{"a": -12.5e2, "b": "\u0e2a\u0e27\u0e31\u0e2a\u0e14\u0e35", "c": "\ud83c\udf0d"}"#,
        )
        .unwrap();
        assert_eq!(value.get_f64("a"), Some(-1250.0));
        assert_eq!(value.get_str("b"), Some("สวัสดี"));
        assert_eq!(value.get_str("c"), Some("🌍"));
    }

    #[test]
    fn rejects_invalid_json() {
        assert!(Json::parse("{\"a\": }").is_err());
        assert!(Json::parse("[1, 2,]").is_err());
        assert!(Json::parse("01").is_err());
        assert!(Json::parse("\"\\ud800\"").is_err());
        assert!(Json::parse("[1] trailing").is_err());
    }

    #[test]
    fn integer_serialization_has_no_decimal_point() {
        assert_eq!(Json::from(3u64).stringify(), "3");
        assert_eq!(Json::from(3.5).stringify(), "3.5");
    }
}
