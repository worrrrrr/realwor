//! A small multivariate polynomial type over [`Number`] coefficients.
//! Monomials are sorted `(variable, exponent)` lists; terms are keyed in a map.

use crate::expr::Expr;
use crate::number::Number;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

pub type Monomial = Vec<(String, u32)>;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Polynomial {
    terms: BTreeMap<Monomial, Number>,
}

fn monomial_mul(a: &Monomial, b: &Monomial) -> Monomial {
    let mut out = Vec::with_capacity(a.len() + b.len());
    let (mut i, mut j) = (0usize, 0usize);
    while i < a.len() && j < b.len() {
        if a[i].0 == b[j].0 {
            let e = a[i].1 + b[j].1;
            if e > 0 {
                out.push((a[i].0.clone(), e));
            }
            i += 1;
            j += 1;
        } else if a[i].0 < b[j].0 {
            out.push(a[i].clone());
            i += 1;
        } else {
            out.push(b[j].clone());
            j += 1;
        }
    }
    out.extend_from_slice(&a[i..]);
    out.extend_from_slice(&b[j..]);
    out
}

fn monomial_degree(a: &Monomial) -> u32 {
    a.iter().map(|(_, e)| *e).sum()
}

fn compare_monomials(a: &Monomial, b: &Monomial) -> Ordering {
    // Graded lexicographic order: higher total degree first, then higher
    // exponent of the alphabetically earlier variable.
    let da = monomial_degree(a);
    let db = monomial_degree(b);
    if da != db {
        return db.cmp(&da);
    }
    let vars: BTreeSet<&str> = a.iter().chain(b.iter()).map(|(v, _)| v.as_str()).collect();
    for v in vars {
        let ea = a
            .iter()
            .find(|(name, _)| name == v)
            .map(|(_, e)| *e)
            .unwrap_or(0);
        let eb = b
            .iter()
            .find(|(name, _)| name == v)
            .map(|(_, e)| *e)
            .unwrap_or(0);
        if ea != eb {
            return eb.cmp(&ea);
        }
    }
    Ordering::Equal
}

fn monomial_to_expr(m: &Monomial) -> Option<Expr> {
    if m.is_empty() {
        return None;
    }
    let mut parts: Vec<Expr> = m
        .iter()
        .map(|(v, e)| {
            let var = Expr::var(v.clone());
            if *e == 1 {
                var
            } else {
                Expr::pow(var, Expr::int(*e as i128))
            }
        })
        .collect();
    let mut out = parts.remove(0);
    for part in parts {
        out = Expr::mul(out, part);
    }
    Some(out)
}

impl Polynomial {
    pub fn zero() -> Self {
        Self::default()
    }

    pub fn constant(n: Number) -> Self {
        let mut p = Self::zero();
        p.insert(Vec::new(), n);
        p
    }

    pub fn variable(name: &str) -> Self {
        let mut p = Self::zero();
        p.insert(vec![(name.to_string(), 1)], Number::int(1));
        p
    }

    fn insert(&mut self, monomial: Monomial, coefficient: Number) {
        if coefficient.is_zero() {
            return;
        }
        let updated = match self.terms.get(&monomial) {
            Some(existing) => existing.add(coefficient),
            None => coefficient,
        };
        if updated.is_zero() {
            self.terms.remove(&monomial);
        } else {
            self.terms.insert(monomial, updated);
        }
    }

    pub fn is_zero(&self) -> bool {
        self.terms.is_empty()
    }

    pub fn terms(&self) -> &BTreeMap<Monomial, Number> {
        &self.terms
    }

    pub fn term_count(&self) -> usize {
        self.terms.len()
    }

    pub fn variables(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for m in self.terms.keys() {
            for (v, _) in m {
                out.insert(v.clone());
            }
        }
        out
    }

    /// Total degree; `None` for the zero polynomial.
    pub fn degree(&self) -> Option<u32> {
        self.terms.keys().map(monomial_degree).max()
    }

    /// The value if this polynomial is a constant.
    pub fn as_constant(&self) -> Option<Number> {
        if self.terms.is_empty() {
            return Some(Number::int(0));
        }
        if self.terms.len() == 1 {
            if let Some(coeff) = self.terms.get(&Vec::new()) {
                return Some(*coeff);
            }
        }
        None
    }

    pub fn add(&self, other: &Polynomial) -> Polynomial {
        let mut out = self.clone();
        for (m, c) in &other.terms {
            out.insert(m.clone(), *c);
        }
        out
    }

    pub fn neg(&self) -> Polynomial {
        Polynomial {
            terms: self
                .terms
                .iter()
                .map(|(m, c)| (m.clone(), c.neg()))
                .collect(),
        }
    }

