//! Differentiation, symbolic indefinite integration for common forms, and
//! adaptive-Simpson definite integration.

use crate::eval::{eval, eval_f64, replace_constants, Context};
use crate::expr::Expr;
use crate::number::{format_float, Number};
use crate::polynomial::Polynomial;
use crate::simplify::{simplify, simplify_flat_polynomial};
use crate::{CalcError, Result};

/// Differentiate `expr` with respect to `var`.
pub fn differentiate(expr: &Expr, var: &str) -> Result<Expr> {
    let derivative = differentiate_raw(expr, var)?;
    Ok(simplify_flat_polynomial(&derivative))
}

fn differentiate_raw(expr: &Expr, var: &str) -> Result<Expr> {
    if !expr.contains_var(var) {
        return Ok(Expr::int(0));
    }
    match expr {
        Expr::Num(_) => Ok(Expr::int(0)),
        Expr::Var(_) => Ok(Expr::int(1)),
        Expr::Neg(a) => Ok(Expr::neg(differentiate_raw(a, var)?)),
        Expr::Add(a, b) => Ok(Expr::add(
            differentiate_raw(a, var)?,
            differentiate_raw(b, var)?,
        )),
        Expr::Sub(a, b) => Ok(Expr::sub(
            differentiate_raw(a, var)?,
            differentiate_raw(b, var)?,
        )),
        Expr::Mul(a, b) => {
            let da = differentiate_raw(a, var)?;
            let db = differentiate_raw(b, var)?;
            Ok(Expr::add(
                Expr::mul(da, (**b).clone()),
                Expr::mul((**a).clone(), db),
            ))
        }
        Expr::Div(a, b) => {
            let da = differentiate_raw(a, var)?;
            let db = differentiate_raw(b, var)?;
            let numerator = Expr::sub(Expr::mul(da, (**b).clone()), Expr::mul((**a).clone(), db));
            let denominator = Expr::pow((**b).clone(), Expr::int(2));
            Ok(Expr::div(numerator, denominator))
        }
        Expr::Pow(a, b) => {
            let da = differentiate_raw(a, var)?;
            let db = differentiate_raw(b, var)?;
            let base_has_var = a.contains_var(var);
            let exponent_has_var = b.contains_var(var);
            if !exponent_has_var {
                // d/dx u^n = n·u^(n−1)·u'
                let exponent_minus_one = Expr::sub((**b).clone(), Expr::int(1));
                let power = Expr::pow((**a).clone(), exponent_minus_one);
                Ok(Expr::mul(Expr::mul((**b).clone(), power), da))
            } else if !base_has_var {
                // d/dx c^v = c^v · ln(c) · v'
                if let Expr::Num(n) = a.as_ref() {
                    if n.to_f64() <= 0.0 {
                        return Err(CalcError::Unsupported(
                            "a negative or zero constant raised to a variable power is not real-differentiable"
                                .into(),
                        ));
                    }
                }
                let power = Expr::pow((**a).clone(), (**b).clone());
                if matches!(a.as_ref(), Expr::Var(v) if v == "e") {
                    return Ok(Expr::mul(power, db));
                }
                let ln_base = Expr::func("ln", vec![(**a).clone()]);
                Ok(Expr::mul(power, Expr::mul(db, ln_base)))
            } else {
                // Logarithmic differentiation: (u^v)' = u^v (v' ln u + v u'/u)
                let power = Expr::pow((**a).clone(), (**b).clone());
                let ln_u = Expr::func("ln", vec![(**a).clone()]);
                let first = Expr::mul(db, ln_u);
                let second = Expr::div(Expr::mul((**b).clone(), da), (**a).clone());
                Ok(Expr::mul(power, Expr::add(first, second)))
            }
        }
        Expr::Func(name, args) => differentiate_function(name, args, var),
    }
}

