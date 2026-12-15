//! Polynomial equation solving, rational factorization and numeric complex
//! root finding (Durand–Kerner).

use crate::expr::Expr;
use crate::number::{format_float, isqrt_u128, Number, Rational};
use crate::polynomial::{divide_by_linear_asc, trim_coeffs, Polynomial};
use crate::{CalcError, Result};

/// A single root of a polynomial equation.
#[derive(Debug, Clone, PartialEq)]
pub enum Root {
    /// Exact rational root.
    Exact(Number),
    /// Real root given as a decimal.
    Real(f64),
    /// Complex root `re ± im·i`.
    Complex { re: f64, im: f64 },
}

impl Root {
    pub fn format(&self) -> String {
        match self {
            Root::Exact(n) => n.format_exact(),
            Root::Real(x) => format_float(*x),
            Root::Complex { re, im } => format_complex(*re, *im),
        }
    }

    pub fn is_complex(&self) -> bool {
        matches!(self, Root::Complex { .. })
    }

    pub fn real_part(&self) -> f64 {
        match self {
            Root::Exact(n) => n.to_f64(),
            Root::Real(x) => *x,
            Root::Complex { re, .. } => *re,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SolvedRoot {
    pub root: Root,
    pub multiplicity: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SolveStatus {
    Roots,
    AllRealNumbers,
    NoSolution,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SolveResult {
    pub variable: String,
    pub degree: usize,
    pub status: SolveStatus,
    pub roots: Vec<SolvedRoot>,
    /// Ascending coefficients of the original polynomial P(variable).
    pub coefficients: Vec<Number>,
    pub steps: Vec<String>,
    pub notes: Vec<String>,
}

/// Format a complex number for display, including `i`, `-i` shortcuts.
pub fn format_complex(re: f64, im: f64) -> String {
    let scale = re.abs().max(im.abs()).max(1.0);
    let re = if re.abs() <= 1e-10 * scale { 0.0 } else { re };
    let im = if im.abs() <= 1e-10 * scale { 0.0 } else { im };
    if im == 0.0 {
        return format_float(re);
    }
    let im_abs = format_float(im.abs());
    let im_part = if (im.abs() - 1.0).abs() < 1e-9 {
        "i".to_string()
    } else {
        format!("{im_abs}i")
    };
    if re == 0.0 {
        if im < 0.0 {
            format!("-{im_part}")
        } else {
            im_part
        }
    } else {
        let sign = if im < 0.0 { " - " } else { " + " };
        format!("{}{}{}", format_float(re), sign, im_part)
    }
}

fn gcd_u128(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

fn lcm_i128(a: i128, b: i128) -> Option<i128> {
    if a == 0 || b == 0 {
        return Some(0);
    }
    let g = gcd_u128(a.unsigned_abs(), b.unsigned_abs()) as i128;
    a.checked_div(g)?.checked_mul(b)?.checked_abs()
}

fn divisors(n: u128) -> Vec<u128> {
    if n == 0 {
        return Vec::new();
    }
    let root = isqrt_u128(n);
    let mut out = Vec::new();
    for d in 1..=root {
        if n % d == 0 {
            out.push(d);
            if d != n / d {
                out.push(n / d);
            }
        }
    }
    out
}

#[derive(Debug, Clone, Copy)]
enum RationalSearch {
    Found(Rational),
    NoneFound,
    Skipped,
}

fn rational_eval_is_zero(coeffs: &[Rational], x: Rational) -> Option<bool> {
    let mut acc = Rational::integer(0);
    for c in coeffs.iter().rev() {
        acc = acc.mul(x)?.add(*c)?;
    }
    Some(acc.is_zero())
}

/// Find one rational root of a polynomial with rational coefficients using the
/// Rational Root Theorem. Returns `Skipped` when coefficients are too large.
fn find_one_rational_root(coeffs: &[Number]) -> RationalSearch {
    let mut rats = Vec::with_capacity(coeffs.len());
    for c in coeffs {
        match c.as_rational() {
            Some(r) => rats.push(r),
            None => return RationalSearch::Skipped,
        }
    }
    if rats.len() <= 1 {
        return RationalSearch::NoneFound;
    }
    if rats[0].is_zero() {
        return RationalSearch::Found(Rational::integer(0));
    }
    let mut l = 1i128;
    for r in &rats {
        l = match lcm_i128(l, r.denominator()) {
            Some(v) => v,
            None => return RationalSearch::Skipped,
        };
    }
    let mut ints = Vec::with_capacity(rats.len());
    for r in &rats {
        let scale = match l.checked_div(r.denominator()) {
            Some(v) => v,
            None => return RationalSearch::Skipped,
        };
        match r.numerator().checked_mul(scale) {
            Some(v) => ints.push(v),
            None => return RationalSearch::Skipped,
        }
    }
    let g = ints
        .iter()
        .fold(0u128, |acc, v| gcd_u128(acc, v.unsigned_abs()));
    let g = if g == 0 { 1 } else { g };
    for v in &mut ints {
        *v /= g as i128;
    }
    let a0 = ints[0].unsigned_abs();
    let an = ints[ints.len() - 1].unsigned_abs();
    // Divisor enumeration is bounded so that pathological inputs cannot hang.
    const LIMIT: u128 = 1_000_000_000_000;
    if a0 > LIMIT || an > LIMIT {
        return RationalSearch::Skipped;
    }
    let ps = divisors(a0);
    let qs = divisors(an);
    for p in ps {
        for &q in &qs {
            if gcd_u128(p, q) != 1 {
                continue;
            }
            for sign in [1i128, -1i128] {
                let candidate = match Rational::new(sign * p as i128, q as i128) {
                    Some(r) => r,
                    None => continue,
                };
                match rational_eval_is_zero(&rats, candidate) {
                    Some(true) => return RationalSearch::Found(candidate),
                    Some(false) => {}
                    None => return RationalSearch::Skipped,
                }
            }
        }
    }
    RationalSearch::NoneFound
}

fn add_exact_root(roots: &mut Vec<SolvedRoot>, value: Number) {
    if let Some(entry) = roots
        .iter_mut()
        .find(|e| matches!(e.root, Root::Exact(n) if n == value))
    {
        entry.multiplicity += 1;
    } else {
        roots.push(SolvedRoot {
            root: Root::Exact(value),
            multiplicity: 1,
        });
    }
}

fn add_approximate_root(roots: &mut Vec<SolvedRoot>, root: Root) {
    let tol = 1e-6;
    let close = |a: f64, b: f64| (a - b).abs() <= tol * a.abs().max(b.abs()).max(1.0);
    for entry in roots.iter_mut() {
        let matches = match (&entry.root, &root) {
            (Root::Real(a), Root::Real(b)) => close(*a, *b),
            (Root::Complex { re: a, im: b }, Root::Complex { re: c, im: d }) => {
                close(*a, *c) && close(*b, *d)
            }
            _ => false,
        };
        if matches {
            entry.multiplicity += 1;
            return;
        }
    }
    roots.push(SolvedRoot {
        root,
        multiplicity: 1,
    });
}

#[derive(Clone, Copy, Debug)]
struct Complex {
    re: f64,
    im: f64,
}

impl Complex {
    fn new(re: f64, im: f64) -> Self {
        Self { re, im }
    }
    fn add(self, o: Self) -> Self {
        Self::new(self.re + o.re, self.im + o.im)
    }
    fn sub(self, o: Self) -> Self {
        Self::new(self.re - o.re, self.im - o.im)
    }
    fn mul(self, o: Self) -> Self {
        Self::new(
            self.re * o.re - self.im * o.im,
            self.re * o.im + self.im * o.re,
        )
    }
    fn div(self, o: Self) -> Self {
        let den = o.re * o.re + o.im * o.im;
        Self::new(
            (self.re * o.re + self.im * o.im) / den,
            (self.im * o.re - self.re * o.im) / den,
        )
    }
    fn abs(self) -> f64 {
        self.re.hypot(self.im)
    }
}

fn eval_complex_monic(coeffs: &[f64], z: Complex) -> Complex {
    // coeffs are ascending and monic (leading coefficient 1).
    let mut acc = Complex::new(1.0, 0.0);
    for c in coeffs.iter().rev().skip(1) {
        acc = acc.mul(z).add(Complex::new(*c, 0.0));
    }
    acc
}

/// Durand–Kerner root finding for a polynomial with numeric coefficients
/// (ascending). Returns approximations, including complex conjugate pairs.
fn durand_kerner(coeffs: &[Number]) -> Vec<Root> {
    let mut a: Vec<f64> = coeffs.iter().map(|c| c.to_f64()).collect();
    trim_coeffs_f64(&mut a);
    let n = a.len().saturating_sub(1);
    if n == 0 {
        return Vec::new();
    }
    let lead = a[n];
    for c in &mut a {
        *c /= lead;
    }
    // Classic initial guesses (0.4 + 0.9i)^k, k = 0..n.
    let seed = Complex::new(0.4, 0.9);
    let mut z = Vec::with_capacity(n);
    let mut cur = Complex::new(1.0, 0.0);
    for _ in 0..n {
        z.push(cur);
        cur = cur.mul(seed);
    }
    for _ in 0..5000 {
        let mut max_delta = 0.0f64;
        for k in 0..n {
            let num = eval_complex_monic(&a, z[k]);
            let mut den = Complex::new(1.0, 0.0);
            for j in 0..n {
                if j != k {
                    den = den.mul(z[k].sub(z[j]));
                }
            }
            if den.abs() < 1e-300 {
                continue;
            }
            let delta = num.div(den);
            z[k] = z[k].sub(delta);
            max_delta = max_delta.max(delta.abs());
        }
        if max_delta < 1e-13 {
            break;
        }
    }
    z.into_iter()
        .map(|c| {
            let scale = c.re.abs().max(c.im.abs()).max(1.0);
            if c.im.abs() <= 1e-7 * scale {
                Root::Real(c.re)
            } else {
                Root::Complex { re: c.re, im: c.im }
            }
        })
        .collect()
}

fn trim_coeffs_f64(a: &mut Vec<f64>) {
    while a.len() > 1 && a.last().is_some_and(|v| v.abs() < 1e-14) {
        a.pop();
    }
}

fn sort_roots(roots: &mut [SolvedRoot]) {
    roots.sort_by(|a, b| {
        let (ar, ai) = match &a.root {
            Root::Exact(n) => (n.to_f64(), 0.0),
            Root::Real(x) => (*x, 0.0),
            Root::Complex { re, im } => (*re, *im),
        };
        let (br, bi) = match &b.root {
            Root::Exact(n) => (n.to_f64(), 0.0),
            Root::Real(x) => (*x, 0.0),
            Root::Complex { re, im } => (*re, *im),
        };
        let ac = a.root.is_complex() as u8;
        let bc = b.root.is_complex() as u8;
        ac.cmp(&bc)
            .then(ar.partial_cmp(&br).unwrap_or(std::cmp::Ordering::Equal))
            .then_with(|| {
                // For conjugate pairs, display the positive imaginary part first.
                bi.partial_cmp(&ai).unwrap_or(std::cmp::Ordering::Equal)
            })
    });
}

/// Solve `expr = 0` for `variable`. The expression must be a polynomial in
/// that variable.
pub fn solve_polynomial_equation(expr: &Expr, variable: &str) -> Result<SolveResult> {
    let poly = Polynomial::from_expr(expr).ok_or_else(|| {
        CalcError::Unsupported(
            "only polynomial equations are supported by the symbolic solver".into(),
        )
    })?;
    let vars: Vec<String> = poly.variables().into_iter().collect();
    if vars.iter().any(|v| v != variable) {
        return Err(CalcError::Unsupported(format!(
            "the equation involves more than one variable ({}); solve for a single variable",
            vars.join(", ")
        )));
    }
    let mut coeffs = poly
        .univariate_coeffs(variable)
        .ok_or_else(|| CalcError::Unsupported("could not read polynomial coefficients".into()))?;
    trim_coeffs(&mut coeffs);

    // Zero polynomial vs non-zero constant.
    if coeffs.len() == 1 {
        let c = coeffs[0];
        if c.is_zero() {
            return Ok(SolveResult {
                variable: variable.to_string(),
                degree: 0,
                status: SolveStatus::AllRealNumbers,
                roots: Vec::new(),
                coefficients: coeffs,
                steps: vec![
                    "The equation reduces to 0 = 0, which is true for every real value of the variable."
                        .to_string(),
                ],
                notes: Vec::new(),
            });
        }
        return Ok(SolveResult {
            variable: variable.to_string(),
            degree: 0,
            status: SolveStatus::NoSolution,
            roots: Vec::new(),
            coefficients: coeffs,
            steps: vec![
                "The equation reduces to a non-zero constant equal to zero, which is impossible."
                    .to_string(),
            ],
            notes: Vec::new(),
        });
    }

    let degree = coeffs.len() - 1;
    let normalized = Polynomial::from_univariate(variable, &coeffs).to_expr();
    let mut steps = vec![
        format!(
            "Rewrite the equation as {normalized} = 0 and read off the polynomial in {variable}."
        ),
        format!("Polynomial degree: {degree}."),
    ];
    let mut notes: Vec<String> = Vec::new();
    let mut roots: Vec<SolvedRoot> = Vec::new();
    let mut work = coeffs.clone();
    let mut rational_found: Vec<String> = Vec::new();
    let mut rational_skipped = false;

    if work.iter().all(|c| c.is_exact()) {
        loop {
            if work.len() <= 1 {
                break;
            }
            match find_one_rational_root(&work) {
                RationalSearch::Found(r) => {
                    let value = Number::Rat(r);
                    rational_found.push(r.to_string());
                    add_exact_root(&mut roots, value);
                    match divide_by_linear_asc(&work, value) {
                        Some((q, _)) => {
                            work = q;
                            trim_coeffs(&mut work);
                        }
                        None => break,
                    }
                }
                RationalSearch::NoneFound => break,
                RationalSearch::Skipped => {
                    rational_skipped = true;
                    break;
                }
            }
        }
    }

    if !rational_found.is_empty() {
        steps.push(format!(
            "Rational Root Theorem candidates that work: {}.",
            rational_found.join(", ")
        ));
    }

    let residual_degree = work.len().saturating_sub(1);
    let all_exact = work.iter().all(|c| c.is_exact());
    if residual_degree >= 1 && all_exact && !rational_skipped {
        if rational_found.is_empty() {
            steps.push("No rational root was found by the Rational Root Theorem.".into());
        } else {
            steps.push("The remaining factor has no further rational roots.".into());
        }
    }
    if rational_skipped && residual_degree >= 1 {
        steps.push(
            "The Rational Root Theorem test was skipped because the cleared coefficients are too large; numeric methods were used."
                .into(),
        );
    }

    match residual_degree {
        0 => {}
        1 => {
            let root = work[0].neg().div(work[1])?;
            if root.is_exact() {
                add_exact_root(&mut roots, root);
            } else {
                add_approximate_root(&mut roots, Root::Real(root.to_f64()));
            }
            steps.push("Solved the remaining linear factor directly.".into());
        }
        2 => {
            let c = work[0];
            let b = work[1];
            let a = work[2];
            let disc = b.mul(b).sub(Number::int(4).mul(a).mul(c));
            let negative = match disc.as_rational() {
                Some(r) => r.numerator() < 0,
                None => disc.to_f64() < 0.0,
            };
            if negative {
                let two_a = Number::int(2).mul(a);
                let re = b.neg().div(two_a)?.to_f64();
                let im = disc.neg().sqrt()?.div(two_a)?.to_f64().abs();
                add_approximate_root(&mut roots, Root::Complex { re, im });
                add_approximate_root(&mut roots, Root::Complex { re, im: -im });
                steps.push(format!(
                    "The remaining quadratic has discriminant {} < 0, so its roots form a complex conjugate pair using x = (-b ± √D)/(2a).",
                    disc.format_exact()
                ));
            } else {
                let sqrt_disc = disc.sqrt()?;
                let two_a = Number::int(2).mul(a);
                let r1 = b.neg().add(sqrt_disc).div(two_a)?;
                let r2 = b.neg().sub(sqrt_disc).div(two_a)?;
                for r in [r1, r2] {
                    if r.is_exact() {
                        add_exact_root(&mut roots, r);
                    } else {
                        add_approximate_root(&mut roots, Root::Real(r.to_f64()));
                    }
                }
                steps.push(format!(
                    "The remaining quadratic has discriminant {} ≥ 0; solved with x = (-b ± √D)/(2a).",
                    disc.format_exact()
                ));
            }
        }
        _ => {
            let numeric = durand_kerner(&work);
            for root in numeric {
                add_approximate_root(&mut roots, root);
            }
            steps.push(
                "The remaining higher-degree factor was solved numerically with the Durand–Kerner method (complex roots included)."
                    .into(),
            );
            notes.push("Higher-degree roots are decimal approximations.".into());
        }
    }

    sort_roots(&mut roots);
    if roots.iter().any(|r| !matches!(r.root, Root::Exact(_))) {
        if !notes.iter().any(|n| n.contains("approximations")) {
            notes.push("Roots that are not exact rationals are decimal approximations.".into());
        }
    }

    Ok(SolveResult {
        variable: variable.to_string(),
        degree,
        status: SolveStatus::Roots,
        roots,
        coefficients: coeffs,
        steps,
        notes,
    })
}

/// Factored form of a univariate polynomial.
#[derive(Debug, Clone, PartialEq)]
pub struct FactorResult {
    pub variable: String,
    pub coefficient: Number,
    pub factors: Vec<(Expr, usize)>,
    /// The product form, ready for display.
    pub factored: Expr,
    pub steps: Vec<String>,
    pub notes: Vec<String>,
}

fn add_factor(factors: &mut Vec<(Expr, usize)>, factor: Expr) {
    if let Some(entry) = factors.iter_mut().find(|(f, _)| *f == factor) {
        entry.1 += 1;
    } else {
        factors.push((factor, 1));
    }
}

fn linear_factor(q: i128, p: i128, variable: &str) -> Expr {
    // Returns q*x - p (q > 0).
    let var = Expr::var(variable);
    let linear = if q == 1 {
        var
    } else {
        Expr::mul(Expr::int(q), var)
    };
    if p > 0 {
        Expr::sub(linear, Expr::int(p))
    } else if p < 0 {
        Expr::add(linear, Expr::int(-p))
    } else {
        linear
    }
}

fn build_factored(variable: &str, coefficient: Number, factors: &[(Expr, usize)]) -> Expr {
    let mut parts: Vec<Expr> = factors
        .iter()
        .map(|(f, m)| {
            if *m == 1 {
                f.clone()
            } else {
                Expr::pow(f.clone(), Expr::int(*m as i128))
            }
        })
        .collect();
    if parts.is_empty() {
        return Expr::Num(coefficient);
    }
    let mut product = parts.remove(0);
    for part in parts {
        product = Expr::mul(product, part);
    }
    let _ = variable;
    if coefficient.is_one() {
        product
    } else if coefficient == Number::int(-1) {
        Expr::neg(product)
    } else {
        Expr::mul(Expr::Num(coefficient), product)
    }
}

/// Factor a univariate polynomial with rational coefficients by extracting its
/// rational (linear) factors. The remaining higher-degree factor, if any, is
/// returned as-is and may still factor further.
pub fn factor_univariate_coeffs(coeffs: &[Number], variable: &str) -> Result<FactorResult> {
    let mut a = coeffs.to_vec();
    trim_coeffs(&mut a);
    let zero_poly = a.iter().all(|c| c.is_zero());
    if zero_poly {
        return Ok(FactorResult {
            variable: variable.to_string(),
            coefficient: Number::int(0),
            factors: Vec::new(),
            factored: Expr::int(0),
            steps: vec!["The zero polynomial is factored as 0.".into()],
            notes: Vec::new(),
        });
    }
    if a.len() == 1 {
        return Ok(FactorResult {
            variable: variable.to_string(),
            coefficient: a[0],
            factors: Vec::new(),
            factored: Expr::Num(a[0]),
            steps: vec!["A non-zero constant is already fully factored.".into()],
            notes: Vec::new(),
        });
    }
    // All coefficients must be rational for exact factorization.
    let mut rats = Vec::with_capacity(a.len());
    for c in &a {
        rats.push(c.as_rational().ok_or_else(|| {
            CalcError::Unsupported(
                "exact factorization requires rational coefficients (no π, roots or decimals from irrational operations)"
                    .into(),
            )
        })?);
    }
    let mut l = 1i128;
    for r in &rats {
        l = lcm_i128(l, r.denominator())
            .ok_or_else(|| CalcError::Unsupported("coefficients are too large to factor".into()))?;
    }
    let mut ints = Vec::with_capacity(rats.len());
    for r in &rats {
        let scale = l / r.denominator();
        let v = r
            .numerator()
            .checked_mul(scale)
            .ok_or_else(|| CalcError::Unsupported("coefficients are too large to factor".into()))?;
        ints.push(v);
    }
    let g = ints
        .iter()
        .fold(0u128, |acc, v| gcd_u128(acc, v.unsigned_abs()));
    let g = if g == 0 { 1 } else { g };
    let mut primitive: Vec<i128> = ints.iter().map(|v| *v / g as i128).collect();
    let mut content = Rational::new(g as i128, l)
        .ok_or_else(|| CalcError::Unsupported("invalid content".into()))?;
    if *primitive.last().unwrap() < 0 {
        for v in &mut primitive {
            *v = -*v;
        }
        content = content
            .neg()
            .ok_or_else(|| CalcError::Unsupported("content overflow".into()))?;
    }

    let mut factors: Vec<(Expr, usize)> = Vec::new();
    let mut x_power = 0usize;
    while primitive.len() > 1 && primitive[0] == 0 {
        primitive.remove(0);
        x_power += 1;
    }
    if x_power > 0 {
        add_factor(&mut factors, Expr::var(variable));
        if let Some(entry) = factors.iter_mut().find(|(f, _)| *f == Expr::var(variable)) {
            // add_factor already accounted for multiplicity 1; for x^k we want
            // to set the multiplicity directly.
            entry.1 = x_power;
        }
    }

    let mut extracted = 0usize;
    let mut current = primitive;
    loop {
        if current.len() <= 1 {
            break;
        }
        let nums: Vec<Number> = current.iter().map(|&v| Number::int(v as i128)).collect();
        match find_one_rational_root(&nums) {
            RationalSearch::Found(r) => {
                let p = r.numerator();
                let q = r.denominator();
                let (quotient, _) =
                    divide_by_linear_asc(&nums, Number::Rat(r)).ok_or_else(|| {
                        CalcError::Unsupported("failed to divide by a rational factor".into())
                    })?;
                // P = (x - p/q) * Q = (q*x - p) * (Q/q); for a primitive
                // integer polynomial, Q/q has integer coefficients.
                let q_num = Number::int(q);
                let mut next = Vec::with_capacity(quotient.len());
                for c in quotient {
                    let scaled = c.div(q_num)?;
                    let iv = scaled.as_i128().ok_or_else(|| {
                        CalcError::Unsupported(
                            "internal factorization produced non-integer coefficients".into(),
                        )
                    })?;
                    next.push(iv);
                }
                current = next;
                add_factor(&mut factors, linear_factor(q, p, variable));
                extracted += 1;
            }
            RationalSearch::NoneFound => break,
            RationalSearch::Skipped => return Err(CalcError::Unsupported(
                "rational-root search was skipped because the coefficients are too large to factor"
                    .into(),
            )),
        }
    }

    let mut coefficient = Number::Rat(content);
    let mut steps = Vec::new();
    let mut notes = Vec::new();
    if x_power > 0 {
        steps.push(format!("Factored out x^{x_power}."));
    }
    if extracted > 0 {
        steps.push(format!(
            "Extracted {extracted} rational linear factor{} using the Rational Root Theorem.",
            if extracted == 1 { "" } else { "s" }
        ));
    }
    if current.len() > 1 {
        let remaining_degree = current.len() - 1;
        let coeff_nums: Vec<Number> = current.iter().map(|&v| Number::int(v as i128)).collect();
        let remaining = Polynomial::from_univariate(variable, &coeff_nums).to_expr();
        steps.push(format!(
            "Remaining degree-{remaining_degree} factor (no rational roots found): {remaining}."
        ));
        add_factor(&mut factors, remaining);
        notes.push(
            "Only rational linear factors are extracted; a remaining higher-degree factor may still factor into higher-degree pieces over the rationals."
                .into(),
        );
    } else if current.len() == 1 {
        if current[0] != 1 {
            coefficient = coefficient.mul(Number::int(current[0] as i128));
        }
    }
    if extracted == 0 && x_power == 0 && current.len() > 1 {
        steps.push("No rational linear factor was found.".into());
    }

    let factored = build_factored(variable, coefficient, &factors);
    Ok(FactorResult {
        variable: variable.to_string(),
        coefficient,
        factors,
        factored,
        steps,
        notes,
    })
}

/// Factor an expression that is polynomial in `variable`.
pub fn factor_polynomial(expr: &Expr, variable: &str) -> Result<FactorResult> {
    let poly = Polynomial::from_expr(expr).ok_or_else(|| {
        CalcError::Unsupported("factorization requires a polynomial expression".into())
    })?;
    if poly.variables().iter().any(|v| v != variable) {
        return Err(CalcError::Unsupported(format!(
            "factorization supports a single variable; got {}",
            poly.variables().into_iter().collect::<Vec<_>>().join(", ")
        )));
    }
    let coeffs = poly
        .univariate_coeffs(variable)
        .ok_or_else(|| CalcError::Unsupported("could not read polynomial coefficients".into()))?;
    factor_univariate_coeffs(&coeffs, variable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval::{eval, Context};
    use crate::parser::parse_expression;
    use crate::simplify::expand;

    fn p(s: &str) -> Expr {
        parse_expression(s).unwrap()
    }

    fn solve_str(s: &str, var: &str) -> SolveResult {
        solve_polynomial_equation(&p(s), var).unwrap()
    }

    fn labels(result: &SolveResult) -> Vec<String> {
        result
            .roots
            .iter()
            .flat_map(|r| {
                let mut v = vec![r.root.format(); r.multiplicity];
                if v.len() > 1 {
                    v.truncate(1);
                }
                v
            })
            .collect()
    }

    #[test]
    fn solves_quadratics_exactly() {
        let r = solve_str("x^2 - 5x + 6", "x");
        assert_eq!(r.status, SolveStatus::Roots);
        assert_eq!(r.degree, 2);
        assert_eq!(labels(&r), vec!["2", "3"]);
        assert_eq!(r.roots[0].multiplicity, 1);
        let r = solve_str("x^2 - 2x + 1", "x");
        assert_eq!(labels(&r), vec!["1"]);
        assert_eq!(r.roots[0].multiplicity, 2);
        let r = solve_str("x - x", "x");
        assert_eq!(r.status, SolveStatus::AllRealNumbers);
        let r = solve_str("1", "x");
        assert_eq!(r.status, SolveStatus::NoSolution);
    }

    #[test]
    fn solves_irrational_and_complex_quadratics() {
        let r = solve_str("x^2 - 2", "x");
        assert_eq!(r.roots.len(), 2);
        assert!((r.roots[0].root.real_part() + 2.0_f64.sqrt()).abs() < 1e-10);
        assert!((r.roots[1].root.real_part() - 2.0_f64.sqrt()).abs() < 1e-10);
        let r = solve_str("x^2 + 1", "x");
        let forms: Vec<String> = r.roots.iter().map(|e| e.root.format()).collect();
        assert_eq!(forms, vec!["i".to_string(), "-i".to_string()]);
        let r = solve_str("x^2 + 2x + 5", "x");
        let forms: Vec<String> = r.roots.iter().map(|e| e.root.format()).collect();
        assert_eq!(forms, vec!["-1 + 2i".to_string(), "-1 - 2i".to_string()]);
    }

    #[test]
    fn solves_cubic_and_quartic() {
        let r = solve_str("x^3 - 6x^2 + 11x - 6", "x");
        assert_eq!(labels(&r), vec!["1", "2", "3"]);
        let r = solve_str("x^4 - 5x^2 + 4", "x");
        assert_eq!(labels(&r), vec!["-2", "-1", "1", "2"]);
        let r = solve_str("x^3 - 1", "x");
        let forms: Vec<String> = r
            .roots
            .iter()
            .map(|e| format!("{}^{}", e.root.format(), e.multiplicity))
            .collect();
        assert_eq!(r.roots.len(), 3);
        assert!(forms.iter().any(|f| f == "1^1"), "{forms:?}");
        // Two complex roots remain.
        assert_eq!(r.roots.iter().filter(|e| e.root.is_complex()).count(), 2);
    }

    #[test]
    fn solves_quintic_numerically() {
        let r = solve_str("x^5 - x - 1", "x");
        assert_eq!(r.roots.len(), 5);
        let real: Vec<&SolvedRoot> = r.roots.iter().filter(|e| !e.root.is_complex()).collect();
        assert_eq!(real.len(), 1);
        let x = real[0].root.real_part();
        // The real root is the plastic-like root ≈ 1.167303978.
        let val = eval(
            &p("x^5 - x - 1"),
            &Context::new().with_var("x", Number::float(x)),
        )
        .unwrap();
        assert!(val.to_f64().abs() < 1e-8, "residual {}", val.to_f64());
        assert!((x - 1.167_303_978).abs() < 1e-5, "root {x}");
        assert_eq!(r.roots.iter().filter(|e| e.root.is_complex()).count(), 4);
    }

    #[test]
    fn rejects_non_polynomial_and_multivariable() {
        assert!(solve_polynomial_equation(&p("sin(x) - 1"), "x").is_err());
        assert!(solve_polynomial_equation(&p("x + y"), "x").is_err());
    }

    #[test]
    fn factor_quadratics_and_cubics() {
        let f = factor_polynomial(&p("x^2 - 5x + 6"), "x").unwrap();
        assert_eq!(f.factored.to_string(), "(x - 2) * (x - 3)");
        let f = factor_polynomial(&p("x^2 - 1"), "x").unwrap();
        assert_eq!(f.factored.to_string(), "(x - 1) * (x + 1)");
        let f = factor_polynomial(&p("x^2 + 2x + 1"), "x").unwrap();
        assert_eq!(f.factored.to_string(), "(x + 1)^2");
        let f = factor_polynomial(&p("2x^2 - 2"), "x").unwrap();
        assert_eq!(f.factored.to_string(), "2 * (x - 1) * (x + 1)");
        let f = factor_polynomial(&p("x^3 - 1"), "x").unwrap();
        assert_eq!(f.factored.to_string(), "(x - 1) * (x^2 + x + 1)");
        let f = factor_polynomial(&p("2x - 1"), "x").unwrap();
        assert_eq!(f.factored.to_string(), "2x - 1");
        let f = factor_polynomial(&p("6x^2 + 5x + 1"), "x").unwrap();
        assert_eq!(f.factored.to_string(), "(2x + 1) * (3x + 1)");
    }

    #[test]
    fn factor_constant_and_x_powers() {
        let f = factor_polynomial(&p("x^3 - x"), "x").unwrap();
        assert_eq!(f.factored.to_string(), "x * (x - 1) * (x + 1)");
        let f = factor_polynomial(&p("5"), "x").unwrap();
        assert_eq!(f.factored.to_string(), "5");
        let f = factor_polynomial(&p("3x^2"), "x").unwrap();
        assert_eq!(f.factored.to_string(), "3x^2");
    }

    #[test]
    fn factored_expression_reexpands_to_original() {
        for s in [
            "x^2 - 5x + 6",
            "2x^2 - 2",
            "x^3 - 1",
            "6x^2 + 5x + 1",
            "x^3 - x",
            "2x^2 - 3x + 1",
            "12x^3 + 4x^2 - 3x - 1",
        ] {
            let original = p(s);
            let f = factor_polynomial(&original, "x").unwrap();
            let expanded = expand(&f.factored);
            assert_eq!(
                expanded.to_string(),
                expand(&original).to_string(),
                "roundtrip for {s}"
            );
        }
    }
}
