//! Numeric evaluation of expressions.

use crate::expr::Expr;
use crate::number::{isqrt_u128, Number, Rational};
use crate::CalcError;
use std::collections::BTreeMap;

/// Variable bindings for evaluation.
#[derive(Debug, Clone, Default)]
pub struct Context {
    vars: BTreeMap<String, Number>,
}

impl Context {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_var(mut self, name: impl Into<String>, value: Number) -> Self {
        self.vars.insert(name.into(), value);
        self
    }

    pub fn set(&mut self, name: impl Into<String>, value: Number) {
        self.vars.insert(name.into(), value);
    }

    pub fn get(&self, name: &str) -> Option<Number> {
        self.vars.get(name).copied()
    }
}

/// Evaluate an expression to a real number.
pub fn eval(expr: &Expr, ctx: &Context) -> Result<Number, CalcError> {
    match expr {
        Expr::Num(n) => Ok(*n),
        Expr::Var(name) => {
            if let Some(v) = ctx.get(name) {
                return Ok(v);
            }
            match name.as_str() {
                "pi" => Ok(Number::Float(std::f64::consts::PI)),
                "tau" => Ok(Number::Float(std::f64::consts::TAU)),
                "e" => Ok(Number::Float(std::f64::consts::E)),
                "phi" => Ok(Number::Float((1.0 + 5.0_f64.sqrt()) / 2.0)),
                _ => Err(CalcError::UnknownVariable(name.clone())),
            }
        }
        Expr::Neg(a) => Ok(eval(a, ctx)?.neg()),
        Expr::Add(a, b) => Ok(eval(a, ctx)?.add(eval(b, ctx)?)),
        Expr::Sub(a, b) => Ok(eval(a, ctx)?.sub(eval(b, ctx)?)),
        Expr::Mul(a, b) => Ok(eval(a, ctx)?.mul(eval(b, ctx)?)),
        Expr::Div(a, b) => eval(a, ctx)?.div(eval(b, ctx)?),
        Expr::Pow(a, b) => eval(a, ctx)?.pow(eval(b, ctx)?),
        Expr::Func(name, args) => {
            let values: Vec<Number> = args
                .iter()
                .map(|a| eval(a, ctx))
                .collect::<Result<Vec<_>, _>>()?;
            apply_function(name, &values)
        }
    }
}

/// Evaluate an expression to a float.
pub fn eval_f64(expr: &Expr, ctx: &Context) -> Result<f64, CalcError> {
    let value = eval(expr, ctx)?.to_f64();
    if value.is_finite() {
        Ok(value)
    } else {
        Err(CalcError::Domain(
            "expression evaluated to a non-finite value".into(),
        ))
    }
}

/// Replace the built-in constants (π, e, τ, φ) with their floating-point
/// values. Useful before polynomial algorithms that would otherwise treat
/// them as variables.
pub fn replace_constants(expr: &Expr) -> Expr {
    match expr {
        Expr::Var(name) => match name.as_str() {
            "pi" => Expr::Num(Number::float(std::f64::consts::PI)),
            "tau" => Expr::Num(Number::float(std::f64::consts::TAU)),
            "e" => Expr::Num(Number::float(std::f64::consts::E)),
            "phi" => Expr::Num(Number::float((1.0 + 5.0_f64.sqrt()) / 2.0)),
            _ => expr.clone(),
        },
        Expr::Num(_) => expr.clone(),
        Expr::Neg(a) => Expr::neg(replace_constants(a)),
        Expr::Add(a, b) => Expr::add(replace_constants(a), replace_constants(b)),
        Expr::Sub(a, b) => Expr::sub(replace_constants(a), replace_constants(b)),
        Expr::Mul(a, b) => Expr::mul(replace_constants(a), replace_constants(b)),
        Expr::Div(a, b) => Expr::div(replace_constants(a), replace_constants(b)),
        Expr::Pow(a, b) => Expr::pow(replace_constants(a), replace_constants(b)),
        Expr::Func(name, args) => {
            Expr::Func(name.clone(), args.iter().map(replace_constants).collect())
        }
    }
}

