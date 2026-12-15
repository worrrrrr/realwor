//! Algebraic simplification and expansion.

use crate::eval::apply_function;
use crate::expr::Expr;
use crate::number::Number;
use crate::polynomial::Polynomial;

/// Apply local algebraic simplification rules recursively.
pub fn simplify(expr: &Expr) -> Expr {
    match expr {
        Expr::Num(_) | Expr::Var(_) => expr.clone(),
        Expr::Neg(a) => simplify_neg(simplify(a)),
        Expr::Add(a, b) => simplify_add(simplify(a), simplify(b)),
        Expr::Sub(a, b) => simplify_sub(simplify(a), simplify(b)),
        Expr::Mul(a, b) => simplify_mul(simplify(a), simplify(b)),
        Expr::Div(a, b) => simplify_div(simplify(a), simplify(b)),
        Expr::Pow(a, b) => simplify_pow(simplify(a), simplify(b)),
        Expr::Func(name, args) => {
            let args: Vec<Expr> = args.iter().map(simplify).collect();
            if args.iter().all(|a| a.is_num()) {
                let nums: Vec<Number> = args.iter().filter_map(|a| a.as_num()).collect();
                if let Ok(value) = apply_function(name, &nums) {
                    return Expr::Num(value);
                }
            }
            Expr::Func(name.clone(), args)
        }
    }
}

fn simplify_neg(a: Expr) -> Expr {
    match a {
        Expr::Num(n) => Expr::Num(n.neg()),
        Expr::Neg(inner) => *inner,
        other => Expr::neg(other),
    }
}

fn simplify_add(a: Expr, b: Expr) -> Expr {
    if a.is_zero() {
        return b;
    }
    if b.is_zero() {
        return a;
    }
    if let (Some(x), Some(y)) = (a.as_num(), b.as_num()) {
        return Expr::Num(x.add(y));
    }
    // Keep numeric constants on the right: 1 + x^2 → x^2 + 1.
    if a.is_num() && !b.is_num() {
        return simplify_add(b, a);
    }
    if a == b {
        return simplify_mul(Expr::int(2), a);
    }
    if let Expr::Neg(x) = b {
        return simplify_sub(a, *x);
    }
    if let Expr::Neg(x) = a {
        // (-x) + b = b - x
        return simplify_sub(b, *x);
    }
    Expr::add(a, b)
}

fn simplify_sub(a: Expr, b: Expr) -> Expr {
    if b.is_zero() {
        return a;
    }
    if a.is_zero() {
        return simplify_neg(b);
    }
    if let (Some(x), Some(y)) = (a.as_num(), b.as_num()) {
        return Expr::Num(x.sub(y));
    }
    if a == b {
        return Expr::int(0);
    }
    if let Expr::Neg(x) = b {
        return simplify_add(a, *x);
    }
    if let Expr::Neg(x) = a {
        // (-x) - b = -(x + b)
        return simplify_neg(simplify_add(*x, b));
    }
    Expr::sub(a, b)
}

fn simplify_mul(a: Expr, b: Expr) -> Expr {
    if a.is_zero() || b.is_zero() {
        return Expr::int(0);
    }
    if a.is_one() {
        return b;
    }
    if b.is_one() {
        return a;
    }
    if let (Some(x), Some(y)) = (a.as_num(), b.as_num()) {
        return Expr::Num(x.mul(y));
    }
    // (n / d) * b → (n * b) / d, and (n1 / d1) * (n2 / d2) → (n1*n2)/(d1*d2).
    // This keeps derivative results such as (1/u) * u' as a single fraction.
    if let Expr::Div(n, d) = &a {
        if let Expr::Div(m, e) = &b {
            let numerator = simplify_mul((**n).clone(), (**m).clone());
            let denominator = simplify_mul((**d).clone(), (**e).clone());
            return simplify_div(numerator, denominator);
        }
        let numerator = simplify_mul((**n).clone(), b);
        return simplify_div(numerator, (**d).clone());
    }
    if let Expr::Div(m, e) = &b {
        let numerator = simplify_mul(a, (**m).clone());
        return simplify_div(numerator, (**e).clone());
    }
    let mut coefficient = Number::int(1);
    let mut factors = Vec::new();
    collect_product(&a, &mut coefficient, &mut factors);
    collect_product(&b, &mut coefficient, &mut factors);
    build_product(coefficient, factors)
}

fn collect_product(expr: &Expr, coefficient: &mut Number, factors: &mut Vec<Expr>) {
    match expr {
        Expr::Num(n) => *coefficient = coefficient.mul(*n),
        Expr::Neg(inner) => {
            *coefficient = coefficient.neg();
            collect_product(inner, coefficient, factors);
        }
        Expr::Mul(x, y) => {
            collect_product(x, coefficient, factors);
            collect_product(y, coefficient, factors);
        }
        other => factors.push(other.clone()),
    }
}