fn differentiate_function(name: &str, args: &[Expr], var: &str) -> Result<Expr> {
    if name == "log" && args.len() == 2 {
        if args[1].contains_var(var) {
            return Err(CalcError::Unsupported(
                "logarithm base depending on the variable is not supported".into(),
            ));
        }
        let du = differentiate_raw(&args[0], var)?;
        let denominator = Expr::mul(args[0].clone(), Expr::func("ln", vec![args[1].clone()]));
        return Ok(Expr::div(du, denominator));
    }
    if args.len() != 1 {
        return Err(CalcError::Unsupported(format!(
            "cannot differentiate '{name}' with {} arguments",
            args.len()
        )));
    }
    let u = &args[0];
    if !u.contains_var(var) {
        return Ok(Expr::int(0));
    }
    let du = differentiate_raw(u, var)?;
    let one = Expr::int(1);
    let two = Expr::int(2);
    let outer = match name {
        "sin" => Expr::func("cos", vec![u.clone()]),
        "cos" => Expr::neg(Expr::func("sin", vec![u.clone()])),
        "tan" => Expr::div(
            one.clone(),
            Expr::pow(Expr::func("cos", vec![u.clone()]), two.clone()),
        ),
        "sec" => Expr::mul(
            Expr::func("sec", vec![u.clone()]),
            Expr::func("tan", vec![u.clone()]),
        ),
        "csc" => Expr::neg(Expr::mul(
            Expr::func("csc", vec![u.clone()]),
            Expr::func("cot", vec![u.clone()]),
        )),
        "cot" => Expr::neg(Expr::pow(Expr::func("csc", vec![u.clone()]), two.clone())),
        "asin" | "arcsin" => Expr::div(
            one.clone(),
            Expr::func(
                "sqrt",
                vec![Expr::sub(one.clone(), Expr::pow(u.clone(), two.clone()))],
            ),
        ),
        "acos" | "arccos" => Expr::neg(Expr::div(
            one.clone(),
            Expr::func(
                "sqrt",
                vec![Expr::sub(one.clone(), Expr::pow(u.clone(), two.clone()))],
            ),
        )),
        "atan" | "arctan" => Expr::div(
            one.clone(),
            Expr::add(one.clone(), Expr::pow(u.clone(), two.clone())),
        ),
        "sinh" => Expr::func("cosh", vec![u.clone()]),
        "cosh" => Expr::func("sinh", vec![u.clone()]),
        "tanh" => Expr::div(
            one.clone(),
            Expr::pow(Expr::func("cosh", vec![u.clone()]), two.clone()),
        ),
        "asinh" => Expr::div(
            one.clone(),
            Expr::func(
                "sqrt",
                vec![Expr::add(one.clone(), Expr::pow(u.clone(), two.clone()))],
            ),
        ),
        "acosh" => Expr::div(
            one.clone(),
            Expr::func(
                "sqrt",
                vec![Expr::sub(Expr::pow(u.clone(), two.clone()), one.clone())],
            ),
        ),
        "atanh" => Expr::div(
            one.clone(),
            Expr::sub(one.clone(), Expr::pow(u.clone(), two.clone())),
        ),
        "exp" => Expr::func("exp", vec![u.clone()]),
        "ln" | "log" => Expr::div(one.clone(), u.clone()),
        "log10" => Expr::div(
            one.clone(),
            Expr::mul(u.clone(), Expr::func("ln", vec![Expr::int(10)])),
        ),
        "log2" => Expr::div(
            one.clone(),
            Expr::mul(u.clone(), Expr::func("ln", vec![Expr::int(2)])),
        ),
        "sqrt" => Expr::div(
            one.clone(),
            Expr::mul(two.clone(), Expr::func("sqrt", vec![u.clone()])),
        ),
        "cbrt" => Expr::div(
            one.clone(),
            Expr::mul(
                Expr::int(3),
                Expr::pow(Expr::func("cbrt", vec![u.clone()]), two.clone()),
            ),
        ),
        "abs" => Expr::func("sign", vec![u.clone()]),
        "rad" => Expr::div(Expr::var("pi"), Expr::int(180)),
        "deg" => Expr::div(Expr::int(180), Expr::var("pi")),
        other => {
            return Err(CalcError::Unsupported(format!(
                "cannot differentiate function '{other}'"
            )))
        }
    };
    Ok(Expr::mul(outer, du))
}