    pub fn sub(&self, other: &Polynomial) -> Polynomial {
        self.add(&other.neg())
    }

    pub fn mul(&self, other: &Polynomial) -> Polynomial {
        let mut out = Polynomial::zero();
        for (ma, ca) in &self.terms {
            for (mb, cb) in &other.terms {
                let m = monomial_mul(ma, mb);
                let c = ca.mul(*cb);
                out.insert(m, c);
            }
        }
        out
    }

    pub fn scale(&self, factor: Number) -> Polynomial {
        if factor.is_zero() {
            return Polynomial::zero();
        }
        Polynomial {
            terms: self
                .terms
                .iter()
                .map(|(m, c)| (m.clone(), c.mul(factor)))
                .collect(),
        }
    }

    pub fn pow(&self, exponent: u32) -> Polynomial {
        let mut result = Polynomial::constant(Number::int(1));
        let mut base = self.clone();
        let mut e = exponent;
        while e > 0 {
            if e & 1 == 1 {
                result = result.mul(&base);
            }
            e >>= 1;
            if e > 0 {
                base = base.mul(&base);
            }
        }
        result
    }

    /// Convert an expression to a polynomial when it uses only addition,
    /// subtraction, multiplication, constants, variables and non-negative
    /// integer powers (and division by a constant).
    pub fn from_expr(expr: &Expr) -> Option<Polynomial> {
        match expr {
            Expr::Num(n) => Some(Polynomial::constant(*n)),
            Expr::Var(v) => Some(Polynomial::variable(v)),
            Expr::Neg(a) => Some(Polynomial::from_expr(a)?.neg()),
            Expr::Add(a, b) => Some(Polynomial::from_expr(a)?.add(&Polynomial::from_expr(b)?)),
            Expr::Sub(a, b) => Some(Polynomial::from_expr(a)?.sub(&Polynomial::from_expr(b)?)),
            Expr::Mul(a, b) => Some(Polynomial::from_expr(a)?.mul(&Polynomial::from_expr(b)?)),
            Expr::Div(a, b) => {
                let num = Polynomial::from_expr(a)?;
                let den = Polynomial::from_expr(b)?;
                let c = den.as_constant()?;
                if c.is_zero() {
                    return None;
                }
                let inv = Number::int(1).div(c).ok()?;
                Some(num.scale(inv))
            }
            Expr::Pow(base, exponent) => {
                let e = exponent.as_num()?.as_i128()?;
                if !(0..=64).contains(&e) {
                    return None;
                }
                Some(Polynomial::from_expr(base)?.pow(e as u32))
            }
            Expr::Func(..) => None,
        }
    }

    /// Canonical display-order expression.
    pub fn to_expr(&self) -> Expr {
        let mut terms: Vec<(&Monomial, &Number)> = self.terms.iter().collect();
        terms.sort_by(|a, b| compare_monomials(a.0, b.0));
        let mut acc: Option<Expr> = None;
        for (monomial, coeff) in terms {
            let negative = coeff.is_negative();
            let abs_coeff = coeff.abs();
            let mono_expr = monomial_to_expr(monomial);
            let term = match (abs_coeff.is_one(), mono_expr) {
                (true, Some(m)) => m,
                (true, None) => Expr::int(1),
                (false, Some(m)) => Expr::mul(Expr::Num(abs_coeff), m),
                (false, None) => Expr::Num(abs_coeff),
            };
            acc = Some(match (acc, negative) {
                (None, false) => term,
                (None, true) => Expr::neg(term),
                (Some(a), false) => Expr::add(a, term),
                (Some(a), true) => Expr::sub(a, term),
            });
        }
        acc.unwrap_or_else(|| Expr::int(0))
    }

    /// Coefficients of a polynomial in one variable, ascending by power.
    /// Returns `None` if the polynomial contains any other variable.
    pub fn univariate_coeffs(&self, var: &str) -> Option<Vec<Number>> {
        let mut max_power = 0u32;
        for m in self.terms.keys() {
            for (v, e) in m {
                if v != var {
                    return None;
                }
                max_power = max_power.max(*e);
            }
        }
        let mut coeffs = vec![Number::int(0); max_power as usize + 1];
        for (m, c) in &self.terms {
            let power = m
                .iter()
                .find(|(v, _)| v == var)
                .map(|(_, e)| *e)
                .unwrap_or(0) as usize;
            coeffs[power] = coeffs[power].add(*c);
        }
        while coeffs.len() > 1 && coeffs.last().is_some_and(|c| c.is_zero()) {
            coeffs.pop();
        }
        Some(coeffs)
    }

