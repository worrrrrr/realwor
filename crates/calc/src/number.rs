//! Exact rational arithmetic with an automatic floating-point fallback.

use crate::CalcError;
use std::fmt;

fn gcd_u128(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

/// Integer square root of an unsigned 128-bit integer (floor).
pub fn isqrt_u128(n: u128) -> u128 {
    if n < 2 {
        return n;
    }
    // Newton iteration starting from a power-of-two upper bound.
    let bits = 128 - n.leading_zeros();
    let mut x = 1u128 << ((bits + 1) / 2);
    loop {
        let y = (x + n / x) / 2;
        if y >= x {
            return x;
        }
        x = y;
    }
}

/// A reduced fraction `num / den` with `den > 0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rational {
    num: i128,
    den: i128,
}

impl Rational {
    pub fn new(num: i128, den: i128) -> Option<Self> {
        if den == 0 {
            return None;
        }
        if num == 0 {
            return Some(Self { num: 0, den: 1 });
        }
        let negative = (num < 0) ^ (den < 0);
        let n_abs = num.unsigned_abs();
        let d_abs = den.unsigned_abs();
        let g = gcd_u128(n_abs, d_abs).max(1);
        let n_reduced = n_abs / g;
        let d_reduced = d_abs / g;
        if n_reduced > i128::MAX as u128 || d_reduced > i128::MAX as u128 {
            return None;
        }
        let num = if negative {
            -(n_reduced as i128)
        } else {
            n_reduced as i128
        };
        Some(Self {
            num,
            den: d_reduced as i128,
        })
    }

    pub fn integer(n: i128) -> Self {
        Self { num: n, den: 1 }
    }

    pub fn numerator(self) -> i128 {
        self.num
    }

    pub fn denominator(self) -> i128 {
        self.den
    }

    pub fn is_zero(self) -> bool {
        self.num == 0
    }

    pub fn is_one(self) -> bool {
        self.num == 1 && self.den == 1
    }

    pub fn is_integer(self) -> bool {
        self.den == 1
    }

    pub fn to_f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }

    pub fn neg(self) -> Option<Self> {
        Some(Self {
            num: self.num.checked_neg()?,
            den: self.den,
        })
    }

    pub fn abs(self) -> Option<Self> {
        if self.num == i128::MIN {
            None
        } else {
            Some(Self {
                num: self.num.abs(),
                den: self.den,
            })
        }
    }

    pub fn add(self, other: Self) -> Option<Self> {
        let left = self.num.checked_mul(other.den)?;
        let right = other.num.checked_mul(self.den)?;
        let num = left.checked_add(right)?;
        let den = self.den.checked_mul(other.den)?;
        Self::new(num, den)
    }

    pub fn sub(self, other: Self) -> Option<Self> {
        let left = self.num.checked_mul(other.den)?;
        let right = other.num.checked_mul(self.den)?;
        let num = left.checked_sub(right)?;
        let den = self.den.checked_mul(other.den)?;
        Self::new(num, den)
    }

    pub fn mul(self, other: Self) -> Option<Self> {
        // Cross-reduce first to limit overflow.
        let g1 = gcd_u128(self.num.unsigned_abs(), other.den.unsigned_abs()).max(1);
        let g2 = gcd_u128(other.num.unsigned_abs(), self.den.unsigned_abs()).max(1);
        let n1 = (self.num.unsigned_abs() / g1) as i128 * self.num.signum();
        let d2 = (other.den.unsigned_abs() / g1) as i128;
        let n2 = (other.num.unsigned_abs() / g2) as i128 * other.num.signum();
        let d1 = (self.den.unsigned_abs() / g2) as i128;
        let num = n1.checked_mul(n2)?;
        let den = d1.checked_mul(d2)?;
        Self::new(num, den)
    }

    pub fn div(self, other: Self) -> Option<Self> {
        if other.num == 0 {
            return None;
        }
        self.mul(Self {
            num: other.den * other.num.signum(),
            den: other.num.abs(),
        })
    }

    pub fn pow_i32(self, exponent: i32) -> Option<Self> {
        if exponent == 0 {
            return Some(Self::integer(1));
        }
        if exponent < 0 {
            if self.num == 0 {
                return None;
            }
            let inv = Self {
                num: self.den * self.num.signum(),
                den: self.num.abs(),
            };
            return inv.pow_unsigned(exponent.unsigned_abs());
        }
        self.pow_unsigned(exponent as u32)
    }

    fn pow_unsigned(self, mut exponent: u32) -> Option<Self> {
        let mut base = self;
        let mut acc = Self::integer(1);
        while exponent > 0 {
            if exponent & 1 == 1 {
                acc = acc.mul(base)?;
            }
            exponent >>= 1;
            if exponent > 0 {
                base = base.mul(base)?;
            }
        }
        Some(acc)
    }

    /// Exact square root if numerator and denominator are perfect squares.
    pub fn sqrt_exact(self) -> Option<Self> {
        if self.num < 0 {
            return None;
        }
        let n = self.num.unsigned_abs();
        let d = self.den.unsigned_abs();
        let sn = isqrt_u128(n);
        let sd = isqrt_u128(d);
        if sn * sn == n && sd * sd == d {
            Self::new(sn as i128, sd as i128)
        } else {
            None
        }
    }
}

