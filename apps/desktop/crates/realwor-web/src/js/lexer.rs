//! JavaScript lexer foundation.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keyword {
    Var,
    Let,
    Const,
    Function,
    Return,
    If,
    Else,
    While,
    For,
    Break,
    Continue,
    Throw,
    Try,
    Catch,
    Finally,
    Switch,
    Case,
    Default,
    Delete,
    Typeof,
    This,
    In,
    Of,
    New,
    True,
    False,
    Null,
}

impl Keyword {
    pub fn from_identifier(value: &str) -> Option<Self> {
        Some(match value {
            "var" => Self::Var,
            "let" => Self::Let,
            "const" => Self::Const,
            "function" => Self::Function,
            "return" => Self::Return,
            "if" => Self::If,
            "else" => Self::Else,
            "while" => Self::While,
            "for" => Self::For,
            "break" => Self::Break,
            "continue" => Self::Continue,
            "throw" => Self::Throw,
            "try" => Self::Try,
            "catch" => Self::Catch,
            "finally" => Self::Finally,
            "switch" => Self::Switch,
            "case" => Self::Case,
            "default" => Self::Default,
            "delete" => Self::Delete,
            "typeof" => Self::Typeof,
            "this" => Self::This,
            "in" => Self::In,
            "of" => Self::Of,
            "new" => Self::New,
            "true" => Self::True,
            "false" => Self::False,
            "null" => Self::Null,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Punctuator {
    LeftBrace,
    RightBrace,
    LeftParen,
    RightParen,
    LeftBracket,
    RightBracket,
    Semicolon,
    Comma,
    Dot,
    Colon,
    Question,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Assign,
    Equal,
    NotEqual,
    StrictEqual,
    StrictNotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    AndAnd,
    OrOr,
    Bang,
    PlusPlus,
    MinusMinus,
    PlusAssign,
    MinusAssign,
    StarAssign,
    SlashAssign,
    PercentAssign,
    Arrow,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    Identifier(String),
    Number(f64),
    String(String),
    /// Raw contents between backticks; the parser expands `${...}` parts.
    Template(String),
    Keyword(Keyword),
    Punctuator(Punctuator),
    End,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsError {
    pub message: String,
    pub position: usize,
}

impl JsError {
    pub fn new(message: impl Into<String>, position: usize) -> Self {
        Self {
            message: message.into(),
            position,
        }
    }
}

impl fmt::Display for JsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "JavaScript error at byte {}: {}",
            self.position, self.message
        )
    }
}

impl std::error::Error for JsError {}

/// Tokenize a JavaScript source string.
pub fn tokenize(source: &str) -> Result<Vec<Token>, JsError> {
    Lexer::new(source).tokenize()
}

struct Lexer<'a> {
    source: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Lexer<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            source,
            bytes: source.as_bytes(),
            pos: 0,
        }
    }

    fn tokenize(mut self) -> Result<Vec<Token>, JsError> {
        let mut tokens = Vec::new();
        loop {
            self.skip_trivia()?;
            if self.pos >= self.bytes.len() {
                tokens.push(Token {
                    kind: TokenKind::End,
                    span: Span {
                        start: self.pos,
                        end: self.pos,
                    },
                });
                return Ok(tokens);
            }
            tokens.push(self.next_token()?);
        }
    }

    fn skip_trivia(&mut self) -> Result<(), JsError> {
        loop {
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
                self.pos += 1;
            }
            if self.starts_with("//") {
                self.pos += 2;
                while self.pos < self.bytes.len() && self.bytes[self.pos] != b'\n' {
                    self.pos += 1;
                }
                continue;
            }
            if self.starts_with("/*") {
                let start = self.pos;
                self.pos += 2;
                let Some(rel) = self.source[self.pos..].find("*/") else {
                    return Err(JsError::new("unterminated block comment", start));
                };
                self.pos += rel + 2;
                continue;
            }
            return Ok(());
        }
    }

    fn next_token(&mut self) -> Result<Token, JsError> {
        let start = self.pos;
        let ch = self.source[self.pos..]
            .chars()
            .next()
            .ok_or_else(|| JsError::new("unexpected end of input", self.pos))?;

        if ch.is_ascii_alphabetic() || ch == '_' || ch == '$' {
            return self.identifier(start);
        }
        if ch.is_ascii_digit() || (ch == '.' && self.next_is_digit()) {
            return self.number(start);
        }
        if ch == '"' || ch == '\'' {
            return self.string(start, ch);
        }
        if ch == '`' {
            return self.template(start);
        }
        if let Some((punctuator, length)) = punctuator_at(&self.source[self.pos..]) {
            self.pos += length;
            return Ok(Token {
                kind: TokenKind::Punctuator(punctuator),
                span: Span {
                    start,
                    end: self.pos,
                },
            });
        }
        Err(JsError::new(format!("unexpected character '{ch}'"), start))
    }

    fn identifier(&mut self, start: usize) -> Result<Token, JsError> {
        self.pos += 1;
        while self.pos < self.bytes.len() {
            let ch = self.bytes[self.pos] as char;
            if ch.is_ascii_alphanumeric() || ch == '_' || ch == '$' {
                self.pos += 1;
            } else {
                break;
            }
        }
        let text = &self.source[start..self.pos];
        let kind = match Keyword::from_identifier(text) {
            Some(keyword) => TokenKind::Keyword(keyword),
            None => TokenKind::Identifier(text.to_string()),
        };
        Ok(Token {
            kind,
            span: Span {
                start,
                end: self.pos,
            },
        })
    }

    fn number(&mut self, start: usize) -> Result<Token, JsError> {
        if self.starts_with("0x") || self.starts_with("0X") {
            self.pos += 2;
            let digits_start = self.pos;
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_hexdigit() {
                self.pos += 1;
            }
            if digits_start == self.pos {
                return Err(JsError::new("invalid hexadecimal literal", start));
            }
            let value = u64::from_str_radix(&self.source[digits_start..self.pos], 16)
                .map(|value| value as f64)
                .map_err(|_| JsError::new("invalid hexadecimal literal", start))?;
            return Ok(Token {
                kind: TokenKind::Number(value),
                span: Span {
                    start,
                    end: self.pos,
                },
            });
        }

        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
            self.pos += 1;
        }
        if self.pos < self.bytes.len() && self.bytes[self.pos] == b'.' {
            self.pos += 1;
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
                self.pos += 1;
            }
        }
        if self.pos < self.bytes.len()
            && (self.bytes[self.pos] == b'e' || self.bytes[self.pos] == b'E')
        {
            let exponent_start = self.pos;
            self.pos += 1;
            if self.pos < self.bytes.len()
                && (self.bytes[self.pos] == b'+' || self.bytes[self.pos] == b'-')
            {
                self.pos += 1;
            }
            let digits_start = self.pos;
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
                self.pos += 1;
            }
            if digits_start == self.pos {
                return Err(JsError::new("invalid exponent", exponent_start));
            }
        }
        let text = &self.source[start..self.pos];
        let value = text
            .parse::<f64>()
            .map_err(|_| JsError::new("invalid number literal", start))?;
        Ok(Token {
            kind: TokenKind::Number(value),
            span: Span {
                start,
                end: self.pos,
            },
        })
    }

    fn next_is_digit(&self) -> bool {
        self.bytes.get(self.pos + 1).is_some_and(u8::is_ascii_digit)
    }

    fn template(&mut self, start: usize) -> Result<Token, JsError> {
        let content_start = self.pos + 1;
        let closing = scan_template(self.source, content_start)?;
        let raw = self.source[content_start..closing].to_string();
        self.pos = closing + 1;
        Ok(Token {
            kind: TokenKind::Template(raw),
            span: Span {
                start,
                end: self.pos,
            },
        })
    }

    fn string(&mut self, start: usize, quote: char) -> Result<Token, JsError> {
        self.pos += 1;
        let mut value = String::new();
        loop {
            if self.pos >= self.bytes.len() {
                return Err(JsError::new("unterminated string literal", start));
            }
            let ch = self.source[self.pos..]
                .chars()
                .next()
                .ok_or_else(|| JsError::new("unexpected end of input", self.pos))?;
            self.pos += ch.len_utf8();
            if ch == quote {
                return Ok(Token {
                    kind: TokenKind::String(value),
                    span: Span {
                        start,
                        end: self.pos,
                    },
                });
            }
            if ch == '\\' {
                if self.pos >= self.bytes.len() {
                    return Err(JsError::new("unterminated escape sequence", self.pos));
                }
                let escaped = self.bytes[self.pos] as char;
                self.pos += 1;
                match escaped {
                    'n' => value.push('\n'),
                    'r' => value.push('\r'),
                    't' => value.push('\t'),
                    '\\' => value.push('\\'),
                    '\'' => value.push('\''),
                    '"' => value.push('"'),
                    '0' => value.push('\0'),
                    'u' => {
                        if self.pos + 4 > self.bytes.len() {
                            return Err(JsError::new("invalid unicode escape", self.pos));
                        }
                        let hex = &self.source[self.pos..self.pos + 4];
                        let code = u32::from_str_radix(hex, 16)
                            .map_err(|_| JsError::new("invalid unicode escape", self.pos))?;
                        value.push(
                            char::from_u32(code).ok_or_else(|| {
                                JsError::new("invalid unicode code point", self.pos)
                            })?,
                        );
                        self.pos += 4;
                    }
                    other => value.push(other),
                }
            } else if ch == '\n' || ch == '\r' {
                return Err(JsError::new("newline in string literal", start));
            } else {
                value.push(ch);
            }
        }
    }

    fn starts_with(&self, prefix: &str) -> bool {
        self.source[self.pos..].starts_with(prefix)
    }
}

