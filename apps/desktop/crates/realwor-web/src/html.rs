//! HTML tokenization and entity decoding.
//!
//! This is a hand-written, pure-Rust foundation for the Realwor web engine. It
//! currently implements the common HTML tokenizer states needed by the DOM
//! builder: markup declarations, comments, start/end tags, attributes and
//! text. It is intentionally explicit so later milestones can extend it toward
//! the full HTML5 tokenizer without replacing the public boundary.

use std::fmt;

/// One lexical HTML token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Token {
    Doctype(String),
    StartTag {
        name: String,
        attributes: Vec<Attribute>,
        self_closing: bool,
    },
    EndTag(String),
    Comment(String),
    Text(String),
}

/// A tag attribute. Names are ASCII-lowercased; values are raw tokenizer text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attribute {
    pub name: String,
    pub value: String,
}

/// Tokenizer/parser error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HtmlError {
    UnexpectedEof(&'static str),
    EmptyTagName,
}

impl fmt::Display for HtmlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedEof(context) => write!(f, "unexpected end of input in {context}"),
            Self::EmptyTagName => write!(f, "empty tag name"),
        }
    }
}

impl std::error::Error for HtmlError {}

/// Stateful HTML tokenizer over a borrowed UTF-8 string.
pub struct Tokenizer<'a> {
    input: &'a str,
    pos: usize,
}

impl<'a> Tokenizer<'a> {
    pub fn new(input: &'a str) -> Self {
        Self { input, pos: 0 }
    }

    /// Consume the whole input and return its tokens.
    pub fn tokenize(mut self) -> Result<Vec<Token>, HtmlError> {
        let mut tokens = Vec::new();
        while let Some(token) = self.next_token()? {
            tokens.push(token);
        }
        Ok(tokens)
    }

    /// Read the next token, or `None` at end of input.
    pub fn next_token(&mut self) -> Result<Option<Token>, HtmlError> {
        if self.pos >= self.input.len() {
            return Ok(None);
        }
        if !self.starts_with("<") {
            return Ok(Some(self.read_text()));
        }

        if self.starts_with("<!--") {
            return Ok(Some(self.read_comment()?));
        }
        if self.starts_with_ascii_case_insensitive("<!doctype") {
            return Ok(Some(self.read_doctype()?));
        }
        if self.starts_with("</") {
            return Ok(Some(self.read_end_tag()?));
        }
        if self.starts_with("<!") {
            // Bogus declaration: preserve it as a comment while consuming to `>`.
            return Ok(Some(self.read_bogus_comment()?));
        }
        if self.tag_name_starts_after_lt() {
            return Ok(Some(self.read_start_tag()?));
        }

        // A literal `<` that does not open markup is text.
        self.pos += 1;
        Ok(Some(Token::Text("<".to_string())))
    }