impl fmt::Display for Rational {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.den == 1 {
            write!(f, "{}", self.num)
        } else {
            write!(f, "{}/{}", self.num, self.den)
        }
    }
}

/// A real number that is exact (rational) when possible.
#[derive(Clone, Copy, Debug)]
pub enum Number {
    Rat(Rational),
    Float(f64),
}

impl PartialEq for Number {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Number::Rat(a), Number::Rat(b)) => a == b,
            (Number::Float(a), Number::Float(b)) => a == b,
            _ => self.to_f64() == other.to_f64(),
        }
    }
}

impl Number {
    pub fn int(n: i128) -> Self {
        Number::Rat(Rational::integer(n))
    }

    pub fn rational(num: i128, den: i128) -> Result<Self, CalcError> {
        Rational::new(num, den)
            .map(Number::Rat)
            .ok_or(CalcError::DivisionByZero)
    }

    pub fn float(x: f64) -> Self {
        Number::Float(x)
    }

    pub fn is_exact(self) -> bool {
        matches!(self, Number::Rat(_))
    }

    pub fn as_rational(self) -> Option<Rational> {
        match self {
            Number::Rat(r) => Some(r),
            Number::Float(_) => None,
        }
    }

    pub fn to_f64(self) -> f64 {
        match self {
            Number::Rat(r) => r.to_f64(),
            Number::Float(x) => x,
        }
    }

    pub fn as_i128(self) -> Option<i128> {
        match self {
            Number::Rat(r) if r.den == 1 => Some(r.num),
            _ => None,
        }
    }

    pub fn is_zero(self) -> bool {
        match self {
            Number::Rat(r) => r.num == 0,
            Number::Float(x) => x == 0.0,
        }
    }

    pub fn is_one(self) -> bool {
        match self {
            Number::Rat(r) => r.is_one(),
            Number::Float(x) => x == 1.0,
        }
    }

    pub fn is_negative(self) -> bool {
        match self {
            Number::Rat(r) => r.num < 0,
            Number::Float(x) => x < 0.0,
        }
    }

    pub fn neg(self) -> Self {
        match self {
            Number::Rat(r) => r
                .neg()
                .map(Number::Rat)
                .unwrap_or_else(|| Number::Float(-r.to_f64())),
            Number::Float(x) => Number::Float(-x),
        }
    }

    pub fn abs(self) -> Self {
        match self {
            Number::Rat(r) => r
                .abs()
                .map(Number::Rat)
                .unwrap_or_else(|| Number::Float(r.to_f64().abs())),
            Number::Float(x) => Number::Float(x.abs()),
        }
    }

    pub fn add(self, other: Self) -> Self {
        match (self, other) {
            (Number::Rat(a), Number::Rat(b)) => match a.add(b) {
                Some(r) => Number::Rat(r),
                None => Number::Float(a.to_f64() + b.to_f64()),
            },
            _ => Number::Float(self.to_f64() + other.to_f64()),
        }
    }

