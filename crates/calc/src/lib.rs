//! `calc` — a self-contained, WolframAlpha-style calculation engine.
//!
//! Highlights:
//! * exact rational arithmetic with floating-point fallback,
//! * an expression parser with implicit multiplication, factorial and percent,
//! * simplification, expansion, differentiation and integration,
//! * polynomial equation solving (rational roots, quadratics, Durand–Kerner),
//! * unit conversion, number theory, statistics and percentages,
//! * natural-language query handling such as "what is 15% of 250?".
//!
//! ```
//! use calc::calculate;
//!
//! let answer = calculate("derivative of x^2 * sin(x)").unwrap();
//! assert_eq!(answer.answer_text(), "2 * x * sin(x) + x^2 * cos(x)");
//! ```

pub mod calculus;
pub mod engine;
pub mod eval;
pub mod expr;
pub mod natural;
pub mod number;
pub mod number_theory;
pub mod parser;
pub mod polynomial;
pub mod simplify;
pub mod solve;
pub mod units;

pub use engine::{calculate, CalcResult};
pub use eval::{eval, Context};
pub use expr::Expr;
pub use number::{Number, Rational};
pub use parser::parse_expression;

use std::fmt;

/// Errors produced by parsing or evaluating a calculation.
#[derive(Debug, Clone, PartialEq)]
pub enum CalcError {
    Parse(String),
    DivisionByZero,
    Domain(String),
    UnknownVariable(String),
    UnknownFunction(String),
    WrongArity {
        name: String,
        expected: String,
        got: usize,
    },
    Unsupported(String),
    InvalidUnit(String),
    UnitMismatch(String),
    InvalidInput(String),
}

impl fmt::Display for CalcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CalcError::Parse(s) => write!(f, "parse error: {s}"),
            CalcError::DivisionByZero => write!(f, "division by zero"),
            CalcError::Domain(s) => write!(f, "domain error: {s}"),
            CalcError::UnknownVariable(v) => write!(f, "unknown variable '{v}'"),
            CalcError::UnknownFunction(name) => write!(f, "unknown function '{name}'"),
            CalcError::WrongArity {
                name,
                expected,
                got,
            } => write!(
                f,
                "function '{name}' expects {expected} argument(s), but got {got}"
            ),
            CalcError::Unsupported(s) => write!(f, "unsupported: {s}"),
            CalcError::InvalidUnit(s) => write!(f, "unit error: {s}"),
            CalcError::UnitMismatch(s) => write!(f, "unit mismatch: {s}"),
            CalcError::InvalidInput(s) => write!(f, "invalid input: {s}"),
        }
    }
}

impl std::error::Error for CalcError {}

pub type Result<T> = std::result::Result<T, CalcError>;