fn build_product(coefficient: Number, factors: Vec<Expr>) -> Expr {
    if coefficient.is_zero() {
        return Expr::int(0);
    }
    if factors.is_empty() {
        return Expr::Num(coefficient);
    }
    let mut grouped: Vec<(Expr, usize)> = Vec::new();
    for factor in factors {
        if let Some(entry) = grouped.iter_mut().find(|(e, _)| *e == factor) {
            entry.1 += 1;
        } else {
            grouped.push((factor, 1));
        }
    }
    // Present simpler monomial factors first: x before (x + 1)^2 before
    // functions, then sums/quotients. The sort is stable within each category.
    grouped.sort_by_key(|(factor, _)| factor_display_order(factor));
    let mut parts: Vec<Expr> = grouped
        .into_iter()
        .map(|(f, n)| {
            if n == 1 {
                f
            } else {
                Expr::pow(f, Expr::int(n as i128))
            }
        })
        .collect();
    let mut product = parts.remove(0);
    for part in parts {
        product = Expr::mul(product, part);
    }
    if coefficient.is_one() {
        product
    } else if coefficient == Number::int(-1) {
        Expr::neg(product)
    } else {
        Expr::mul(Expr::Num(coefficient), product)
    }
}

fn factor_display_order(expr: &Expr) -> u8 {
    match expr {
        Expr::Var(_) => 0,
        Expr::Pow(base, _) if matches!(base.as_ref(), Expr::Var(_)) => 1,
        Expr::Pow(..) => 2,
        Expr::Func(..) => 3,
        Expr::Div(..) => 4,
        Expr::Add(..) | Expr::Sub(..) => 5,
        Expr::Num(_) | Expr::Neg(_) | Expr::Mul(..) => 4,
    }
}

fn simplify_div(a: Expr, b: Expr) -> Expr {
    if b.is_zero() {
        return Expr::div(a, b);
    }
    if a.is_zero() {
        return Expr::int(0);
    }
    if b.is_one() {
        return a;
    }
    if let (Some(x), Some(y)) = (a.as_num(), b.as_num()) {
        if let Ok(v) = x.div(y) {
            return Expr::Num(v);
        }
        return Expr::div(a, b);
    }
    if let Expr::Neg(x) = b {
        return simplify_neg(simplify_div(a, *x));
    }
    if let Expr::Neg(x) = a {
        return simplify_neg(simplify_div(*x, b));
    }
    if a == b {
        return Expr::int(1);
    }
    Expr::div(a, b)
}

fn simplify_pow(base: Expr, exponent: Expr) -> Expr {
    if let Some(e) = exponent.as_num() {
        if e.is_zero() {
            return Expr::int(1);
        }
        if e.is_one() {
            return base;
        }
        if base.is_one() {
            return Expr::int(1);
        }
        if base.is_zero() {
            if let Some(i) = e.as_i128() {
                if i > 0 {
                    return Expr::int(0);
                }
            }
        }
        if let Some(b) = base.as_num() {
            if let Ok(v) = b.pow(e) {
                return Expr::Num(v);
            }
        }
        // (x^a)^n = x^(a*n) for integer n (domain caveats aside).
        if let (Expr::Pow(inner, a), Some(n)) = (&base, e.as_i128()) {
            if let Some(a_num) = a.as_num() {
                if let Some(a_int) = a_num.as_i128() {
                    if let Some(product) = a_int.checked_mul(n) {
                        return simplify_pow((**inner).clone(), Expr::int(product));
                    }
                }
            }
        }
    }
    if let Some(a) = base.as_num() {
        if a.is_zero() {
            return Expr::int(0);
        }
    }
    Expr::pow(base, exponent)
}

fn is_monomial_shape(expr: &Expr) -> bool {
    match expr {
        Expr::Num(_) | Expr::Var(_) => true,
        Expr::Neg(a) => is_monomial_shape(a),
        Expr::Mul(a, b) | Expr::Div(a, b) => is_monomial_shape(a) && is_monomial_shape(b),
        Expr::Pow(base, exponent) => {
            matches!(exponent.as_i128(), Some(e) if e >= 0) && is_monomial_shape(base)
        }
        _ => false,
    }
}

fn is_flat_polynomial_shape(expr: &Expr) -> bool {
    match expr {
        Expr::Num(_) | Expr::Var(_) => true,
        Expr::Neg(a) => is_flat_polynomial_shape(a),
        Expr::Add(a, b) | Expr::Sub(a, b) => {
            is_flat_polynomial_shape(a) && is_flat_polynomial_shape(b)
        }
        other => is_monomial_shape(other),
    }
}

/// Simplify and, when the result is already in flat polynomial form (a sum of
/// monomials), collect it into canonical polynomial order. Factored forms such
/// as `2(x + 1)` or `(x + 1)^2` are deliberately left factored.
pub fn simplify_flat_polynomial(expr: &Expr) -> Expr {
    let s = simplify(expr);
    if is_flat_polynomial_shape(&s) {
        if let Some(poly) = Polynomial::from_expr(&s) {
            return poly.to_expr();
        }
    }
    s
}