/// Find the closing backtick of a template literal whose content starts at
/// `start` (byte offset just after the opening backtick). `${ ... }`
/// interpolations may contain strings, comments, nested templates and braces.
pub(crate) fn scan_template(source: &str, start: usize) -> Result<usize, JsError> {
    let mut pos = start;
    while let Some(ch) = source[pos..].chars().next() {
        match ch {
            '\\' => {
                pos += 1;
                if let Some(next) = source[pos..].chars().next() {
                    pos += next.len_utf8();
                }
            }
            '`' => return Ok(pos),
            '$' if source[pos + 1..].starts_with('{') => {
                pos += 2;
                pos = skip_template_expression(source, pos)?;
            }
            _ => pos += ch.len_utf8(),
        }
    }
    Err(JsError::new("unterminated template literal", start))
}

/// Given a byte offset just after `${`, return the byte offset just after the
/// matching `}`.
pub(crate) fn skip_template_expression(source: &str, mut pos: usize) -> Result<usize, JsError> {
    let mut depth = 1usize;
    while let Some(ch) = source[pos..].chars().next() {
        match ch {
            '\'' | '"' => {
                pos += 1;
                pos = skip_js_string(source, pos, ch)?;
            }
            '`' => {
                pos += 1;
                let closing = scan_template(source, pos)?;
                pos = closing + 1;
            }
            '/' if source[pos..].starts_with("//") => {
                pos += 2;
                while let Some(comment) = source[pos..].chars().next() {
                    pos += comment.len_utf8();
                    if comment == '\n' {
                        break;
                    }
                }
            }
            '/' if source[pos..].starts_with("/*") => {
                let comment_start = pos;
                pos += 2;
                let Some(relative) = source[pos..].find("*/") else {
                    return Err(JsError::new("unterminated block comment", comment_start));
                };
                pos += relative + 2;
            }
            '{' => {
                depth += 1;
                pos += 1;
            }
            '}' => {
                depth -= 1;
                pos += 1;
                if depth == 0 {
                    return Ok(pos);
                }
            }
            _ => pos += ch.len_utf8(),
        }
    }
    Err(JsError::new("unterminated template expression", pos))
}