    pub fn from_univariate(var: &str, coeffs: &[Number]) -> Polynomial {
        let mut p = Polynomial::zero();
        for (power, coeff) in coeffs.iter().enumerate() {
            if coeff.is_zero() {
                continue;
            }
            let monomial = if power == 0 {
                Vec::new()
            } else {
                vec![(var.to_string(), power as u32)]
            };
            p.insert(monomial, *coeff);
        }
        p
    }
}

/// Remove trailing zero coefficients from an ascending coefficient vector.
pub fn trim_coeffs(coeffs: &mut Vec<Number>) {
    while coeffs.len() > 1 && coeffs.last().is_some_and(|c| c.is_zero()) {
        coeffs.pop();
    }
}

/// Evaluate ascending coefficients at `x` by Horner's rule.
pub fn eval_coeffs(coeffs: &[Number], x: Number) -> Number {
    let mut acc = Number::int(0);
    for c in coeffs.iter().rev() {
        acc = acc.mul(x).add(*c);
    }
    acc
}

/// Divide ascending coefficients by `(x - root)`.
/// Returns `(quotient ascending, remainder)`.
pub fn divide_by_linear_asc(coeffs: &[Number], root: Number) -> Option<(Vec<Number>, Number)> {
    let mut a = coeffs.to_vec();
    trim_coeffs(&mut a);
    let n = a.len().checked_sub(1)?;
    if n == 0 {
        return None;
    }
    let mut q = vec![Number::int(0); n];
    let mut carry = a[n];
    q[n - 1] = carry;
    for k in (1..n).rev() {
        carry = a[k].add(root.mul(carry));
        q[k - 1] = carry;
    }
    let remainder = a[0].add(root.mul(carry));
    trim_coeffs(&mut q);
    Some((q, remainder))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_expression;

    fn p(s: &str) -> Expr {
        parse_expression(s).unwrap()
    }

    #[test]
    fn roundtrip_and_order() {
        let poly = Polynomial::from_expr(&p("3 + 2x + x^2")).unwrap();
        assert_eq!(poly.to_expr().to_string(), "x^2 + 2x + 3");
        let poly = Polynomial::from_expr(&p("(x + y)^2")).unwrap();
        assert_eq!(poly.to_expr().to_string(), "x^2 + 2 * x * y + y^2");
        let poly = Polynomial::from_expr(&p("(x + 1)^3")).unwrap();
        assert_eq!(poly.to_expr().to_string(), "x^3 + 3x^2 + 3x + 1");
        assert_eq!(Polynomial::zero().to_expr().to_string(), "0");
    }

    #[test]
    fn from_expr_accepts_constant_division_only() {
        assert_eq!(
            Polynomial::from_expr(&p("x/2 + 1"))
                .unwrap()
                .to_expr()
                .to_string(),
            "1/2 * x + 1"
        );
        assert!(Polynomial::from_expr(&p("1/x")).is_none());
        assert!(Polynomial::from_expr(&p("sin(x)")).is_none());
        assert!(Polynomial::from_expr(&p("x^(1/2)")).is_none());
        assert!(Polynomial::from_expr(&p("x^-1")).is_none());
    }

    #[test]
    fn univariate_coefficients() {
        let poly = Polynomial::from_expr(&p("x^2 - 3x + 2")).unwrap();
        let coeffs = poly.univariate_coeffs("x").unwrap();
        assert_eq!(
            coeffs,
            vec![Number::int(2), Number::int(-3), Number::int(1)]
        );
        assert!(poly.univariate_coeffs("y").is_none());
        let poly2 = Polynomial::from_expr(&p("x^2 + y")).unwrap();
        assert!(poly2.univariate_coeffs("x").is_none());
    }

    #[test]
    fn synthetic_division() {
        // x^3 - 6x^2 + 11x - 6 divided by (x - 2) → x^2 - 4x + 3, remainder 0.
        let coeffs = vec![
            Number::int(-6),
            Number::int(11),
            Number::int(-6),
            Number::int(1),
        ];
        let (q, r) = divide_by_linear_asc(&coeffs, Number::int(2)).unwrap();
        assert_eq!(r, Number::int(0));
        assert_eq!(q, vec![Number::int(3), Number::int(-4), Number::int(1)]);
        let (_, r2) = divide_by_linear_asc(&coeffs, Number::int(1)).unwrap();
        assert_eq!(r2, Number::int(0));
        assert_eq!(eval_coeffs(&coeffs, Number::int(2)), Number::int(0));
    }
}
