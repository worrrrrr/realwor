//! The symbolic expression tree.

use crate::number::Number;
use std::collections::BTreeSet;
use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Num(Number),
    Var(String),
    Neg(Box<Expr>),
    Add(Box<Expr>, Box<Expr>),
    Sub(Box<Expr>, Box<Expr>),
    Mul(Box<Expr>, Box<Expr>),
    Div(Box<Expr>, Box<Expr>),
    Pow(Box<Expr>, Box<Expr>),
    Func(String, Vec<Expr>),
}

impl Expr {
    pub fn num(n: Number) -> Self {
        Expr::Num(n)
    }

    pub fn int(n: i128) -> Self {
        Expr::Num(Number::int(n))
    }

    pub fn var(name: impl Into<String>) -> Self {
        Expr::Var(name.into())
    }

    pub fn neg(a: Expr) -> Self {
        Expr::Neg(Box::new(a))
    }

    pub fn add(a: Expr, b: Expr) -> Self {
        Expr::Add(Box::new(a), Box::new(b))
    }

    pub fn sub(a: Expr, b: Expr) -> Self {
        Expr::Sub(Box::new(a), Box::new(b))
    }

    pub fn mul(a: Expr, b: Expr) -> Self {
        Expr::Mul(Box::new(a), Box::new(b))
    }

    pub fn div(a: Expr, b: Expr) -> Self {
        Expr::Div(Box::new(a), Box::new(b))
    }

    pub fn pow(a: Expr, b: Expr) -> Self {
        Expr::Pow(Box::new(a), Box::new(b))
    }

    pub fn func(name: impl Into<String>, args: Vec<Expr>) -> Self {
        Expr::Func(name.into(), args)
    }

    pub fn is_num(&self) -> bool {
        matches!(self, Expr::Num(_))
    }