/// Distribute products and non-negative integer powers over sums.
pub fn expand(expr: &Expr) -> Expr {
    let raw = expand_rec(expr);
    // Collecting into a canonical polynomial gives p*x + q*x → (p + q)*x.
    if let Some(poly) = Polynomial::from_expr(&raw) {
        poly.to_expr()
    } else {
        simplify(&raw)
    }
}

fn expand_rec(expr: &Expr) -> Expr {
    match expr {
        Expr::Num(_) | Expr::Var(_) => expr.clone(),
        Expr::Neg(a) => Expr::neg(expand_rec(a)),
        Expr::Add(a, b) => Expr::add(expand_rec(a), expand_rec(b)),
        Expr::Sub(a, b) => Expr::sub(expand_rec(a), expand_rec(b)),
        Expr::Mul(a, b) => {
            let a = expand_rec(a);
            let b = expand_rec(b);
            expand_mul(&a, &b)
        }
        Expr::Div(a, b) => Expr::div(expand_rec(a), expand_rec(b)),
        Expr::Pow(base, exponent) => {
            let b = expand_rec(base);
            let e = expand_rec(exponent);
            if let Some(n) = e.as_i128() {
                if (0..=32).contains(&n) {
                    let mut acc = Expr::int(1);
                    for _ in 0..n {
                        acc = expand_mul(&acc, &b);
                    }
                    return simplify(&acc);
                }
            }
            Expr::pow(b, e)
        }
        Expr::Func(name, args) => Expr::Func(name.clone(), args.iter().map(expand_rec).collect()),
    }
}

fn expand_mul(a: &Expr, b: &Expr) -> Expr {
    match (a, b) {
        (Expr::Add(x, y), _) => {
            let left = expand_mul(x, b);
            let right = expand_mul(y, b);
            simplify_add(left, right)
        }
        (_, Expr::Add(x, y)) => {
            let left = expand_mul(a, x);
            let right = expand_mul(a, y);
            simplify_add(left, right)
        }
        (Expr::Sub(x, y), _) => {
            let left = expand_mul(x, b);
            let right = expand_mul(y, b);
            simplify_sub(left, right)
        }
        (_, Expr::Sub(x, y)) => {
            let left = expand_mul(a, x);
            let right = expand_mul(a, y);
            simplify_sub(left, right)
        }
        (Expr::Neg(x), _) => simplify_neg(expand_mul(x, b)),
        (_, Expr::Neg(y)) => simplify_neg(expand_mul(a, y)),
        _ => simplify_mul(a.clone(), b.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_expression;

    fn p(s: &str) -> Expr {
        parse_expression(s).unwrap()
    }

    #[test]
    fn basic_identities() {
        assert_eq!(simplify(&p("x + 0")).to_string(), "x");
        assert_eq!(simplify(&p("x * 1")).to_string(), "x");
        assert_eq!(simplify(&p("x * 0")).to_string(), "0");
        assert_eq!(simplify(&p("x - x")).to_string(), "0");
        assert_eq!(simplify(&p("x / x")).to_string(), "1");
        assert_eq!(simplify(&p("x + x")).to_string(), "2x");
        assert_eq!(simplify(&p("(x)")).to_string(), "x");
        assert_eq!(simplify(&p("--x")).to_string(), "x");
        assert_eq!(simplify(&p("x * 2")).to_string(), "2x");
        assert_eq!(simplify(&p("2 * x * 3")).to_string(), "6x");
        assert_eq!(simplify(&p("x^0")).to_string(), "1");
        assert_eq!(simplify(&p("x^1")).to_string(), "x");
        assert_eq!(simplify(&p("(x^2)^3")).to_string(), "x^6");
        assert_eq!(simplify(&p("x * x")).to_string(), "x^2");
    }

    #[test]
    fn numeric_folding() {
        assert_eq!(simplify(&p("1/3 + 1/4")).to_string(), "7/12");
        assert_eq!(simplify(&p("sqrt(16)")).to_string(), "4");
        assert_eq!(simplify(&p("factorial(5)")).to_string(), "120");
        assert_eq!(simplify(&p("sin(0)")).to_string(), "0");
        // Domain errors stay symbolic rather than panicking.
        assert_eq!(simplify(&p("ln(-1)")).to_string(), "ln(-1)");
    }

    #[test]
    fn expand_products_and_powers() {
        assert_eq!(expand(&p("(x + 1)(x + 2)")).to_string(), "x^2 + 3x + 2");
        assert_eq!(expand(&p("(x + 1)^3")).to_string(), "x^3 + 3x^2 + 3x + 1");
        assert_eq!(expand(&p("(x - 1)(x + 1)")).to_string(), "x^2 - 1");
        assert_eq!(expand(&p("(x + y)^2")).to_string(), "x^2 + 2 * x * y + y^2");
        assert_eq!(expand(&p("2x + 3x")).to_string(), "5x");
        assert_eq!(expand(&p("(2x + 1)(x - 3)")).to_string(), "2x^2 - 5x - 3");
    }
}