    pub fn sub(self, other: Self) -> Self {
        match (self, other) {
            (Number::Rat(a), Number::Rat(b)) => match a.sub(b) {
                Some(r) => Number::Rat(r),
                None => Number::Float(a.to_f64() - b.to_f64()),
            },
            _ => Number::Float(self.to_f64() - other.to_f64()),
        }
    }

    pub fn mul(self, other: Self) -> Self {
        match (self, other) {
            (Number::Rat(a), Number::Rat(b)) => match a.mul(b) {
                Some(r) => Number::Rat(r),
                None => Number::Float(a.to_f64() * b.to_f64()),
            },
            _ => Number::Float(self.to_f64() * other.to_f64()),
        }
    }

    pub fn div(self, other: Self) -> Result<Self, CalcError> {
        if other.is_zero() {
            return Err(CalcError::DivisionByZero);
        }
        match (self, other) {
            (Number::Rat(a), Number::Rat(b)) => match a.div(b) {
                Some(r) => Ok(Number::Rat(r)),
                None => Ok(Number::Float(a.to_f64() / b.to_f64())),
            },
            _ => {
                let v = self.to_f64() / other.to_f64();
                if v.is_finite() {
                    Ok(Number::Float(v))
                } else {
                    Err(CalcError::Domain(
                        "division produced a non-finite value".into(),
                    ))
                }
            }
        }
    }

    pub fn pow(self, exponent: Self) -> Result<Self, CalcError> {
        let base_f = self.to_f64();
        if let Some(e) = exponent.as_i128() {
            if e == 0 {
                return Ok(Number::int(1));
            }
            if let Number::Rat(b) = self {
                if let Ok(exp) = i32::try_from(e) {
                    if e < 0 && b.is_zero() {
                        return Err(CalcError::DivisionByZero);
                    }
                    if let Some(r) = b.pow_i32(exp) {
                        return Ok(Number::Rat(r));
                    }
                }
            }
            if base_f == 0.0 && e < 0 {
                return Err(CalcError::DivisionByZero);
            }
            if let Ok(exp) = i32::try_from(e) {
                let v = base_f.powi(exp);
                if v.is_finite() {
                    return Ok(Number::Float(v));
                }
                if base_f == 0.0 && e > 0 {
                    return Ok(Number::int(0));
                }
                return Err(CalcError::Domain("power overflow".into()));
            }
        }
        let e = exponent.to_f64();
        if base_f == 0.0 && e < 0.0 {
            return Err(CalcError::DivisionByZero);
        }
        if base_f < 0.0 && e.fract() != 0.0 {
            return Err(CalcError::Domain(
                "non-integer power of a negative number is not real".into(),
            ));
        }
        let v = base_f.powf(e);
        if !v.is_finite() {
            return Err(CalcError::Domain(
                "power produced a non-finite value".into(),
            ));
        }
        Ok(Number::Float(v))
    }

    /// Real square root, preserving exactness for perfect-square fractions.
    pub fn sqrt(self) -> Result<Self, CalcError> {
        let f = self.to_f64();
        if f < 0.0 {
            return Err(CalcError::Domain(
                "square root of a negative number is not real".into(),
            ));
        }
        if let Number::Rat(r) = self {
            if let Some(exact) = r.sqrt_exact() {
                return Ok(Number::Rat(exact));
            }
        }
        Ok(Number::Float(f.sqrt()))
    }

    /// Parse a numeric literal, preserving decimal fractions exactly.
    pub fn parse_literal(s: &str) -> Option<Self> {
        let s = s.trim();
        if s.is_empty() {
            return None;
        }
        if let Some(rat) = parse_decimal_rational(s) {
            return Some(Number::Rat(rat));
        }
        s.parse::<f64>().ok().map(Number::Float)
    }

    /// Exact display: integers and fractions as such, floats rounded cleanly.
    pub fn format_exact(self) -> String {
        match self {
            Number::Rat(r) => r.to_string(),
            Number::Float(x) => format_float(x),
        }
    }

