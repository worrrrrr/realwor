//! CSS color parsing for the paint pipeline.

/// Straight-alpha RGBA color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const WHITE: Self = Self::rgb(255, 255, 255);
    pub const BLACK: Self = Self::rgb(0, 0, 0);
    pub const RED: Self = Self::rgb(255, 0, 0);
    pub const BLUE: Self = Self::rgb(0, 0, 255);

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }

    /// Parse a CSS color value.
    ///
    /// Supported: basic named colors, `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`,
    /// `rgb(...)` and `rgba(...)` with comma-separated channels.
    pub fn parse(input: &str) -> Option<Self> {
        let value = input.trim().to_ascii_lowercase();
        if value.is_empty() {
            return None;
        }
        let named = match value.as_str() {
            "transparent" => Some(Self::rgba(0, 0, 0, 0)),
            "black" => Some(Self::rgb(0, 0, 0)),
            "silver" => Some(Self::rgb(192, 192, 192)),
            "gray" | "grey" => Some(Self::rgb(128, 128, 128)),
            "white" => Some(Self::rgb(255, 255, 255)),
            "maroon" => Some(Self::rgb(128, 0, 0)),
            "red" => Some(Self::rgb(255, 0, 0)),
            "purple" => Some(Self::rgb(128, 0, 128)),
            "fuchsia" | "magenta" => Some(Self::rgb(255, 0, 255)),
            "green" => Some(Self::rgb(0, 128, 0)),
            "lime" => Some(Self::rgb(0, 255, 0)),
            "olive" => Some(Self::rgb(128, 128, 0)),
            "yellow" => Some(Self::rgb(255, 255, 0)),
            "navy" => Some(Self::rgb(0, 0, 128)),
            "blue" => Some(Self::rgb(0, 0, 255)),
            "teal" => Some(Self::rgb(0, 128, 128)),
            "aqua" | "cyan" => Some(Self::rgb(0, 255, 255)),
            "orange" => Some(Self::rgb(255, 165, 0)),
            _ => None,
        };
        if named.is_some() {
            return named;
        }

        if let Some(hex) = value.strip_prefix('#') {
            return parse_hex(hex);
        }
        if let Some(args) = value.strip_prefix("rgb(").and_then(|v| v.strip_suffix(')')) {
            return parse_rgb_args(args, false);
        }
        if let Some(args) = value
            .strip_prefix("rgba(")
            .and_then(|v| v.strip_suffix(')'))
        {
            return parse_rgb_args(args, true);
        }
        None
    }
}

fn parse_hex(hex: &str) -> Option<Color> {
    let digit = |ch: char| ch.to_digit(16).map(|v| v as u8);
    match hex.len() {
        3 | 4 => {
            let nibbles: Vec<u8> = hex.chars().map(digit).collect::<Option<Vec<_>>>()?;
            let expand = |v: u8| v * 17;
            let a = nibbles.get(3).map_or(255, |v| expand(*v));
            Some(Color::rgba(
                expand(nibbles[0]),
                expand(nibbles[1]),
                expand(nibbles[2]),
                a,
            ))
        }
        6 | 8 => {
            let bytes: Vec<u8> = (0..hex.len())
                .step_by(2)
                .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).ok())
                .collect::<Option<Vec<_>>>()?;
            Some(Color::rgba(
                bytes[0],
                bytes[1],
                bytes[2],
                bytes.get(3).copied().unwrap_or(255),
            ))
        }
        _ => None,
    }
}

fn parse_rgb_args(args: &str, alpha: bool) -> Option<Color> {
    let parts: Vec<&str> = args.split(',').map(str::trim).collect();
    if parts.len() != if alpha { 4 } else { 3 } {
        return None;
    }
    let channel = |value: &str| -> Option<u8> {
        if let Some(percent) = value.strip_suffix('%') {
            let n = percent.trim().parse::<f32>().ok()?;
            return Some(((n / 100.0).clamp(0.0, 1.0) * 255.0).round() as u8);
        }
        value.parse::<u8>().ok()
    };
    let r = channel(parts[0])?;
    let g = channel(parts[1])?;
    let b = channel(parts[2])?;
    let a = if alpha {
        let value = parts[3];
        if let Some(percent) = value.strip_suffix('%') {
            let n = percent.trim().parse::<f32>().ok()?;
            ((n / 100.0).clamp(0.0, 1.0) * 255.0).round() as u8
        } else {
            let n = value.parse::<f32>().ok()?;
            (n.clamp(0.0, 1.0) * 255.0).round() as u8
        }
    } else {
        255
    };
    Some(Color::rgba(r, g, b, a))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_named_and_hex_colors() {
        assert_eq!(Color::parse("red"), Some(Color::rgb(255, 0, 0)));
        assert_eq!(Color::parse("#0f8"), Some(Color::rgb(0, 255, 136)));
        assert_eq!(Color::parse("#112233"), Some(Color::rgb(0x11, 0x22, 0x33)));
        assert_eq!(
            Color::parse("#11223380"),
            Some(Color::rgba(0x11, 0x22, 0x33, 0x80))
        );
        assert_eq!(Color::parse("transparent"), Some(Color::rgba(0, 0, 0, 0)));
    }

    #[test]
    fn parses_rgb_and_rgba_functions() {
        assert_eq!(Color::parse("rgb(1, 2, 3)"), Some(Color::rgb(1, 2, 3)));
        assert_eq!(
            Color::parse("rgba(1, 2, 3, 0.5)"),
            Some(Color::rgba(1, 2, 3, 128))
        );
        assert_eq!(
            Color::parse("rgb(100%, 0%, 50%)"),
            Some(Color::rgb(255, 0, 128))
        );
        assert_eq!(Color::parse("not-a-color"), None);
    }
}