fn skip_js_string(source: &str, mut pos: usize, quote: char) -> Result<usize, JsError> {
    while let Some(ch) = source[pos..].chars().next() {
        pos += ch.len_utf8();
        match ch {
            '\\' => {
                if let Some(next) = source[pos..].chars().next() {
                    pos += next.len_utf8();
                }
            }
            ch if ch == quote => return Ok(pos),
            '\n' | '\r' => return Err(JsError::new("newline in string literal", pos)),
            _ => {}
        }
    }
    Err(JsError::new("unterminated string literal", pos))
}

fn punctuator_at(input: &str) -> Option<(Punctuator, usize)> {
    const TABLE: &[(&str, Punctuator)] = &[
        ("===", Punctuator::StrictEqual),
        ("!==", Punctuator::StrictNotEqual),
        ("=>", Punctuator::Arrow),
        ("==", Punctuator::Equal),
        ("!=", Punctuator::NotEqual),
        ("<=", Punctuator::LessEqual),
        (">=", Punctuator::GreaterEqual),
        ("&&", Punctuator::AndAnd),
        ("||", Punctuator::OrOr),
        ("++", Punctuator::PlusPlus),
        ("--", Punctuator::MinusMinus),
        ("+=", Punctuator::PlusAssign),
        ("-=", Punctuator::MinusAssign),
        ("*=", Punctuator::StarAssign),
        ("/=", Punctuator::SlashAssign),
        ("%=", Punctuator::PercentAssign),
        ("{", Punctuator::LeftBrace),
        ("}", Punctuator::RightBrace),
        ("(", Punctuator::LeftParen),
        (")", Punctuator::RightParen),
        ("[", Punctuator::LeftBracket),
        ("]", Punctuator::RightBracket),
        (";", Punctuator::Semicolon),
        (",", Punctuator::Comma),
        (".", Punctuator::Dot),
        (":", Punctuator::Colon),
        ("?", Punctuator::Question),
        ("+", Punctuator::Plus),
        ("-", Punctuator::Minus),
        ("*", Punctuator::Star),
        ("/", Punctuator::Slash),
        ("%", Punctuator::Percent),
        ("=", Punctuator::Assign),
        ("<", Punctuator::Less),
        (">", Punctuator::Greater),
        ("!", Punctuator::Bang),
    ];
    for (text, punctuator) in TABLE {
        if input.starts_with(text) {
            return Some((*punctuator, text.len()));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenizes_keywords_identifiers_numbers_and_strings() {
        let tokens = tokenize("let x = 1.5e2; const s = 'a\\n' + \"b\";").unwrap();
        assert_eq!(tokens[0].kind, TokenKind::Keyword(Keyword::Let));
        assert_eq!(tokens[1].kind, TokenKind::Identifier("x".to_string()));
        assert_eq!(tokens[2].kind, TokenKind::Punctuator(Punctuator::Assign));
        assert_eq!(tokens[3].kind, TokenKind::Number(150.0));
        assert_eq!(tokens[4].kind, TokenKind::Punctuator(Punctuator::Semicolon));
        assert_eq!(tokens[5].kind, TokenKind::Keyword(Keyword::Const));
        assert_eq!(tokens[6].kind, TokenKind::Identifier("s".to_string()));
        assert_eq!(tokens[7].kind, TokenKind::Punctuator(Punctuator::Assign));
        assert_eq!(tokens[8].kind, TokenKind::String("a\n".to_string()));
        assert_eq!(tokens[9].kind, TokenKind::Punctuator(Punctuator::Plus));
        assert_eq!(tokens[10].kind, TokenKind::String("b".to_string()));
        assert_eq!(
            tokens[11].kind,
            TokenKind::Punctuator(Punctuator::Semicolon)
        );
        assert_eq!(tokens[12].kind, TokenKind::End);
    }

    #[test]
    fn skips_comments_and_recognizes_long_operators() {
        let tokens = tokenize("x // line\n === y /* block */ !== z;").unwrap();
        assert_eq!(tokens[0].kind, TokenKind::Identifier("x".to_string()));
        assert_eq!(
            tokens[1].kind,
            TokenKind::Punctuator(Punctuator::StrictEqual)
        );
        assert_eq!(tokens[2].kind, TokenKind::Identifier("y".to_string()));
        assert_eq!(
            tokens[3].kind,
            TokenKind::Punctuator(Punctuator::StrictNotEqual)
        );
        assert_eq!(tokens[4].kind, TokenKind::Identifier("z".to_string()));
        assert_eq!(tokens[5].kind, TokenKind::Punctuator(Punctuator::Semicolon));
    }

    #[test]
    fn reports_unterminated_tokens() {
        assert_eq!(
            tokenize("'abc").unwrap_err().message,
            "unterminated string literal"
        );
        assert_eq!(
            tokenize("/* nope").unwrap_err().message,
            "unterminated block comment"
        );
        assert!(tokenize("x = #").is_err());
    }

    #[test]
    fn tokenizes_extended_language_keywords() {
        let tokens = tokenize(
            "for break continue try catch finally switch case default throw delete typeof this in of",
        )
        .unwrap();
        let keywords: Vec<Keyword> = tokens
            .iter()
            .filter_map(|token| match token.kind {
                TokenKind::Keyword(keyword) => Some(keyword),
                _ => None,
            })
            .collect();
        assert_eq!(
            keywords,
            vec![
                Keyword::For,
                Keyword::Break,
                Keyword::Continue,
                Keyword::Try,
                Keyword::Catch,
                Keyword::Finally,
                Keyword::Switch,
                Keyword::Case,
                Keyword::Default,
                Keyword::Throw,
                Keyword::Delete,
                Keyword::Typeof,
                Keyword::This,
                Keyword::In,
                Keyword::Of,
            ]
        );
        assert_eq!(tokens.last().unwrap().kind, TokenKind::End);
    }

    #[test]
    fn tokenizes_arrow_and_update_operators() {
        let tokens = tokenize("x => x++; --y; a != b").unwrap();
        assert_eq!(tokens[1].kind, TokenKind::Punctuator(Punctuator::Arrow));
        assert_eq!(tokens[3].kind, TokenKind::Punctuator(Punctuator::PlusPlus));
        assert_eq!(
            tokens[5].kind,
            TokenKind::Punctuator(Punctuator::MinusMinus)
        );
        assert_eq!(tokens[9].kind, TokenKind::Punctuator(Punctuator::NotEqual));
    }

    #[test]
    fn tokenizes_template_literals_with_interpolation() {
        let tokens = tokenize("`a ${1 + 2} b`").unwrap();
        assert_eq!(
            tokens[0].kind,
            TokenKind::Template("a ${1 + 2} b".to_string())
        );
        assert_eq!(tokens[1].kind, TokenKind::End);

        let nested = tokenize("`a ${`b ${c}`} d`").unwrap();
        assert_eq!(
            nested[0].kind,
            TokenKind::Template("a ${`b ${c}`} d".to_string())
        );

        assert_eq!(
            tokenize("`unterminated").unwrap_err().message,
            "unterminated template literal"
        );
        assert_eq!(
            tokenize("`x ${1 + ").unwrap_err().message,
            "unterminated template expression"
        );
    }
}
