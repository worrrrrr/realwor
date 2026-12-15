//! Tokenizer and recursive-descent parser with implicit multiplication,
//! factorial, percent, right-associative powers and function calls.

use crate::expr::Expr;
use crate::number::Number;
use crate::CalcError;

/// Function names recognised by the parser (so `f(x)` is a call and `x(y+1)`
/// is implicit multiplication).
pub const KNOWN_FUNCTIONS: &[&str] = &[
    "sin",
    "cos",
    "tan",
    "asin",
    "acos",
    "atan",
    "arcsin",
    "arccos",
    "arctan",
    "sinh",
    "cosh",
    "tanh",
    "asinh",
    "acosh",
    "atanh",
    "sqrt",
    "cbrt",
    "abs",
    "ln",
    "log",
    "log10",
    "log2",
    "exp",
    "floor",
    "ceil",
    "round",
    "sign",
    "min",
    "max",
    "gcd",
    "lcm",
    "factorial",
    "binomial",
    "mean",
    "median",
    "stdev",
    "variance",
    "sum",
    "fib",
    "fibonacci",
    "rad",
    "deg",
    "mod",
    "sec",
    "csc",
    "cot",
];

pub fn is_known_function(name: &str) -> bool {
    KNOWN_FUNCTIONS.contains(&name)
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Number(Number),
    Ident(String),
    Plus,
    Minus,
    Star,
    Slash,
    Caret,
    LParen,
    RParen,
    Comma,
    Bang,
    Percent,
}

impl Token {
    fn describe(&self) -> String {
        match self {
            Token::Number(n) => format!("number {n}"),
            Token::Ident(s) => format!("'{s}'"),
            Token::Plus => "'+'".into(),
            Token::Minus => "'-'".into(),
            Token::Star => "'*'".into(),
            Token::Slash => "'/'".into(),
            Token::Caret => "'^'".into(),
            Token::LParen => "'('".into(),
            Token::RParen => "')'".into(),
            Token::Comma => "','".into(),
            Token::Bang => "'!'".into(),
            Token::Percent => "'%'".into(),
        }
    }
}