    pub fn as_num(&self) -> Option<Number> {
        match self {
            Expr::Num(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_i128(&self) -> Option<i128> {
        self.as_num().and_then(|n| n.as_i128())
    }

    pub fn is_zero(&self) -> bool {
        self.as_num().map(|n| n.is_zero()).unwrap_or(false)
    }

    pub fn is_one(&self) -> bool {
        self.as_num().map(|n| n.is_one()).unwrap_or(false)
    }

    /// Collect the names of all free variables.
    pub fn variables(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        self.collect_variables(&mut out);
        out
    }

    fn collect_variables(&self, out: &mut BTreeSet<String>) {
        match self {
            Expr::Num(_) => {}
            Expr::Var(v) => {
                out.insert(v.clone());
            }
            Expr::Neg(a) => a.collect_variables(out),
            Expr::Add(a, b)
            | Expr::Sub(a, b)
            | Expr::Mul(a, b)
            | Expr::Div(a, b)
            | Expr::Pow(a, b) => {
                a.collect_variables(out);
                b.collect_variables(out);
            }
            Expr::Func(_, args) => {
                for a in args {
                    a.collect_variables(out);
                }
            }
        }
    }

    pub fn contains_var(&self, var: &str) -> bool {
        match self {
            Expr::Num(_) => false,
            Expr::Var(v) => v == var,
            Expr::Neg(a) => a.contains_var(var),
            Expr::Add(a, b)
            | Expr::Sub(a, b)
            | Expr::Mul(a, b)
            | Expr::Div(a, b)
            | Expr::Pow(a, b) => a.contains_var(var) || b.contains_var(var),
            Expr::Func(_, args) => args.iter().any(|a| a.contains_var(var)),
        }
    }

    pub fn precedence(&self) -> u8 {
        match self {
            Expr::Add(..) | Expr::Sub(..) => 1,
            Expr::Mul(..) | Expr::Div(..) => 2,
            Expr::Neg(..) => 3,
            Expr::Pow(..) => 4,
            Expr::Num(..) | Expr::Var(..) | Expr::Func(..) => 5,
        }
    }

    /// True when this node is a simple monomial-like atom that can follow an
    /// integer coefficient without a multiplication sign.
    fn can_follow_coefficient(&self) -> bool {
        matches!(self, Expr::Var(_) | Expr::Pow(..))
    }
}

fn fmt_child(
    expr: &Expr,
    f: &mut fmt::Formatter<'_>,
    parent_prec: u8,
    wrap_equal: bool,
) -> fmt::Result {
    let p = expr.precedence();
    let need_parens = p < parent_prec || (wrap_equal && p == parent_prec);
    if need_parens {
        write!(f, "(")?;
        fmt_inner(expr, f)?;
        write!(f, ")")
    } else {
        fmt_inner(expr, f)
    }
}

fn fmt_inner(expr: &Expr, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match expr {
        Expr::Num(n) => write!(f, "{}", n.format_exact()),
        Expr::Var(v) => write!(f, "{v}"),
        Expr::Neg(a) => {
            write!(f, "-")?;
            // -(a * b) = -a * b and -(a / b) = -a / b, so products and
            // quotients do not need extra parentheses. Sums still do.
            if matches!(a.as_ref(), Expr::Add(..) | Expr::Sub(..)) {
                write!(f, "(")?;
                fmt_inner(a, f)?;
                write!(f, ")")
            } else {
                fmt_inner(a, f)
            }
        }
        Expr::Add(a, b) => {
            fmt_child(a, f, 1, false)?;
            write!(f, " + ")?;
            fmt_child(b, f, 1, matches!(b.as_ref(), Expr::Sub(..)))
        }
        Expr::Sub(a, b) => {
            fmt_child(a, f, 1, false)?;
            write!(f, " - ")?;
            fmt_child(b, f, 2, false)
        }
        Expr::Mul(a, b) => {
            // Print `2x`, `2x^2`, `2(x + 1)` without an explicit `*` when the
            // coefficient is numeric and not a non-integer fraction.
            let coefficient = match a.as_ref() {
                Expr::Num(n) => {
                    let rational_fraction =
                        matches!(n.as_rational(), Some(r) if r.denominator() != 1);
                    if !rational_fraction && !n.is_one() && !n.is_zero() {
                        Some(*n)
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some(c) = coefficient {
                write!(f, "{}", c.format_exact())?;
                match b.as_ref() {
                    Expr::Add(..) | Expr::Sub(..) => {
                        write!(f, "(")?;
                        fmt_inner(b, f)?;
                        write!(f, ")")
                    }
                    other if other.can_follow_coefficient() => fmt_inner(b, f),
                    other => {
                        write!(f, " * ")?;
                        // A product or quotient on the right can be flattened:
                        // 2 * (a / b) = 2 * a / b and 2 * (a * b) = 2 * a * b.
                        // Sums were handled above and keep their parentheses.
                        fmt_inner(other, f)
                    }
                }
            } else {
                fmt_child(a, f, 2, false)?;
                write!(f, " * ")?;
                fmt_child(b, f, 3, false)
            }
        }
        Expr::Div(a, b) => {
            fmt_child(a, f, 2, false)?;
            write!(f, " / ")?;
            fmt_child(b, f, 3, false)
        }
        Expr::Pow(a, b) => {
            fmt_child(a, f, 4, true)?;
            write!(f, "^")?;
            fmt_child(b, f, 4, false)
        }
        Expr::Func(name, args) => {
            write!(f, "{name}(")?;
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    write!(f, ", ")?;
                }
                fmt_inner(a, f)?;
            }
            write!(f, ")")
        }
    }
}

impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt_inner(self, f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_respects_grouping() {
        let e = Expr::mul(Expr::int(2), Expr::add(Expr::var("x"), Expr::int(1)));
        assert_eq!(e.to_string(), "2(x + 1)");
        let e = Expr::sub(Expr::var("x"), Expr::add(Expr::var("y"), Expr::int(1)));
        assert_eq!(e.to_string(), "x - (y + 1)");
        let e = Expr::pow(Expr::add(Expr::var("x"), Expr::int(1)), Expr::int(2));
        assert_eq!(e.to_string(), "(x + 1)^2");
        let e = Expr::pow(Expr::var("x"), Expr::pow(Expr::var("y"), Expr::int(2)));
        assert_eq!(e.to_string(), "x^y^2");
        let e = Expr::div(Expr::var("x"), Expr::mul(Expr::var("y"), Expr::var("z")));
        assert_eq!(e.to_string(), "x / (y * z)");
        let e = Expr::mul(Expr::var("x"), Expr::var("y"));
        assert_eq!(e.to_string(), "x * y");
        let e = Expr::mul(Expr::Num(Number::rational(1, 2).unwrap()), Expr::var("x"));
        assert_eq!(e.to_string(), "1/2 * x");
    }

    #[test]
    fn variables_and_contains() {
        let e = Expr::add(
            Expr::pow(Expr::var("x"), Expr::int(2)),
            Expr::mul(Expr::var("y"), Expr::var("x")),
        );
        assert_eq!(
            e.variables().into_iter().collect::<Vec<_>>(),
            vec!["x".to_string(), "y".to_string()]
        );
        assert!(e.contains_var("x"));
        assert!(!e.contains_var("z"));
    }
}