    fn rest(&self) -> &'a str {
        &self.input[self.pos..]
    }

    fn starts_with(&self, prefix: &str) -> bool {
        self.rest().starts_with(prefix)
    }

    fn starts_with_ascii_case_insensitive(&self, prefix: &str) -> bool {
        let rest = self.rest();
        rest.get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
    }

    fn tag_name_starts_after_lt(&self) -> bool {
        self.input
            .as_bytes()
            .get(self.pos + 1)
            .is_some_and(u8::is_ascii_alphabetic)
    }

    fn read_text(&mut self) -> Token {
        let start = self.pos;
        let end = self.input[self.pos..]
            .find('<')
            .map_or(self.input.len(), |offset| self.pos + offset);
        self.pos = end;
        Token::Text(self.input[start..end].to_string())
    }

    fn read_comment(&mut self) -> Result<Token, HtmlError> {
        let start = self.pos + 4;
        let Some(rel_end) = self.input[start..].find("-->") else {
            return Err(HtmlError::UnexpectedEof("comment"));
        };
        let end = start + rel_end;
        let text = self.input[start..end].to_string();
        self.pos = end + 3;
        Ok(Token::Comment(text))
    }

    fn read_bogus_comment(&mut self) -> Result<Token, HtmlError> {
        let start = self.pos + 2;
        let Some(rel_end) = self.input[start..].find('>') else {
            return Err(HtmlError::UnexpectedEof("declaration"));
        };
        let end = start + rel_end;
        let text = self.input[start..end].to_string();
        self.pos = end + 1;
        Ok(Token::Comment(text))
    }

    fn read_doctype(&mut self) -> Result<Token, HtmlError> {
        let start = self.pos + "<!doctype".len();
        let Some(rel_end) = self.input[start..].find('>') else {
            return Err(HtmlError::UnexpectedEof("doctype"));
        };
        let end = start + rel_end;
        let raw = self.input[start..end].trim();
        let name = raw
            .split_ascii_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        self.pos = end + 1;
        Ok(Token::Doctype(name))
    }

    fn read_end_tag(&mut self) -> Result<Token, HtmlError> {
        let start = self.pos + 2;
        let Some(rel_end) = self.input[start..].find('>') else {
            return Err(HtmlError::UnexpectedEof("end tag"));
        };
        let end = start + rel_end;
        let raw = self.input[start..end].trim();
        let name = raw
            .split_ascii_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if name.is_empty() {
            return Err(HtmlError::EmptyTagName);
        }
        self.pos = end + 1;
        Ok(Token::EndTag(name))
    }

    fn read_start_tag(&mut self) -> Result<Token, HtmlError> {
        self.pos += 1; // '<'
        let name_start = self.pos;
        while let Some(byte) = self.input.as_bytes().get(self.pos) {
            if byte.is_ascii_whitespace() || *byte == b'/' || *byte == b'>' {
                break;
            }
            self.pos += 1;
        }
        if name_start == self.pos {
            return Err(HtmlError::EmptyTagName);
        }
        let name = self.input[name_start..self.pos].to_ascii_lowercase();
        let mut attributes = Vec::new();
        let mut self_closing = false;

        loop {
            self.skip_ascii_whitespace();
            let Some(byte) = self.input.as_bytes().get(self.pos).copied() else {
                return Err(HtmlError::UnexpectedEof("start tag"));
            };
            match byte {
                b'>' => {
                    self.pos += 1;
                    break;
                }
                b'/' => {
                    if self.rest().starts_with("/>") {
                        self.pos += 2;
                        self_closing = true;
                        break;
                    }
                    self.pos += 1;
                }
                _ => {
                    let attr_start = self.pos;
                    while let Some(b) = self.input.as_bytes().get(self.pos) {
                        if b.is_ascii_whitespace() || *b == b'=' || *b == b'>' || *b == b'/' {
                            break;
                        }
                        self.pos += 1;
                    }
                    if attr_start == self.pos {
                        // Stray delimiter (for example a leading `=`). Skip it
                        // and continue scanning the tag rather than looping.
                        self.pos += 1;
                        continue;
                    }
                    let attr_name = self.input[attr_start..self.pos].to_ascii_lowercase();
                    self.skip_ascii_whitespace();
                    let mut value = String::new();
                    if self.input.as_bytes().get(self.pos) == Some(&b'=') {
                        self.pos += 1;
                        self.skip_ascii_whitespace();
                        value = self.read_attribute_value();
                    }
                    attributes.push(Attribute {
                        name: attr_name,
                        value,
                    });
                }
            }
        }

        Ok(Token::StartTag {
            name,
            attributes,
            self_closing,
        })
    }

    fn skip_ascii_whitespace(&mut self) {
        while self
            .input
            .as_bytes()
            .get(self.pos)
            .is_some_and(u8::is_ascii_whitespace)
        {
            self.pos += 1;
        }
    }

    fn read_attribute_value(&mut self) -> String {
        let Some(&first) = self.input.as_bytes().get(self.pos) else {
            return String::new();
        };
        if first == b'\'' || first == b'"' {
            let quote = first;
            let start = self.pos + 1;
            let mut end = start;
            while let Some(&byte) = self.input.as_bytes().get(end) {
                if byte == quote {
                    let value = self.input[start..end].to_string();
                    self.pos = end + 1;
                    return value;
                }
                end += 1;
            }
            let value = self.input[start..].to_string();
            self.pos = self.input.len();
            return value;
        }

        let start = self.pos;
        while let Some(&byte) = self.input.as_bytes().get(self.pos) {
            if byte.is_ascii_whitespace() || byte == b'>' {
                break;
            }
            self.pos += 1;
        }
        self.input[start..self.pos].to_string()
    }
}