fn tokenize(input: &str) -> Result<Vec<Token>, CalcError> {
    let chars: Vec<char> = input.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c.is_ascii_digit() || (c == '.' && chars.get(i + 1).is_some_and(|n| n.is_ascii_digit()))
        {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            if i < chars.len() && chars[i] == '.' {
                i += 1;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
            }
            // Scientific notation only when a valid exponent follows; otherwise
            // the 'e' is the constant e (e.g. "2e" = 2 * e).
            if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
                let mut j = i + 1;
                if j < chars.len() && (chars[j] == '+' || chars[j] == '-') {
                    j += 1;
                }
                if j < chars.len() && chars[j].is_ascii_digit() {
                    i = j;
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            }
            let text: String = chars[start..i].iter().collect();
            let number = Number::parse_literal(&text)
                .ok_or_else(|| CalcError::Parse(format!("could not read number '{text}'")))?;
            tokens.push(Token::Number(number));
            continue;
        }
        if c.is_alphabetic() || c == '_' || c == 'π' {
            if c == 'π' {
                tokens.push(Token::Ident("pi".into()));
                i += 1;
                continue;
            }
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect::<String>().to_lowercase();
            tokens.push(Token::Ident(word));
            continue;
        }
        let token = match c {
            '+' => Token::Plus,
            '-' | '−' | '–' => Token::Minus,
            '*' | '×' | '·' | '⋅' => {
                if c == '*' && chars.get(i + 1) == Some(&'*') {
                    i += 1;
                    Token::Caret
                } else {
                    Token::Star
                }
            }
            '/' | '÷' => Token::Slash,
            '^' => Token::Caret,
            '(' | '[' => Token::LParen,
            ')' | ']' => Token::RParen,
            ',' => Token::Comma,
            '!' => Token::Bang,
            '%' => Token::Percent,
            '√' => Token::Ident("sqrt".into()),
            other => {
                return Err(CalcError::Parse(format!(
                    "unexpected character '{other}' at position {}",
                    i + 1
                )))
            }
        };
        tokens.push(token);
        i += 1;
    }
    Ok(tokens)
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Token> {
        let t = self.tokens.get(self.pos).cloned();
        if t.is_some() {
            self.pos += 1;
        }
        t
    }

    fn parse_expr(&mut self) -> Result<Expr, CalcError> {
        let mut left = self.parse_term()?;
        loop {
            match self.peek() {
                Some(Token::Plus) => {
                    self.next();
                    let right = self.parse_term()?;
                    left = Expr::add(left, right);
                }
                Some(Token::Minus) => {
                    self.next();
                    let right = self.parse_term()?;
                    left = Expr::sub(left, right);
                }
                _ => break,
            }
        }
        Ok(left)
    }

    fn starts_implicit_factor(&self) -> bool {
        matches!(
            self.peek(),
            Some(Token::Number(_)) | Some(Token::Ident(_)) | Some(Token::LParen)
        )
    }

    fn parse_term(&mut self) -> Result<Expr, CalcError> {
        let mut left = self.parse_unary()?;
        loop {
            match self.peek() {
                Some(Token::Star) => {
                    self.next();
                    let right = self.parse_unary()?;
                    left = Expr::mul(left, right);
                }
                Some(Token::Slash) => {
                    self.next();
                    let right = self.parse_unary()?;
                    left = Expr::div(left, right);
                }
                _ if self.starts_implicit_factor() => {
                    let right = self.parse_unary()?;
                    left = Expr::mul(left, right);
                }
                _ => break,
            }
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<Expr, CalcError> {
        match self.peek() {
            Some(Token::Plus) => {
                self.next();
                self.parse_unary()
            }
            Some(Token::Minus) => {
                self.next();
                Ok(Expr::neg(self.parse_unary()?))
            }
            _ => self.parse_power(),
        }
    }

    fn parse_power(&mut self) -> Result<Expr, CalcError> {
        let base = self.parse_postfix()?;
        if matches!(self.peek(), Some(Token::Caret)) {
            self.next();
            let exponent = self.parse_unary()?;
            Ok(Expr::pow(base, exponent))
        } else {
            Ok(base)
        }
    }

    fn parse_postfix(&mut self) -> Result<Expr, CalcError> {
        let mut expr = self.parse_primary()?;
        loop {
            match self.peek() {
                Some(Token::Bang) => {
                    self.next();
                    expr = Expr::func("factorial", vec![expr]);
                }
                Some(Token::Percent) => {
                    self.next();
                    expr = Expr::div(expr, Expr::int(100));
                }
                _ => break,
            }
        }
        Ok(expr)
    }

    fn parse_primary(&mut self) -> Result<Expr, CalcError> {
        match self.next() {
            Some(Token::Number(n)) => Ok(Expr::Num(n)),
            Some(Token::Ident(name)) => {
                if matches!(self.peek(), Some(Token::LParen)) && is_known_function(&name) {
                    self.next(); // consume '('
                    let mut args = Vec::new();
                    if matches!(self.peek(), Some(Token::RParen)) {
                        self.next();
                    } else {
                        loop {
                            args.push(self.parse_expr()?);
                            match self.next() {
                                Some(Token::Comma) => continue,
                                Some(Token::RParen) => break,
                                Some(other) => {
                                    return Err(CalcError::Parse(format!(
                                        "expected ',' or ')' in call to {name}, found {}",
                                        other.describe()
                                    )))
                                }
                                None => {
                                    return Err(CalcError::Parse(format!(
                                        "unclosed call to {name}"
                                    )))
                                }
                            }
                        }
                    }
                    Ok(Expr::func(name, args))
                } else if is_known_function(&name) {
                    // Parenthesis-free function application: `sin x`, `sqrt 2`.
                    let argument = self.parse_term()?;
                    Ok(Expr::func(name, vec![argument]))
                } else {
                    // Unknown identifiers may be variables; a following '(' is
                    // handled as implicit multiplication by parse_term.
                    Ok(Expr::Var(name))
                }
            }
            Some(Token::LParen) => {
                let inner = self.parse_expr()?;
                match self.next() {
                    Some(Token::RParen) => Ok(inner),
                    Some(other) => Err(CalcError::Parse(format!(
                        "expected ')', found {}",
                        other.describe()
                    ))),
                    None => Err(CalcError::Parse("unclosed parenthesis".into())),
                }
            }
            Some(other) => Err(CalcError::Parse(format!(
                "unexpected token {}",
                other.describe()
            ))),
            None => Err(CalcError::Parse("unexpected end of expression".into())),
        }
    }
}

/// Parse a mathematical expression.
pub fn parse_expression(input: &str) -> Result<Expr, CalcError> {
    let tokens = tokenize(input)?;
    if tokens.is_empty() {
        return Err(CalcError::Parse("empty expression".into()));
    }
    let mut parser = Parser { tokens, pos: 0 };
    let expr = parser.parse_expr()?;
    if let Some(t) = parser.peek() {
        return Err(CalcError::Parse(format!(
            "unexpected trailing token {}",
            t.describe()
        )));
    }
    Ok(expr)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval::{eval, Context};

    fn ev(s: &str) -> String {
        let e = parse_expression(s).unwrap();
        eval(&e, &Context::new()).unwrap().format_exact()
    }

    fn evx(s: &str) -> String {
        let e = parse_expression(s).unwrap();
        let ctx = Context::new().with_var("x", Number::int(5));
        eval(&e, &ctx).unwrap().format_exact()
    }

    #[test]
    fn precedence_and_associativity() {
        assert_eq!(ev("2 + 3 * 4"), "14");
        assert_eq!(ev("(2 + 3) * 4"), "20");
        assert_eq!(ev("2^3^2"), "512");
        assert_eq!(ev("-2^2"), "-4");
        assert_eq!(ev("(-2)^2"), "4");
        assert_eq!(ev("2^-2"), "1/4");
        assert_eq!(ev("10 - 2 - 3"), "5");
        assert_eq!(ev("100 / 10 / 2"), "5");
    }

    #[test]
    fn implicit_multiplication() {
        assert_eq!(evx("2x"), "10");
        assert_eq!(ev("2(3 + 4)"), "14");
        assert_eq!(ev("(1 + 1)(2 + 3)"), "10");
        assert_eq!(evx("2 x^2"), "50");
        assert_eq!(ev("2(3)^2"), "18");
    }

    #[test]
    fn factorial_percent_and_functions() {
        assert_eq!(ev("5!"), "120");
        assert_eq!(ev("50%"), "1/2");
        assert_eq!(ev("2^3!"), "64"); // 2^(3!) = 64
        assert_eq!(ev("sin(0)"), "0");
        assert_eq!(ev("sqrt(16)"), "4");
        assert_eq!(ev("sqrt 16"), "4");
    }

    #[test]
    fn scientific_notation_vs_euler() {
        assert_eq!(ev("1e3"), "1000");
        assert_eq!(ev("2e-3"), "1/500");
        // `2e` is 2 × Euler's number.
        let v = parse_expression("2e").unwrap();
        let out = eval(&v, &Context::new()).unwrap().to_f64();
        assert!((out - 2.0 * std::f64::consts::E).abs() < 1e-12);
    }

    #[test]
    fn variable_times_parentheses() {
        // Unknown function names are variables multiplied by the parentheses.
        let e = parse_expression("x(2 + 3)").unwrap();
        assert_eq!(e.to_string(), "x * (2 + 3)");
        let e = parse_expression("sin(x)cos(x)").unwrap();
        assert_eq!(e.to_string(), "sin(x) * cos(x)");
    }

    #[test]
    fn parse_errors() {
        assert!(parse_expression("2 +").is_err());
        assert!(parse_expression("(2 + 3").is_err());
        assert!(parse_expression("2 @ 3").is_err());
        assert!(parse_expression("sin(1, 2)").is_ok()); // arity checked at eval time
    }
}