/// Coefficients `(a, b)` when `expr` is linear in `var` (with built-in
/// constants treated numerically), and `a ≠ 0`.
fn linear_in_var(expr: &Expr, var: &str) -> Option<(Number, Number)> {
    let replaced = replace_constants(expr);
    let poly = Polynomial::from_expr(&replaced)?;
    if poly.variables().iter().any(|v| v != var) {
        return None;
    }
    let coeffs = poly.univariate_coeffs(var)?;
    if coeffs.len() > 2 {
        return None;
    }
    let intercept = coeffs.first().copied().unwrap_or_else(|| Number::int(0));
    let slope = coeffs.get(1).copied().unwrap_or_else(|| Number::int(0));
    if slope.is_zero() {
        None
    } else {
        Some((slope, intercept))
    }
}

fn integrate_polynomial(coeffs: &[Number], var: &str) -> Option<Expr> {
    let mut out = vec![Number::int(0); coeffs.len() + 1];
    for (power, coeff) in coeffs.iter().enumerate() {
        if coeff.is_zero() {
            continue;
        }
        let divisor = Number::int((power + 1) as i128);
        out[power + 1] = coeff.div(divisor).ok()?;
    }
    Some(Polynomial::from_univariate(var, &out).to_expr())
}

/// Symbolic antiderivative for polynomials and common linear-argument forms.
/// Returns `None` when no rule applies.
pub fn integrate_indefinite(expr: &Expr, var: &str) -> Option<Expr> {
    if !expr.contains_var(var) {
        return Some(simplify(&Expr::mul(expr.clone(), Expr::var(var))));
    }
    // Pure polynomial in var (other symbols are allowed only as coefficients
    // via the recursive rules below).
    if let Some(poly) = Polynomial::from_expr(expr) {
        if poly.variables().iter().all(|v| v == var) {
            if let Some(coeffs) = poly.univariate_coeffs(var) {
                if let Some(integral) = integrate_polynomial(&coeffs, var) {
                    return Some(integral);
                }
            }
        }
    }
    match expr {
        Expr::Num(_) | Expr::Var(_) => {
            // Variable powers that were not caught by the polynomial path
            // (for example a symbolic exponent) are not integrable here.
            None
        }
        Expr::Neg(a) => Some(simplify(&Expr::neg(integrate_indefinite(a, var)?))),
        Expr::Add(a, b) => Some(simplify(&Expr::add(
            integrate_indefinite(a, var)?,
            integrate_indefinite(b, var)?,
        ))),
        Expr::Sub(a, b) => Some(simplify(&Expr::sub(
            integrate_indefinite(a, var)?,
            integrate_indefinite(b, var)?,
        ))),
        Expr::Mul(a, b) => {
            if !a.contains_var(var) {
                Some(simplify(&Expr::mul(
                    (**a).clone(),
                    integrate_indefinite(b, var)?,
                )))
            } else if !b.contains_var(var) {
                Some(simplify(&Expr::mul(
                    (**b).clone(),
                    integrate_indefinite(a, var)?,
                )))
            } else {
                None
            }
        }
        Expr::Div(a, b) => {
            if !b.contains_var(var) {
                Some(simplify(&Expr::div(
                    integrate_indefinite(a, var)?,
                    (**b).clone(),
                )))
            } else if !a.contains_var(var) {
                let (slope, _) = linear_in_var(b, var)?;
                let ln = Expr::func("ln", vec![Expr::func("abs", vec![(**b).clone()])]);
                Some(simplify(&Expr::div(
                    Expr::mul((**a).clone(), ln),
                    Expr::Num(slope),
                )))
            } else {
                None
            }
        }
        Expr::Pow(base, exponent) => {
            let n = exponent.as_num()?;
            let (slope, _) = linear_in_var(base, var)?;
            if n == Number::int(-1) {
                let ln = Expr::func("ln", vec![Expr::func("abs", vec![(**base).clone()])]);
                Some(simplify(&Expr::div(ln, Expr::Num(slope))))
            } else {
                let new_exponent = n.add(Number::int(1));
                if new_exponent.is_zero() {
                    return None;
                }
                let power = Expr::pow((**base).clone(), Expr::Num(new_exponent));
                let denominator = slope.mul(new_exponent);
                Some(simplify(&Expr::div(power, Expr::Num(denominator))))
            }
        }
        Expr::Func(name, args) => {
            if args.len() != 1 {
                return None;
            }
            let u = &args[0];
            let (slope, _) = linear_in_var(u, var)?;
            let ln_abs = |inner: Expr| Expr::func("ln", vec![Expr::func("abs", vec![inner])]);
            let outer = match name.as_str() {
                "sin" => Expr::neg(Expr::func("cos", vec![u.clone()])),
                "cos" => Expr::func("sin", vec![u.clone()]),
                "tan" => Expr::neg(ln_abs(Expr::func("cos", vec![u.clone()]))),
                "sec" => ln_abs(Expr::add(
                    Expr::func("sec", vec![u.clone()]),
                    Expr::func("tan", vec![u.clone()]),
                )),
                "csc" => ln_abs(Expr::sub(
                    Expr::func("csc", vec![u.clone()]),
                    Expr::func("cot", vec![u.clone()]),
                )),
                "cot" => ln_abs(Expr::func("sin", vec![u.clone()])),
                "sinh" => Expr::func("cosh", vec![u.clone()]),
                "cosh" => Expr::func("sinh", vec![u.clone()]),
                "tanh" => ln_abs(Expr::func("cosh", vec![u.clone()])),
                "exp" => Expr::func("exp", vec![u.clone()]),
                "ln" | "log" => Expr::sub(
                    Expr::mul(u.clone(), Expr::func("ln", vec![u.clone()])),
                    u.clone(),
                ),
                "log10" => Expr::div(
                    Expr::sub(
                        Expr::mul(u.clone(), Expr::func("ln", vec![u.clone()])),
                        u.clone(),
                    ),
                    Expr::func("ln", vec![Expr::int(10)]),
                ),
                "log2" => Expr::div(
                    Expr::sub(
                        Expr::mul(u.clone(), Expr::func("ln", vec![u.clone()])),
                        u.clone(),
                    ),
                    Expr::func("ln", vec![Expr::int(2)]),
                ),
                "sqrt" => Expr::mul(
                    Expr::div(Expr::int(2), Expr::int(3)),
                    Expr::pow(u.clone(), Expr::div(Expr::int(3), Expr::int(2))),
                ),
                "cbrt" => Expr::mul(
                    Expr::div(Expr::int(3), Expr::int(4)),
                    Expr::pow(u.clone(), Expr::div(Expr::int(4), Expr::int(3))),
                ),
                _ => return None,
            };
            Some(simplify(&Expr::div(outer, Expr::Num(slope))))
        }
    }
}