    /// Decimal approximation for display.
    pub fn format_decimal(self) -> String {
        match self {
            Number::Rat(r) => format_float(r.to_f64()),
            Number::Float(x) => format_float(x),
        }
    }

    /// Main answer lines: exact form, plus a decimal approximation when the
    /// exact form is a non-integer fraction.
    pub fn answer_lines(self) -> Vec<String> {
        match self {
            Number::Rat(r) if r.den != 1 => match terminating_decimal(r) {
                Some(decimal) => vec![decimal],
                None => vec![r.to_string(), format!("≈ {}", format_float(r.to_f64()))],
            },
            other => vec![other.format_exact()],
        }
    }
}

/// Exact decimal string for fractions whose denominator has only factors 2
/// and 5 (and at most 18 decimal places); `None` otherwise.
fn terminating_decimal(r: Rational) -> Option<String> {
    if r.den == 1 {
        return Some(r.num.to_string());
    }
    let mut d = r.den;
    let mut twos = 0u32;
    let mut fives = 0u32;
    while d % 2 == 0 {
        d /= 2;
        twos += 1;
    }
    while d % 5 == 0 {
        d /= 5;
        fives += 1;
    }
    if d != 1 {
        return None;
    }
    let places = twos.max(fives);
    if places > 18 {
        return None;
    }
    let scale = 10u128.checked_pow(places)?;
    let scaled = (r.num.unsigned_abs()).checked_mul(scale)? / (r.den as u128);
    let integer = scaled / scale;
    let fraction = scaled % scale;
    let sign = if r.num < 0 { "-" } else { "" };
    if places == 0 {
        Some(format!("{sign}{integer}"))
    } else {
        let frac = format!("{:0width$}", fraction, width = places as usize);
        Some(format!("{sign}{integer}.{}", frac.trim_end_matches('0')))
    }
}

fn parse_decimal_rational(s: &str) -> Option<Rational> {
    let (mantissa, exp) = match s.find(['e', 'E']) {
        Some(i) => {
            let exp: i32 = s[i + 1..].parse().ok()?;
            (&s[..i], exp)
        }
        None => (s, 0),
    };
    let (negative, mantissa) = match mantissa.as_bytes().first()? {
        b'-' => (true, &mantissa[1..]),
        b'+' => (false, &mantissa[1..]),
        _ => (false, mantissa),
    };
    let mut digits = String::new();
    let mut frac_digits: i32 = 0;
    let mut seen_dot = false;
    for c in mantissa.chars() {
        if c == '.' {
            if seen_dot {
                return None;
            }
            seen_dot = true;
        } else if c.is_ascii_digit() {
            digits.push(c);
            if seen_dot {
                frac_digits += 1;
            }
        } else {
            return None;
        }
    }
    if digits.is_empty() {
        return None;
    }
    let mut numerator: i128 = digits.parse().ok()?;
    if negative {
        numerator = -numerator;
    }
    let scale = exp - frac_digits;
    if scale >= 0 {
        if scale > 38 {
            return None;
        }
        let factor = 10i128.checked_pow(scale as u32)?;
        Rational::new(numerator.checked_mul(factor)?, 1)
    } else {
        let neg_scale = (-scale) as u32;
        if neg_scale > 38 {
            return None;
        }
        let factor = 10i128.checked_pow(neg_scale)?;
        Rational::new(numerator, factor)
    }
}