/// Tokenize an HTML input string.
pub fn tokenize(input: &str) -> Result<Vec<Token>, HtmlError> {
    Tokenizer::new(input).tokenize()
}

/// Decode common HTML character references.
///
/// Supported forms: `&amp;`, `&lt;`, `&gt;`, `&quot;`, `&apos;`, `&nbsp;`,
/// decimal `&#65;` and hexadecimal `&#x41;`. Unknown references are preserved
/// verbatim so the tokenizer does not silently destroy source text.
pub fn decode_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0;
    while let Some(rel) = input[cursor..].find('&') {
        let amp = cursor + rel;
        out.push_str(&input[cursor..amp]);
        let Some(semi_rel) = input[amp..].find(';') else {
            out.push('&');
            cursor = amp + 1;
            continue;
        };
        let semi = amp + semi_rel;
        let name = &input[amp + 1..semi];
        if let Some(decoded) = decode_entity_name(name) {
            out.push_str(&decoded);
            cursor = semi + 1;
        } else {
            out.push('&');
            cursor = amp + 1;
        }
    }
    out.push_str(&input[cursor..]);
    out
}

fn decode_entity_name(name: &str) -> Option<String> {
    let named = match name {
        "amp" => Some("&"),
        "lt" => Some("<"),
        "gt" => Some(">"),
        "quot" => Some("\""),
        "apos" => Some("'"),
        "nbsp" => Some("\u{00a0}"),
        _ => None,
    };
    if let Some(value) = named {
        return Some(value.to_string());
    }

    let number = name.strip_prefix('#')?;
    let (radix, digits) = match number
        .strip_prefix('x')
        .or_else(|| number.strip_prefix('X'))
    {
        Some(hex) => (16, hex),
        None => (10, number),
    };
    if digits.is_empty() {
        return None;
    }
    let code = u32::from_str_radix(digits, radix).ok()?;
    char::from_u32(code).map(|ch| ch.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenizes_elements_attributes_comments_and_doctype() {
        let tokens = tokenize(
            "<!DOCTYPE html><!-- note --><div class=\"a\" data-x='1' hidden>Hi<br/></div>",
        )
        .unwrap();
        assert_eq!(tokens[0], Token::Doctype("html".to_string()));
        assert_eq!(tokens[1], Token::Comment(" note ".to_string()));
        assert_eq!(
            tokens[2],
            Token::StartTag {
                name: "div".to_string(),
                attributes: vec![
                    Attribute {
                        name: "class".to_string(),
                        value: "a".to_string()
                    },
                    Attribute {
                        name: "data-x".to_string(),
                        value: "1".to_string()
                    },
                    Attribute {
                        name: "hidden".to_string(),
                        value: String::new()
                    },
                ],
                self_closing: false
            }
        );
        assert_eq!(tokens[3], Token::Text("Hi".to_string()));
        assert_eq!(
            tokens[4],
            Token::StartTag {
                name: "br".to_string(),
                attributes: vec![],
                self_closing: true
            }
        );
        assert_eq!(tokens[5], Token::EndTag("div".to_string()));
    }

    #[test]
    fn literal_less_than_is_text() {
        let tokens = tokenize("1 < 2").unwrap();
        assert_eq!(
            tokens,
            vec![
                Token::Text("1 ".to_string()),
                Token::Text("<".to_string()),
                Token::Text(" 2".to_string())
            ]
        );
    }

    #[test]
    fn entity_decoder_handles_named_decimal_and_hex() {
        assert_eq!(
            decode_entities("&amp; &lt; &gt; &quot; &apos;"),
            "& < > \" '"
        );
        assert_eq!(decode_entities("&#65;&#x42;&#x1F600;"), "AB😀");
        assert_eq!(decode_entities("&unknown; &amp"), "&unknown; &amp");
    }

    #[test]
    fn unclosed_comment_is_an_error() {
        assert_eq!(
            tokenize("<!-- no end").unwrap_err(),
            HtmlError::UnexpectedEof("comment")
        );
    }
}