/// Result of a definite integral.
#[derive(Debug, Clone, PartialEq)]
pub struct DefiniteIntegral {
    /// Exact/symbolic result when an antiderivative could be evaluated at both
    /// bounds. It may still be a floating-point value (e.g. from sin(π)).
    pub exact: Option<Number>,
    pub numeric: f64,
    pub antiderivative: Option<Expr>,
    pub steps: Vec<String>,
    pub notes: Vec<String>,
}

fn eval_at(expr: &Expr, var: &str, x: f64) -> Result<f64> {
    let mut ctx = Context::new();
    ctx.set(var, Number::float(x));
    eval_f64(expr, &ctx)
}

fn simpson_rule<F>(f: &F, a: f64, b: f64) -> Result<f64>
where
    F: Fn(f64) -> Result<f64>,
{
    let mid = (a + b) / 2.0;
    let value = (b - a) / 6.0 * (f(a)? + 4.0 * f(mid)? + f(b)?);
    if value.is_finite() {
        Ok(value)
    } else {
        Err(CalcError::Domain(
            "integrand produced a non-finite value".into(),
        ))
    }
}

fn adaptive_simpson<F>(f: &F, a: f64, b: f64, eps: f64, whole: f64, depth: u32) -> Result<f64>
where
    F: Fn(f64) -> Result<f64>,
{
    let mid = (a + b) / 2.0;
    let left = simpson_rule(f, a, mid)?;
    let right = simpson_rule(f, mid, b)?;
    let delta = left + right - whole;
    if depth == 0 || delta.abs() <= 15.0 * eps {
        Ok(left + right + delta / 15.0)
    } else {
        let left_value = adaptive_simpson(f, a, mid, eps / 2.0, left, depth - 1)?;
        let right_value = adaptive_simpson(f, mid, b, eps / 2.0, right, depth - 1)?;
        Ok(left_value + right_value)
    }
}

fn quadrature(expr: &Expr, var: &str, a: f64, b: f64) -> Result<f64> {
    let f = |x: f64| eval_at(expr, var, x);
    let whole = simpson_rule(&f, a, b)?;
    let tolerance = 1e-10 * (1.0 + whole.abs());
    adaptive_simpson(&f, a, b, tolerance, whole, 24)
}