/// Format a float for a human reader: integers without a decimal part, finite
/// decimals trimmed, scientific notation for extreme magnitudes.
pub fn format_float(x: f64) -> String {
    if x.is_nan() || x.is_infinite() {
        return if x.is_nan() {
            "undefined".into()
        } else if x > 0.0 {
            "∞".into()
        } else {
            "-∞".into()
        };
    }
    if x == 0.0 {
        return "0".into();
    }
    let ax = x.abs();
    let rounded = x.round();
    if ax >= 1e-9 && (x - rounded).abs() <= 1e-10 * ax.max(1.0) && rounded.abs() < 1e15 {
        return format!("{}", rounded as i64);
    }
    if ax >= 1e12 || ax < 1e-9 {
        let s = format!("{:.10e}", x);
        // Trim trailing zeros in the mantissa and a redundant plus sign.
        let (mant, exp) = s.split_once('e').unwrap_or((&s, "0"));
        let mant = if mant.contains('.') {
            mant.trim_end_matches('0').trim_end_matches('.')
        } else {
            mant
        };
        let exp_num: i32 = exp.parse().unwrap_or(0);
        return format!("{}e{}", mant, exp_num);
    }
    let s = format!("{:.12}", x);
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    if trimmed == "-0" {
        "0".into()
    } else {
        trimmed.to_string()
    }
}

impl fmt::Display for Number {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.format_exact())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rational_arithmetic() {
        let a = Rational::new(1, 3).unwrap();
        let b = Rational::new(1, 4).unwrap();
        assert_eq!(a.add(b).unwrap(), Rational::new(7, 12).unwrap());
        assert_eq!(a.sub(b).unwrap(), Rational::new(1, 12).unwrap());
        assert_eq!(a.mul(b).unwrap(), Rational::new(1, 12).unwrap());
        assert_eq!(a.div(b).unwrap(), Rational::new(4, 3).unwrap());
        assert_eq!(Rational::new(2, -4).unwrap(), Rational::new(-1, 2).unwrap());
        assert!(Rational::new(1, 0).is_none());
    }

    #[test]
    fn exact_decimals() {
        let a = Number::parse_literal("0.1").unwrap();
        let b = Number::parse_literal("0.2").unwrap();
        assert_eq!(
            a.add(b).as_rational().unwrap(),
            Rational::new(3, 10).unwrap()
        );
        assert_eq!(
            Number::parse_literal("1.5e-3")
                .unwrap()
                .as_rational()
                .unwrap(),
            Rational::new(3, 2000).unwrap()
        );
        assert_eq!(
            Number::parse_literal("5.").unwrap().as_rational().unwrap(),
            Rational::integer(5)
        );
        assert_eq!(
            Number::parse_literal(".5").unwrap().as_rational().unwrap(),
            Rational::new(1, 2).unwrap()
        );
    }

    #[test]
    fn rational_powers_and_sqrt() {
        let two = Number::int(2);
        assert_eq!(two.pow(Number::int(10)).unwrap(), Number::int(1024));
        assert_eq!(
            Number::rational(1, 2)
                .unwrap()
                .pow(Number::int(-3))
                .unwrap(),
            Number::int(8)
        );
        assert_eq!(Number::int(9).sqrt().unwrap(), Number::int(3));
        assert_eq!(
            Number::rational(9, 16).unwrap().sqrt().unwrap(),
            Number::rational(3, 4).unwrap()
        );
        assert!(Number::int(-1).sqrt().is_err());
        assert!(Number::int(0).pow(Number::int(-1)).is_err());
    }

    #[test]
    fn formatting_and_answer_lines() {
        let r = Number::rational(7, 12).unwrap();
        assert_eq!(
            r.answer_lines(),
            vec!["7/12".to_string(), "≈ 0.583333333333".to_string()]
        );
        assert_eq!(Number::int(5).answer_lines(), vec!["5".to_string()]);
        assert_eq!(format_float(0.5), "0.5");
        assert_eq!(format_float(0.49999999999999994), "0.5");
        assert_eq!(format_float(-0.0), "0");
        assert_eq!(format_float(1e-12), "1e-12");
        assert_eq!(Number::float(2.0).format_exact(), "2");
        assert_eq!(
            Number::rational(1, 2).unwrap().answer_lines(),
            vec!["0.5".to_string()]
        );
        assert_eq!(
            Number::rational(1, 8192).unwrap().answer_lines(),
            vec!["0.0001220703125".to_string()]
        );
        assert_eq!(
            Number::rational(3, 2).unwrap().answer_lines(),
            vec!["1.5".to_string()]
        );
    }
}
