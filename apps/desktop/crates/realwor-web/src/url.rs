//! URL parsing for the Realwor web engine.
//!
//! This is a hand-written parser for absolute hierarchical URLs. It supports
//! scheme, userinfo, IPv4/hostname/IPv6 literals, port, path, query and
//! fragment, with explicit errors instead of silent corruption.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UrlError {
    Empty,
    MissingScheme,
    UnsupportedScheme(String),
    MissingHost,
    InvalidPort(String),
    InvalidHost,
    UnclosedIpv6,
    ControlCharacter,
}

impl fmt::Display for UrlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "empty URL"),
            Self::MissingScheme => write!(f, "URL has no scheme"),
            Self::UnsupportedScheme(scheme) => write!(f, "unsupported URL scheme '{scheme}'"),
            Self::MissingHost => write!(f, "URL has no host"),
            Self::InvalidPort(port) => write!(f, "invalid port '{port}'"),
            Self::InvalidHost => write!(f, "invalid host"),
            Self::UnclosedIpv6 => write!(f, "unclosed IPv6 host literal"),
            Self::ControlCharacter => write!(f, "URL contains a control character"),
        }
    }
}

impl std::error::Error for UrlError {}

/// An absolute hierarchical URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Url {
    pub scheme: String,
    pub username: Option<String>,
    pub password: Option<String>,
    pub host: String,
    pub port: Option<u16>,
    pub path: String,
    pub query: Option<String>,
    pub fragment: Option<String>,
}

impl Url {
    pub fn parse(input: &str) -> Result<Self, UrlError> {
        let input = input.trim();
        if input.is_empty() {
            return Err(UrlError::Empty);
        }
        if input
            .chars()
            .any(|ch| ch.is_ascii_control() || ch == ' ' || ch == '\t')
        {
            return Err(UrlError::ControlCharacter);
        }
        let Some((scheme, rest)) = input.split_once("://") else {
            return Err(UrlError::MissingScheme);
        };
        if scheme.is_empty() {
            return Err(UrlError::MissingScheme);
        }
        if !scheme
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '+' || ch == '-' || ch == '.')
        {
            return Err(UrlError::UnsupportedScheme(scheme.to_string()));
        }
        let scheme = scheme.to_ascii_lowercase();
        if scheme != "http" && scheme != "https" {
            return Err(UrlError::UnsupportedScheme(scheme));
        }

        let (authority, path_query_fragment) = match rest.find(['/', '?', '#']) {
            Some(index) => (&rest[..index], &rest[index..]),
            None => (rest, ""),
        };
        let (userinfo, host_port) = match authority.rsplit_once('@') {
            Some((userinfo, host_port)) => (Some(userinfo), host_port),
            None => (None, authority),
        };
        let (username, password) = match userinfo {
            Some(info) => match info.split_once(':') {
                Some((user, password)) => {
                    (Some(percent_decode(user)), Some(percent_decode(password)))
                }
                None => (Some(percent_decode(info)), None),
            },
            None => (None, None),
        };

        let (host, port) = parse_host_port(host_port)?;
        let (path, query, fragment) = split_path_query_fragment(path_query_fragment);
        Ok(Self {
            scheme,
            username,
            password,
            host,
            port,
            path: if path.is_empty() {
                "/".to_string()
            } else {
                path.to_string()
            },
            query,
            fragment,
        })
    }

    pub fn default_port(&self) -> u16 {
        match self.scheme.as_str() {
            "https" => 443,
            _ => 80,
        }
    }

    pub fn port_or_default(&self) -> u16 {
        self.port.unwrap_or_else(|| self.default_port())
    }

    pub fn host_header(&self) -> String {
        let host = if self.host.contains(':') && !self.host.starts_with('[') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        match self.port {
            Some(port) if port != self.default_port() => format!("{host}:{port}"),
            _ => host,
        }
    }

    /// HTTP request-target: path plus optional query, never fragment/userinfo.
    pub fn request_target(&self) -> String {
        match &self.query {
            Some(query) => format!("{}?{}", self.path, query),
            None => self.path.clone(),
        }
    }

    pub fn origin(&self) -> String {
        format!("{}://{}", self.scheme, self.host_header())
    }

    /// Resolve a relative reference against this base URL.
    pub fn join(&self, reference: &str) -> Result<Self, UrlError> {
        let reference = reference.trim();
        if reference.is_empty() {
            let mut url = self.clone();
            url.fragment = None;
            return Ok(url);
        }
        if reference.contains("://") {
            return Url::parse(reference);
        }
        if let Some(rest) = reference.strip_prefix("//") {
            return Url::parse(&format!("{}://{}", self.scheme, rest));
        }
        let (path, query, fragment) = split_path_query_fragment(reference);
        let (new_path, new_query) = if path.is_empty() {
            (
                self.path.clone(),
                query.clone().or_else(|| self.query.clone()),
            )
        } else {
            let combined = if path.starts_with('/') {
                path.to_string()
            } else {
                let directory = match self.path.rfind('/') {
                    Some(index) => &self.path[..=index],
                    None => "/",
                };
                format!("{directory}{path}")
            };
            (remove_dot_segments(&combined), query.clone())
        };
        let mut url = self.clone();
        url.path = new_path;
        url.query = new_query;
        url.fragment = fragment;
        Ok(url)
    }

    pub fn as_string(&self) -> String {
        let mut output = format!("{}://", self.scheme);
        if let Some(username) = &self.username {
            output.push_str(&percent_encode(username));
            if let Some(password) = &self.password {
                output.push(':');
                output.push_str(&percent_encode(password));
            }
            output.push('@');
        }
        output.push_str(&self.host_header());
        output.push_str(&self.path);
        if let Some(query) = &self.query {
            output.push('?');
            output.push_str(query);
        }
        if let Some(fragment) = &self.fragment {
            output.push('#');
            output.push_str(fragment);
        }
        output
    }
}