/// Compute a definite integral, using an antiderivative when available and
/// adaptive Simpson quadrature in all cases.
pub fn definite_integral(
    expr: &Expr,
    var: &str,
    lower: Number,
    upper: Number,
) -> Result<DefiniteIntegral> {
    let antiderivative = integrate_indefinite(expr, var);
    let mut steps = Vec::new();
    let mut notes = Vec::new();
    let mut exact: Option<Number> = None;

    if let Some(anti) = &antiderivative {
        steps.push(format!("Find an antiderivative: F({var}) = {anti}."));
        let mut ctx_lower = Context::new();
        ctx_lower.set(var, lower);
        let mut ctx_upper = Context::new();
        ctx_upper.set(var, upper);
        match (eval(anti, &ctx_lower), eval(anti, &ctx_upper)) {
            (Ok(f_lower), Ok(f_upper)) => {
                let value = f_upper.sub(f_lower);
                if value.to_f64().is_finite() {
                    let upper_text = if f_upper.is_negative() {
                        format!("({})", f_upper.format_exact())
                    } else {
                        f_upper.format_exact()
                    };
                    let lower_text = if f_lower.is_negative() {
                        format!("({})", f_lower.format_exact())
                    } else {
                        f_lower.format_exact()
                    };
                    steps.push(format!(
                        "Evaluate F({}) − F({}) = {} − {} = {}.",
                        format_float(upper.to_f64()),
                        format_float(lower.to_f64()),
                        upper_text,
                        lower_text,
                        value.format_exact()
                    ));
                    exact = Some(value);
                } else {
                    notes.push(
                        "The antiderivative is not finite at a bound; using quadrature.".into(),
                    );
                }
            }
            _ => {
                notes.push(
                    "The antiderivative could not be evaluated at both bounds (possible endpoint singularity); using quadrature."
                        .into(),
                );
            }
        }
    } else {
        steps.push("No elementary antiderivative rule applies; using numeric quadrature.".into());
    }

    let numeric_result = quadrature(expr, var, lower.to_f64(), upper.to_f64());
    let numeric = match (&exact, numeric_result) {
        (Some(ex), Ok(num)) => {
            steps.push(format!(
                "Adaptive Simpson quadrature gives ≈ {}.",
                format_float(num)
            ));
            let exf = ex.to_f64();
            if (exf - num).abs() > 1e-6 * (1.0 + exf.abs()) {
                notes.push(
                    "The symbolic and quadrature values differ; this can happen near integrand singularities."
                        .into(),
                );
            }
            num
        }
        (Some(ex), Err(e)) => {
            notes.push(format!(
                "Quadrature could not evaluate the integrand ({e}); the antiderivative value is reported."
            ));
            ex.to_f64()
        }
        (None, Ok(num)) => {
            steps.push(format!(
                "Adaptive Simpson quadrature gives ≈ {}.",
                format_float(num)
            ));
            num
        }
        (None, Err(e)) => return Err(e),
    };
    notes.push(
        "Quadrature uses adaptive Simpson's rule (absolute tolerance 1e-10, maximum depth 24)."
            .into(),
    );

    Ok(DefiniteIntegral {
        exact,
        numeric,
        antiderivative,
        steps,
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_expression;

    fn p(s: &str) -> Expr {
        parse_expression(s).unwrap()
    }

    fn d(s: &str, var: &str) -> String {
        differentiate(&p(s), var).unwrap().to_string()
    }

    #[test]
    fn derivatives_of_polynomials() {
        assert_eq!(d("x^2", "x"), "2x");
        assert_eq!(d("x^3 - 2x", "x"), "3x^2 - 2");
        assert_eq!(d("5", "x"), "0");
        assert_eq!(d("x^2 * x", "x"), "3x^2");
        assert_eq!(d("(x + 1)^2", "x"), "2(x + 1)");
        assert_eq!(d("x^4 - 5x^2 + 4", "x"), "4x^3 - 10x");
    }

    #[test]
    fn product_quotient_chain_rules() {
        assert_eq!(d("x^2 * sin(x)", "x"), "2 * x * sin(x) + x^2 * cos(x)");
        assert_eq!(d("sin(x) * cos(x)", "x"), "cos(x)^2 - sin(x)^2");
        assert_eq!(d("1/x", "x"), "-1 / x^2");
        assert_eq!(d("ln(x^2 + 1)", "x"), "2x / (x^2 + 1)");
        assert_eq!(d("sin(x^2)", "x"), "2 * x * cos(x^2)");
        assert_eq!(d("exp(2x)", "x"), "2 * exp(2x)");
        assert_eq!(d("(x^2 + 1)^3", "x"), "6 * x * (x^2 + 1)^2");
    }

    #[test]
    fn derivatives_of_functions() {
        assert_eq!(d("sin(x)", "x"), "cos(x)");
        assert_eq!(d("cos(x)", "x"), "-sin(x)");
        assert_eq!(d("ln(x)", "x"), "1 / x");
        assert_eq!(d("sqrt(x)", "x"), "1 / (2 * sqrt(x))");
        assert_eq!(d("atan(x)", "x"), "1 / (x^2 + 1)");
        assert_eq!(d("tan(x)", "x"), "1 / cos(x)^2");
        assert_eq!(d("sin(2x)", "x"), "2 * cos(2x)");
        assert!(differentiate(&p("floor(x)"), "x").is_err());
        assert!(differentiate(&p("gcd(x, 2)"), "x").is_err());
    }

    #[test]
    fn indefinite_integrals() {
        assert_eq!(
            integrate_indefinite(&p("x^2"), "x").unwrap().to_string(),
            "1/3 * x^3"
        );
        assert_eq!(
            integrate_indefinite(&p("3x + 2"), "x").unwrap().to_string(),
            "3/2 * x^2 + 2x"
        );
        assert_eq!(
            integrate_indefinite(&p("cos(x)"), "x").unwrap().to_string(),
            "sin(x)"
        );
        assert_eq!(
            integrate_indefinite(&p("1/x"), "x").unwrap().to_string(),
            "ln(abs(x))"
        );
        assert_eq!(
            integrate_indefinite(&p("sin(2x)"), "x")
                .unwrap()
                .to_string(),
            "-cos(2x) / 2"
        );
        assert_eq!(
            integrate_indefinite(&p("exp(3x)"), "x")
                .unwrap()
                .to_string(),
            "exp(3x) / 3"
        );
        assert!(integrate_indefinite(&p("sin(x^2)"), "x").is_none());
        assert!(integrate_indefinite(&p("exp(-x^2)"), "x").is_none());
    }

    #[test]
    fn definite_integrals_exact_and_numeric() {
        let r = definite_integral(&p("x^2"), "x", Number::int(0), Number::int(1)).unwrap();
        assert_eq!(r.exact.unwrap(), Number::rational(1, 3).unwrap());
        assert!((r.numeric - 1.0 / 3.0).abs() < 1e-10);
        let pi_num = Number::float(std::f64::consts::PI);
        let r = definite_integral(&p("sin(x)"), "x", Number::int(0), pi_num).unwrap();
        assert!((r.exact.unwrap().to_f64() - 2.0).abs() < 1e-10);
        assert!((r.numeric - 2.0).abs() < 1e-9);
    }

    #[test]
    fn numeric_fallback_for_non_elementary_integrand() {
        let r = definite_integral(&p("exp(-x^2)"), "x", Number::int(0), Number::int(1)).unwrap();
        assert!(r.exact.is_none());
        assert!(r.antiderivative.is_none());
        assert!((r.numeric - 0.746_824_132_9).abs() < 1e-8, "{}", r.numeric);
        let r = definite_integral(&p("1/(1 + x^2)"), "x", Number::int(0), Number::int(1)).unwrap();
        assert!(r.exact.is_none());
        assert!((r.numeric - std::f64::consts::FRAC_PI_4).abs() < 1e-8);
    }

    #[test]
    fn reversed_and_zero_length_bounds() {
        let r = definite_integral(&p("x"), "x", Number::int(1), Number::int(0)).unwrap();
        assert_eq!(r.exact.unwrap(), Number::rational(-1, 2).unwrap());
        let r = definite_integral(&p("x"), "x", Number::int(2), Number::int(2)).unwrap();
        assert_eq!(r.exact.unwrap(), Number::int(0));
        assert_eq!(r.numeric, 0.0);
    }
}