fn arity(name: &str, args: &[Number], expected: &str) -> Result<(), CalcError> {
    let ok = match expected {
        "1" => args.len() == 1,
        "2" => args.len() == 2,
        "1..2" => args.len() == 1 || args.len() == 2,
        "1+" => !args.is_empty(),
        "2+" => args.len() >= 2,
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        Err(CalcError::WrongArity {
            name: name.to_string(),
            expected: expected.to_string(),
            got: args.len(),
        })
    }
}

fn integer_value(n: Number) -> Option<i128> {
    match n {
        Number::Rat(r) if r.denominator() == 1 => Some(r.numerator()),
        Number::Float(x) if x.is_finite() && x.fract() == 0.0 && x.abs() < 1e15 => Some(x as i128),
        _ => None,
    }
}

fn checked_float(x: f64) -> Result<Number, CalcError> {
    if x.is_finite() {
        Ok(Number::Float(x))
    } else {
        Err(CalcError::Domain(
            "function produced a non-finite value".into(),
        ))
    }
}

fn gcd_i128(mut a: i128, mut b: i128) -> i128 {
    a = a.checked_abs().unwrap_or(i128::MAX);
    b = b.checked_abs().unwrap_or(i128::MAX);
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

fn factorial_float(n: u64) -> Result<Number, CalcError> {
    if n > 170 {
        return Err(CalcError::Domain(
            "factorial is too large for a float".into(),
        ));
    }
    let mut acc = 1.0_f64;
    for k in 2..=n {
        acc *= k as f64;
    }
    checked_float(acc)
}

/// Evaluate a function call with already-evaluated arguments.
pub fn apply_function(name: &str, args: &[Number]) -> Result<Number, CalcError> {
    let one = |args: &[Number]| -> Result<Number, CalcError> {
        arity(name, args, "1")?;
        Ok(args[0])
    };
    match name {
        "sin" => checked_float(one(args)?.to_f64().sin()),
        "cos" => checked_float(one(args)?.to_f64().cos()),
        "tan" => checked_float(one(args)?.to_f64().tan()),
        "sec" => checked_float(1.0 / one(args)?.to_f64().cos()),
        "csc" => checked_float(1.0 / one(args)?.to_f64().sin()),
        "cot" => checked_float(1.0 / one(args)?.to_f64().tan()),
        "asin" | "arcsin" => {
            let x = one(args)?.to_f64();
            if !(-1.0..=1.0).contains(&x) {
                return Err(CalcError::Domain("asin argument must be in [-1, 1]".into()));
            }
            checked_float(x.asin())
        }
        "acos" | "arccos" => {
            let x = one(args)?.to_f64();
            if !(-1.0..=1.0).contains(&x) {
                return Err(CalcError::Domain("acos argument must be in [-1, 1]".into()));
            }
            checked_float(x.acos())
        }
        "atan" | "arctan" => checked_float(one(args)?.to_f64().atan()),
        "sinh" => checked_float(one(args)?.to_f64().sinh()),
        "cosh" => checked_float(one(args)?.to_f64().cosh()),
        "tanh" => checked_float(one(args)?.to_f64().tanh()),
        "asinh" => checked_float(one(args)?.to_f64().asinh()),
        "acosh" => {
            let x = one(args)?.to_f64();
            if x < 1.0 {
                return Err(CalcError::Domain("acosh argument must be >= 1".into()));
            }
            checked_float(x.acosh())
        }
        "atanh" => {
            let x = one(args)?.to_f64();
            if !(-1.0 < x && x < 1.0) {
                return Err(CalcError::Domain(
                    "atanh argument must be in (-1, 1)".into(),
                ));
            }
            checked_float(x.atanh())
        }
        "sqrt" => one(args)?.sqrt(),
        "cbrt" => checked_float(one(args)?.to_f64().cbrt()),
        "abs" => Ok(one(args)?.abs()),
        "ln" => {
            let x = one(args)?.to_f64();
            if x <= 0.0 {
                return Err(CalcError::Domain("ln argument must be positive".into()));
            }
            checked_float(x.ln())
        }
        "log" => {
            arity(name, args, "1..2")?;
            let x = args[0].to_f64();
            if x <= 0.0 {
                return Err(CalcError::Domain("log argument must be positive".into()));
            }
            if args.len() == 1 {
                checked_float(x.ln())
            } else {
                let base = args[1].to_f64();
                if base <= 0.0 || base == 1.0 {
                    return Err(CalcError::Domain(
                        "log base must be positive and not 1".into(),
                    ));
                }
                checked_float(x.ln() / base.ln())
            }
        }
        "log10" => {
            let x = one(args)?.to_f64();
            if x <= 0.0 {
                return Err(CalcError::Domain("log10 argument must be positive".into()));
            }
            checked_float(x.log10())
        }
        "log2" => {
            let x = one(args)?.to_f64();
            if x <= 0.0 {
                return Err(CalcError::Domain("log2 argument must be positive".into()));
            }
            checked_float(x.log2())
        }
        "exp" => {
            let x = one(args)?.to_f64();
            if x > 709.78 {
                return Err(CalcError::Domain("exp overflow".into()));
            }
            checked_float(x.exp())
        }
        "floor" => {
            let x = one(args)?;
            match x {
                Number::Rat(r) => Ok(Number::int(r.numerator().div_euclid(r.denominator()))),
                Number::Float(v) => Ok(Number::Float(v.floor())),
            }
        }
        "ceil" => {
            let x = one(args)?;
            match x {
                Number::Rat(r) => {
                    let n = r.numerator();
                    let d = r.denominator();
                    Ok(Number::int(-((-n).div_euclid(d))))
                }
                Number::Float(v) => Ok(Number::Float(v.ceil())),
            }
        }
        "round" => {
            let x = one(args)?;
            match x {
                Number::Rat(r) => {
                    let n = r.numerator();
                    let d = r.denominator();
                    let rounded = if n >= 0 {
                        (2 * n + d) / (2 * d)
                    } else {
                        -((2 * (-n) + d) / (2 * d))
                    };
                    Ok(Number::int(rounded))
                }
                Number::Float(v) => Ok(Number::Float(v.round())),
            }
        }
        "sign" => {
            let x = one(args)?;
            let sign = if x.to_f64() > 0.0 {
                1
            } else if x.to_f64() < 0.0 {
                -1
            } else {
                0
            };
            Ok(Number::int(sign))
        }
        "min" | "max" => {
            arity(name, args, "1+")?;
            let mut best = args[0];
            for &v in &args[1..] {
                let take = if name == "min" {
                    v.to_f64() < best.to_f64()
                } else {
                    v.to_f64() > best.to_f64()
                };
                if take {
                    best = v;
                }
            }
            Ok(best)
        }
        "gcd" | "lcm" => {
            arity(name, args, "2+")?;
            let mut ints = Vec::with_capacity(args.len());
            for a in args {
                let v = integer_value(*a)
                    .ok_or_else(|| CalcError::Domain(format!("{name} requires integers")))?;
                ints.push(
                    v.checked_abs()
                        .ok_or_else(|| CalcError::Domain("integer too large".into()))?,
                );
            }
            if name == "gcd" {
                let g = ints.into_iter().fold(0i128, gcd_i128);
                Ok(Number::int(g))
            } else {
                let mut l = 1i128;
                for v in ints {
                    if v == 0 {
                        return Ok(Number::int(0));
                    }
                    let g = gcd_i128(l, v);
                    l = l
                        .checked_div(g)
                        .and_then(|x| x.checked_mul(v))
                        .ok_or_else(|| CalcError::Domain("lcm overflow".into()))?;
                }
                Ok(Number::int(l))
            }
        }
        "factorial" => {
            arity(name, args, "1")?;
            let n = integer_value(args[0]).ok_or_else(|| {
                CalcError::Domain("factorial requires a non-negative integer".into())
            })?;
            if n < 0 {
                return Err(CalcError::Domain(
                    "factorial requires a non-negative integer".into(),
                ));
            }
            if n <= 33 {
                let mut acc: i128 = 1;
                for k in 2..=n {
                    acc = acc
                        .checked_mul(k)
                        .ok_or_else(|| CalcError::Domain("factorial overflow".into()))?;
                }
                Ok(Number::int(acc))
            } else {
                let n = u64::try_from(n)
                    .map_err(|_| CalcError::Domain("factorial is too large".into()))?;
                factorial_float(n)
            }
        }
        "binomial" => {
            arity(name, args, "2")?;
            let n = integer_value(args[0])
                .ok_or_else(|| CalcError::Domain("binomial requires integers".into()))?;
            let k = integer_value(args[1])
                .ok_or_else(|| CalcError::Domain("binomial requires integers".into()))?;
            if n < 0 || k < 0 {
                return Err(CalcError::Domain(
                    "binomial requires non-negative integers".into(),
                ));
            }
            if k > n {
                return Ok(Number::int(0));
            }
            let k = k.min(n - k);
            let k_u = u128::try_from(k).map_err(|_| CalcError::Domain("k too large".into()))?;
            let mut result: i128 = 1;
            let mut exact = true;
            for i in 1..=k_u {
                let factor = (n - k_u as i128 + i as i128) as i128;
                if let Some(v) = result.checked_mul(factor) {
                    result = v / (i as i128);
                } else {
                    exact = false;
                    break;
                }
            }
            if exact {
                Ok(Number::int(result))
            } else {
                // Floating fallback using the product formula.
                let mut acc = 1.0_f64;
                for i in 1..=k_u {
                    acc *= (n as f64 - k as f64 + i as f64) / i as f64;
                }
                checked_float(acc)
            }
        }
        "sum" | "mean" | "median" | "stdev" | "variance" => {
            arity(name, args, "1+")?;
            match name {
                "sum" => {
                    let mut acc = Number::int(0);
                    for a in args {
                        acc = acc.add(*a);
                    }
                    Ok(acc)
                }
                "mean" => {
                    let mut acc = Number::int(0);
                    for a in args {
                        acc = acc.add(*a);
                    }
                    acc.div(Number::int(args.len() as i128))
                }
                "median" => {
                    let mut sorted = args.to_vec();
                    sorted.sort_by(|a, b| {
                        a.to_f64()
                            .partial_cmp(&b.to_f64())
                            .unwrap_or(std::cmp::Ordering::Equal)
                    });
                    let n = sorted.len();
                    if n % 2 == 1 {
                        Ok(sorted[n / 2])
                    } else {
                        sorted[n / 2 - 1].add(sorted[n / 2]).div(Number::int(2))
                    }
                }
                "variance" | "stdev" => {
                    let n = args.len() as f64;
                    let mean = args.iter().map(|v| v.to_f64()).sum::<f64>() / n;
                    let variance = args
                        .iter()
                        .map(|v| {
                            let d = v.to_f64() - mean;
                            d * d
                        })
                        .sum::<f64>()
                        / n;
                    if name == "variance" {
                        checked_float(variance)
                    } else {
                        checked_float(variance.sqrt())
                    }
                }
                _ => unreachable!(),
            }
        }
        "fib" | "fibonacci" => {
            arity(name, args, "1")?;
            let n = integer_value(args[0]).ok_or_else(|| {
                CalcError::Domain("fibonacci requires a non-negative integer".into())
            })?;
            if n < 0 || n > 1000 {
                return Err(CalcError::Domain(
                    "fibonacci supports integers from 0 to 1000".into(),
                ));
            }
            if n <= 186 {
                let (mut a, mut b) = (0u128, 1u128);
                for _ in 0..n {
                    let next = a + b;
                    a = b;
                    b = next;
                }
                if a <= i128::MAX as u128 {
                    return Ok(Number::int(a as i128));
                }
            }
            // Binet's formula for larger indices.
            let phi = (1.0 + 5.0_f64.sqrt()) / 2.0;
            let psi = (1.0 - 5.0_f64.sqrt()) / 2.0;
            checked_float((phi.powi(n as i32) - psi.powi(n as i32)) / 5.0_f64.sqrt())
        }
        "rad" => {
            let x = one(args)?.to_f64();
            checked_float(x * std::f64::consts::PI / 180.0)
        }
        "deg" => {
            let x = one(args)?.to_f64();
            checked_float(x * 180.0 / std::f64::consts::PI)
        }
        "mod" => {
            arity(name, args, "2")?;
            let a = args[0];
            let b = args[1];
            if b.is_zero() {
                return Err(CalcError::DivisionByZero);
            }
            if let (Some(ai), Some(bi)) = (integer_value(a), integer_value(b)) {
                Ok(Number::int(ai.rem_euclid(bi)))
            } else {
                let (af, bf) = (a.to_f64(), b.to_f64());
                checked_float(af - (af / bf).floor() * bf)
            }
        }
        other => Err(CalcError::UnknownFunction(other.to_string())),
    }
}

/// Exact square root helper exposed for tests and calculus.
pub fn perfect_square_root(n: i128) -> Option<i128> {
    if n < 0 {
        return None;
    }
    let s = isqrt_u128(n as u128);
    if s * s == n as u128 {
        Some(s as i128)
    } else {
        None
    }
}

/// Create an exact rational Number when possible.
pub fn rat(num: i128, den: i128) -> Number {
    Number::Rat(Rational::new(num, den).expect("non-zero denominator"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_expression;

    fn eval_str(s: &str) -> Number {
        eval(&parse_expression(s).unwrap(), &Context::new()).unwrap()
    }

    #[test]
    fn arithmetic_functions() {
        assert_eq!(eval_str("sqrt(9/4)"), rat(3, 2));
        assert_eq!(eval_str("factorial(10)"), Number::int(3_628_800));
        assert_eq!(eval_str("binomial(10, 3)"), Number::int(120));
        assert_eq!(eval_str("gcd(12, 18)"), Number::int(6));
        assert_eq!(eval_str("lcm(4, 6)"), Number::int(12));
        assert_eq!(eval_str("mod(17, 5)"), Number::int(2));
        assert_eq!(eval_str("mod(-1, 5)"), Number::int(4));
        assert_eq!(eval_str("mean(1, 2, 3, 4)"), rat(5, 2));
        assert_eq!(eval_str("median(1, 2, 3, 100)"), rat(5, 2));
        assert_eq!(eval_str("sum(1/2, 1/3)"), rat(5, 6));
        assert_eq!(eval_str("fib(10)"), Number::int(55));
    }

    #[test]
    fn trig_and_logs() {
        assert!((eval_str("sin(pi/2)").to_f64() - 1.0).abs() < 1e-12);
        assert!((eval_str("cos(0)").to_f64() - 1.0).abs() < 1e-12);
        assert!((eval_str("log(8, 2)").to_f64() - 3.0).abs() < 1e-12);
        assert!((eval_str("ln(e)").to_f64() - 1.0).abs() < 1e-12);
        assert!((eval_str("deg(pi)").to_f64() - 180.0).abs() < 1e-12);
        assert!((eval_str("rad(180)").to_f64() - std::f64::consts::PI).abs() < 1e-12);
        assert!(eval(&parse_expression("ln(-1)").unwrap(), &Context::new()).is_err());
    }

    #[test]
    fn domain_errors() {
        assert!(eval(&parse_expression("ln(-1)").unwrap(), &Context::new()).is_err());
        assert!(eval(&parse_expression("sqrt(-1)").unwrap(), &Context::new()).is_err());
        assert!(eval(&parse_expression("1/0").unwrap(), &Context::new()).is_err());
        assert!(eval(&parse_expression("sin(1, 2)").unwrap(), &Context::new()).is_err());
        assert!(eval(&parse_expression("y + 1").unwrap(), &Context::new()).is_err());
    }

    #[test]
    fn variables_and_constants() {
        let ctx = Context::new().with_var("x", Number::int(5));
        let v = eval(&parse_expression("2x + pi - pi").unwrap(), &ctx).unwrap();
        assert!((v.to_f64() - 10.0).abs() < 1e-12);
    }
}