fn parse_host_port(authority: &str) -> Result<(String, Option<u16>), UrlError> {
    if authority.is_empty() {
        return Err(UrlError::MissingHost);
    }
    if let Some(rest) = authority.strip_prefix('[') {
        let Some(end) = rest.find(']') else {
            return Err(UrlError::UnclosedIpv6);
        };
        let host = rest[..end].to_string();
        if host.is_empty() {
            return Err(UrlError::InvalidHost);
        }
        let after = &rest[end + 1..];
        let port = if after.is_empty() {
            None
        } else if let Some(port) = after.strip_prefix(':') {
            Some(parse_port(port)?)
        } else {
            return Err(UrlError::InvalidHost);
        };
        return Ok((host, port));
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (host, Some(parse_port(port)?)),
        None => (authority, None),
    };
    if host.is_empty() {
        return Err(UrlError::MissingHost);
    }
    Ok((host.to_string(), port))
}

fn parse_port(value: &str) -> Result<u16, UrlError> {
    if value.is_empty() || !value.chars().all(|ch| ch.is_ascii_digit()) {
        return Err(UrlError::InvalidPort(value.to_string()));
    }
    value
        .parse::<u16>()
        .map_err(|_| UrlError::InvalidPort(value.to_string()))
}

fn split_path_query_fragment(input: &str) -> (&str, Option<String>, Option<String>) {
    let (without_fragment, fragment) = match input.split_once('#') {
        Some((before, fragment)) => (before, Some(fragment.to_string())),
        None => (input, None),
    };
    let (path, query) = match without_fragment.split_once('?') {
        Some((path, query)) => (path, Some(query.to_string())),
        None => (without_fragment, None),
    };
    (path, query, fragment)
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let (Some(high), Some(low)) =
                (hex_value(bytes[index + 1]), hex_value(bytes[index + 2]))
            {
                output.push(high * 16 + low);
                index += 3;
                continue;
            }
        }
        output.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&output).into_owned()
}

fn percent_encode(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            output.push(byte as char);
        } else {
            output.push_str(&format!("%{byte:02X}"));
        }
    }
    output
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn remove_dot_segments(path: &str) -> String {
    let trailing_slash = path.ends_with('/') || path.ends_with("/.");
    let mut segments = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            other => segments.push(other),
        }
    }
    let mut output = String::from("/");
    output.push_str(&segments.join("/"));
    if trailing_slash && output != "/" {
        output.push('/');
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_http_urls_with_ports_query_and_fragment() {
        let url = Url::parse("HTTPS://user:pass@Example.com:8443/a/b?x=1#frag").unwrap();
        assert_eq!(url.scheme, "https");
        assert_eq!(url.username.as_deref(), Some("user"));
        assert_eq!(url.password.as_deref(), Some("pass"));
        assert_eq!(url.host, "Example.com");
        assert_eq!(url.port, Some(8443));
        assert_eq!(url.path, "/a/b");
        assert_eq!(url.query.as_deref(), Some("x=1"));
        assert_eq!(url.fragment.as_deref(), Some("frag"));
        assert_eq!(url.request_target(), "/a/b?x=1");
        assert_eq!(url.host_header(), "Example.com:8443");
        assert_eq!(url.origin(), "https://Example.com:8443");
    }

    #[test]
    fn applies_default_ports_and_path() {
        let url = Url::parse("http://example.com").unwrap();
        assert_eq!(url.path, "/");
        assert_eq!(url.port_or_default(), 80);
        assert_eq!(url.host_header(), "example.com");
        assert_eq!(url.as_string(), "http://example.com/");

        let secure = Url::parse("https://example.com:443/x").unwrap();
        assert_eq!(secure.port_or_default(), 443);
        assert_eq!(secure.host_header(), "example.com");
    }

    #[test]
    fn parses_ipv6_and_rejects_malformed_urls() {
        let url = Url::parse("http://[::1]:8080/").unwrap();
        assert_eq!(url.host, "::1");
        assert_eq!(url.port, Some(8080));
        assert_eq!(url.host_header(), "[::1]:8080");
        assert_eq!(Url::parse(""), Err(UrlError::Empty));
        assert_eq!(Url::parse("example.com"), Err(UrlError::MissingScheme));
        assert!(matches!(
            Url::parse("ftp://example.com"),
            Err(UrlError::UnsupportedScheme(_))
        ));
        assert_eq!(Url::parse("http://[::1/"), Err(UrlError::UnclosedIpv6));
        assert!(matches!(
            Url::parse("http://example.com:99999"),
            Err(UrlError::InvalidPort(_))
        ));
    }

    #[test]
    fn resolves_relative_references() {
        let base = Url::parse("http://example.com/a/b/c?x=1#old").unwrap();
        assert_eq!(
            base.join("d").unwrap().as_string(),
            "http://example.com/a/b/d"
        );
        assert_eq!(
            base.join("../d").unwrap().as_string(),
            "http://example.com/a/d"
        );
        assert_eq!(
            base.join("/root?q=2").unwrap().as_string(),
            "http://example.com/root?q=2"
        );
        assert_eq!(base.join("?q=2").unwrap().query.as_deref(), Some("q=2"));
        assert_eq!(base.join("#new").unwrap().fragment.as_deref(), Some("new"));
        assert_eq!(
            base.join("//other.example/path").unwrap().as_string(),
            "http://other.example/path"
        );
        assert_eq!(
            base.join("https://other.example/z").unwrap().as_string(),
            "https://other.example/z"
        );
        let empty = base.join("").unwrap();
        assert_eq!(empty.as_string(), "http://example.com/a/b/c?x=1");
    }
}
