//! The top-level WolframAlpha-style query dispatcher.

use crate::calculus::{definite_integral, differentiate, integrate_indefinite};
use crate::eval::{apply_function, eval, replace_constants, Context};
use crate::expr::Expr;
use crate::number::{format_float, Number};
use crate::number_theory::{factor_i128, format_factorization, is_prime, next_prime};
use crate::parser::parse_expression;
use crate::simplify::{expand, simplify_flat_polynomial};
use crate::solve::{factor_polynomial, solve_polynomial_equation, SolveStatus};
use crate::units::{convert, lookup_unit, split_quantity, Dimension};
use crate::{natural, CalcError, Result};
use std::collections::BTreeSet;

/// A human-readable answer with workings, produced by [`calculate`].
#[derive(Debug, Clone, PartialEq)]
pub struct CalcResult {
    /// The original query.
    pub input: String,
    /// A short label such as "Exact result", "Equation solutions", "Unit conversion".
    pub kind: String,
    /// The parsed/normalised interpretation shown to the user.
    pub interpreted: String,
    /// Main answer lines.
    pub answer: Vec<String>,
    /// Step-by-step working.
    pub steps: Vec<String>,
    /// Caveats and extra context.
    pub notes: Vec<String>,
}

impl CalcResult {
    pub fn new(
        kind: impl Into<String>,
        interpreted: impl Into<String>,
        answer: Vec<String>,
        steps: Vec<String>,
        notes: Vec<String>,
    ) -> Self {
        Self {
            input: String::new(),
            kind: kind.into(),
            interpreted: interpreted.into(),
            answer,
            steps,
            notes,
        }
    }

    pub fn answer_text(&self) -> String {
        self.answer.join("\n")
    }

    /// Plain-text rendering used by the CLI.
    pub fn render(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("{}: {}\n", self.kind, self.interpreted));
        for line in &self.answer {
            if let Some(rest) = line.strip_prefix('≈') {
                out.push_str(&format!("≈{rest}\n"));
            } else {
                out.push_str(&format!("= {line}\n"));
            }
        }
        if !self.steps.is_empty() {
            out.push_str("\nSteps:\n");
            for (i, step) in self.steps.iter().enumerate() {
                out.push_str(&format!("  {}. {step}\n", i + 1));
            }
        }
        if !self.notes.is_empty() {
            out.push_str("\nNotes:\n");
            for note in &self.notes {
                out.push_str(&format!("  - {note}\n"));
            }
        }
        out
    }
}

/// Answer a natural-language mathematical query.
pub fn calculate(input: &str) -> Result<CalcResult> {
    let original = input.trim();
    if original.is_empty() {
        return Err(CalcError::InvalidInput("empty query".into()));
    }
    let mut result = calculate_inner(original)?;
    result.input = original.to_string();
    Ok(result)
}

fn calculate_inner(original: &str) -> Result<CalcResult> {
    let raw = natural::basic_normalize(original);
    if raw.is_empty() {
        return Err(CalcError::InvalidInput("empty query".into()));
    }
    if let Some(result) = try_unit_conversion(&raw)? {
        return Ok(result);
    }
    let stripped = natural::strip_request_prefixes(&raw);
    let text = natural::normalize_ops(&stripped);
    if text.is_empty() {
        return Err(CalcError::InvalidInput("empty query".into()));
    }
    if let Some(result) = try_unit_conversion(&text)? {
        return Ok(result);
    }
    if let Some(result) = try_derivative(&text)? {
        return Ok(result);
    }
    if let Some(result) = try_integral(&text)? {
        return Ok(result);
    }
    if let Some(result) = try_solve(&text)? {
        return Ok(result);
    }
    if let Some(result) = try_number_theory(&text)? {
        return Ok(result);
    }
    if let Some(result) = try_statistics(&text)? {
        return Ok(result);
    }
    if let Some(result) = try_percentage(&text)? {
        return Ok(result);
    }
    if let Some(result) = try_simplify_expand_factor(&text)? {
        return Ok(result);
    }
    evaluate_generic(&text)
}

// ---------------------------------------------------------------------------
// Shared helpers

fn non_constant_vars(expr: &Expr) -> BTreeSet<String> {
    expr.variables()
        .into_iter()
        .filter(|v| !matches!(v.as_str(), "pi" | "e" | "tau" | "phi"))
        .collect()
}

fn choose_variable(expr: &Expr, default: &str) -> String {
    let vars = non_constant_vars(expr);
    if vars.contains(default) {
        default.to_string()
    } else if vars.len() == 1 {
        vars.into_iter()
            .next()
            .unwrap_or_else(|| default.to_string())
    } else {
        default.to_string()
    }
}

fn strip_command<'a>(text: &'a str, keyword: &str) -> Option<&'a str> {
    let rest = text.strip_prefix(keyword)?;
    if rest.is_empty() {
        return Some(rest);
    }
    let first = rest.chars().next()?;
    if first.is_whitespace() || first == '(' || first == ':' {
        Some(
            rest.trim_start_matches(|c: char| c.is_whitespace() || c == ':')
                .trim_start(),
        )
    } else {
        None
    }
}

fn eval_text(text: &str) -> Result<Number> {
    let expr = parse_expression(text.trim())?;
    eval(&expr, &Context::new())
}

fn integer_text_value(text: &str) -> Result<i128> {
    let value = eval_text(text)?;
    value.as_i128().ok_or_else(|| {
        CalcError::InvalidInput(format!("expected an integer, got {}", value.format_exact()))
    })
}

fn is_identifier(s: &str) -> bool {
    !s.is_empty()
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && s.chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
}

// ---------------------------------------------------------------------------
// Unit conversion

fn conversion_result(value: Number, from_unit: &str, to_unit: &str) -> Result<CalcResult> {
    let conversion = convert(value, from_unit, to_unit)?;
    let from =
        lookup_unit(from_unit).ok_or_else(|| CalcError::InvalidUnit(from_unit.to_string()))?;
    let to = lookup_unit(to_unit).ok_or_else(|| CalcError::InvalidUnit(to_unit.to_string()))?;
    let left = format!("{} {}", value.format_exact(), from.symbol);
    let answer = format!("{} = {}", left, conversion.format());
    let mut steps = vec![format!(
        "Convert {} to {} ({}).",
        left,
        to.symbol,
        conversion.dimension.name()
    )];
    if conversion.dimension == Dimension::Temperature {
        steps.push(
            "Temperature uses an affine conversion through kelvin, not a simple multiplication."
                .into(),
        );
    } else {
        steps.push(
            "Convert through the SI base unit, then divide by the target unit's factor.".into(),
        );
    }
    let mut notes = Vec::new();
    if conversion.dimension == Dimension::Volume {
        notes.push("Gallon, quart, pint, cup and fluid ounce are US customary units.".into());
    }
    if conversion.dimension == Dimension::Data {
        notes.push(
            "Decimal prefixes (kB, MB, GB) use powers of 1000; binary prefixes (KiB, MiB, GiB) use powers of 1024."
                .into(),
        );
    }
    Ok(CalcResult::new(
        "Unit conversion",
        format!("{} → {}", from.symbol, to.symbol),
        vec![answer],
        steps,
        notes,
    ))
}

fn try_unit_conversion(text: &str) -> Result<Option<CalcResult>> {
    let t = text.trim();
    if let Some(rest) = t.strip_prefix("convert ") {
        let rest = rest.trim();
        let (left, right) = rest
            .split_once(" to ")
            .or_else(|| rest.split_once(" in "))
            .ok_or_else(|| {
                CalcError::InvalidInput(
                    "use 'convert <value> <unit> to <unit>', for example 'convert 10 km to miles'"
                        .into(),
                )
            })?;
        let (value, from_unit) = split_quantity(left).ok_or_else(|| {
            CalcError::InvalidInput(format!(
                "could not read a numeric quantity from '{}'",
                left.trim()
            ))
        })?;
        return conversion_result(value, &from_unit, right.trim()).map(Some);
    }
    if let Some(rest) = t.strip_prefix("how many ") {
        if let Some((target, quantity)) = rest.split_once(" in ") {
            let target = target.trim();
            if lookup_unit(target).is_some() {
                if let Some((value, from_unit)) = split_quantity(quantity) {
                    if lookup_unit(&from_unit).is_some() {
                        return conversion_result(value, &from_unit, target).map(Some);
                    }
                }
            }
        }
        return Ok(None);
    }
    for separator in [" to ", " in "] {
        if let Some((left, right)) = t.split_once(separator) {
            if let Some((value, from_unit)) = split_quantity(left) {
                if lookup_unit(&from_unit).is_some() {
                    return conversion_result(value, &from_unit, right.trim()).map(Some);
                }
                if lookup_unit(right.trim()).is_some() {
                    return Err(CalcError::InvalidUnit(format!(
                        "unknown unit '{from_unit}'"
                    )));
                }
            }
        }
    }
    Ok(None)
}

// ---------------------------------------------------------------------------
// Calculus: derivatives

fn extract_with_respect_to(text: &str) -> (String, Option<String>) {
    if let Some(idx) = text.rfind(" with respect to ") {
        let tail = text[idx + " with respect to ".len()..].trim();
        let var = tail
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_matches(|c: char| c == ':' || c == ',')
            .to_string();
        (text[..idx].trim().to_string(), Some(var))
    } else {
        (text.trim().to_string(), None)
    }
}

fn try_derivative(text: &str) -> Result<Option<CalcResult>> {
    let (body, respect_var) = extract_with_respect_to(text);
    if let Some(rest) = body.strip_prefix("d/d") {
        let mut end = 0usize;
        for (i, ch) in rest.char_indices() {
            if ch.is_ascii_alphabetic() {
                end = i + ch.len_utf8();
            } else {
                break;
            }
        }
        if end == 0 {
            return Err(CalcError::InvalidInput(
                "d/dx needs a variable, for example d/dx (x^2)".into(),
            ));
        }
        let var = rest[..end].to_string();
        let expr_part = rest[end..].trim();
        let expr_part = expr_part.strip_prefix("of ").unwrap_or(expr_part).trim();
        if expr_part.is_empty() {
            return Err(CalcError::InvalidInput(
                "d/dx needs an expression, for example d/dx (x^2)".into(),
            ));
        }
        return derivative_result(expr_part, &var, 1, &body).map(Some);
    }

    let mut order = 1usize;
    let mut rest: Option<&str> = None;
    if let Some(r) = strip_command(&body, "second derivative") {
        order = 2;
        rest = Some(r);
    } else if let Some(r) = strip_command(&body, "first derivative") {
        rest = Some(r);
    } else if let Some(r) = strip_command(&body, "derivative") {
        rest = Some(r);
    } else if let Some(r) = strip_command(&body, "differentiate") {
        rest = Some(r);
    }
    let Some(mut expr_part) = rest else {
        if body.starts_with("d/d") {
            return Err(CalcError::InvalidInput(
                "malformed derivative operator".into(),
            ));
        }
        return Ok(None);
    };
    if let Some(r) = expr_part.strip_prefix("of ") {
        expr_part = r.trim();
    }
    if expr_part.is_empty() {
        return Err(CalcError::InvalidInput(
            "the derivative command needs an expression".into(),
        ));
    }
    let expr = parse_expression(expr_part)?;
    let var = match respect_var {
        Some(v) if !v.is_empty() => v,
        Some(_) => {
            return Err(CalcError::InvalidInput(
                "missing variable after 'with respect to'".into(),
            ))
        }
        None => choose_variable(&expr, "x"),
    };
    if !is_identifier(&var) {
        return Err(CalcError::InvalidInput(format!(
            "invalid differentiation variable '{var}'"
        )));
    }
    let mut current = expr.clone();
    for _ in 0..order {
        current = differentiate(&current, &var)?;
    }
    let label = if order == 2 {
        format!("d^2/d{var}^2")
    } else {
        format!("d/d{var}")
    };
    let mut steps = vec![format!("Differentiate {expr} with respect to {var}.")];
    if order == 2 {
        steps.push("Apply the rules a second time to obtain the second derivative.".into());
    } else {
        steps
            .push("Apply the sum, product, quotient, chain and power rules, then simplify.".into());
    }
    steps.push(format!("{label} [{expr}] = {current}."));
    Ok(Some(CalcResult::new(
        "Derivative",
        format!("{label} ({expr})"),
        vec![current.to_string()],
        steps,
        Vec::new(),
    )))
}

fn derivative_result(
    expr_part: &str,
    var: &str,
    order: usize,
    raw_label: &str,
) -> Result<CalcResult> {
    let expr = parse_expression(expr_part.trim())?;
    if !is_identifier(var) {
        return Err(CalcError::InvalidInput(format!(
            "invalid differentiation variable '{var}'"
        )));
    }
    let mut current = expr.clone();
    for _ in 0..order {
        current = differentiate(&current, var)?;
    }
    let label = if order == 2 {
        format!("d^2/d{var}^2")
    } else {
        format!("d/d{var}")
    };
    let steps = vec![
        format!("Differentiate {expr} with respect to {var}."),
        "Apply the sum, product, quotient, chain and power rules, then simplify.".into(),
        format!("{label} [{expr}] = {current}."),
    ];
    let _ = raw_label;
    Ok(CalcResult::new(
        "Derivative",
        format!("{label} ({expr})"),
        vec![current.to_string()],
        steps,
        Vec::new(),
    ))
}

// ---------------------------------------------------------------------------
// Calculus: integrals

fn split_d_marker(token: &str) -> Option<String> {
    let rest = token.strip_prefix('d')?;
    if rest.is_empty() || !rest.chars().all(|c| c.is_alphabetic()) {
        return None;
    }
    Some(rest.to_string())
}

fn try_integral(text: &str) -> Result<Option<CalcResult>> {
    let Some(mut rest) = ["integral", "integrate", "antiderivative"]
        .iter()
        .find_map(|kw| strip_command(text, kw))
    else {
        return Ok(None);
    };
    if let Some(r) = rest.strip_prefix("of ") {
        rest = r.trim();
    }
    if rest.is_empty() {
        return Err(CalcError::InvalidInput(
            "the integral command needs an integrand".into(),
        ));
    }
    let (rest_without_wrt, respect_var) = extract_with_respect_to(rest);
    let mut rest = rest_without_wrt;
    // Also accept "integral from <a> to <b> of <expr> dx".
    if let Some(after_from) = rest.strip_prefix("from ") {
        if let Some((bounds, integrand)) = after_from.split_once(" of ") {
            if bounds.contains(" to ") {
                rest = format!("{} from {}", integrand.trim(), bounds.trim());
            }
        }
    }

    // Optional definite bounds: "... from <lower> to <upper>".
    let (integrand_part, lower_text, upper_text) = if let Some(idx) = rest.find(" from ") {
        let after = &rest[idx + " from ".len()..];
        let (lower, upper) = after.split_once(" to ").ok_or_else(|| {
            CalcError::InvalidInput("definite integrals need 'from <lower> to <upper>'".into())
        })?;
        (
            rest[..idx].trim().to_string(),
            Some(lower.trim()),
            Some(upper.trim()),
        )
    } else {
        (rest.trim().to_string(), None, None)
    };

    // Trailing differential marker: "dx", "dt", ...
    let mut integrand_text = integrand_part.trim().to_string();
    let mut marker_var: Option<String> = None;
    if let Some(pos) = integrand_text.rfind(char::is_whitespace) {
        let last = integrand_text[pos..].trim();
        if let Some(v) = split_d_marker(last) {
            let before = integrand_text[..pos].trim();
            if !before.is_empty() {
                marker_var = Some(v);
                integrand_text = before.to_string();
            }
        }
    }
    if marker_var.is_none() {
        // Compact form such as "sin(x)dx".
        if let Some(start) = integrand_text.rfind(|c: char| !c.is_alphabetic()) {
            let byte_start = start
                + integrand_text[start..]
                    .chars()
                    .next()
                    .map(|c| c.len_utf8())
                    .unwrap_or(0);
            let suffix = &integrand_text[byte_start..];
            if let Some(v) = split_d_marker(suffix) {
                let before = integrand_text[..byte_start].trim();
                if !before.is_empty() {
                    marker_var = Some(v);
                    integrand_text = before.to_string();
                }
            }
        }
    }
    if integrand_text.is_empty() {
        return Err(CalcError::InvalidInput(
            "the integral command needs an integrand".into(),
        ));
    }
    let explicit_var = match (respect_var, marker_var) {
        (Some(a), Some(b)) if a != b => {
            return Err(CalcError::InvalidInput(format!(
                "conflicting integration variables '{a}' and '{b}'"
            )))
        }
        (Some(a), _) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };
    let integrand = parse_expression(&integrand_text)?;
    let var = match explicit_var {
        Some(v) if !v.is_empty() => v,
        Some(_) => {
            return Err(CalcError::InvalidInput(
                "missing variable after 'with respect to'".into(),
            ))
        }
        None => choose_variable(&integrand, "x"),
    };
    if !is_identifier(&var) {
        return Err(CalcError::InvalidInput(format!(
            "invalid integration variable '{var}'"
        )));
    }
    match (lower_text, upper_text) {
        (Some(lo), Some(hi)) => {
            let lower = eval_text(lo)?;
            let upper = eval_text(hi)?;
            let result = definite_integral(&integrand, &var, lower, upper)?;
            let mut steps = vec![format!(
                "Compute the definite integral of {} from {} to {} with respect to {}.",
                integrand, lo, hi, var
            )];
            steps.extend(result.steps.clone());
            let answer = match result.exact {
                Some(value) => value.answer_lines(),
                None => vec![format!("≈ {}", format_float(result.numeric))],
            };
            Ok(Some(CalcResult::new(
                "Definite integral",
                format!("integral from {lo} to {hi} of {integrand} d{var}"),
                answer,
                steps,
                result.notes,
            )))
        }
        (None, None) => {
            let Some(antiderivative) = integrate_indefinite(&integrand, &var) else {
                return Err(CalcError::Unsupported(format!(
                    "no symbolic antiderivative rule applies to '{integrand}' with respect to {var}; try a definite integral for a numeric answer"
                )));
            };
            let steps = vec![
                format!("Find an antiderivative of {integrand} with respect to {var}."),
                "Use the power rule, constant multiples, sums and linear-substitution forms."
                    .into(),
                format!("∫ {integrand} d{var} = {antiderivative} + C."),
            ];
            Ok(Some(CalcResult::new(
                "Indefinite integral",
                format!("integral of {integrand} d{var}"),
                vec![format!("{antiderivative} + C")],
                steps,
                vec!["C is an arbitrary constant of integration.".into()],
            )))
        }
        _ => Err(CalcError::InvalidInput(
            "a definite integral needs both bounds: 'from <lower> to <upper>'".into(),
        )),
    }
}

// ---------------------------------------------------------------------------
// Equations

fn try_solve(text: &str) -> Result<Option<CalcResult>> {
    let has_equals = text.contains('=');
    let starts_solve = text == "solve" || text.starts_with("solve ");
    if !has_equals && !starts_solve {
        return Ok(None);
    }
    let mut body = text.trim();
    let mut explicit_var: Option<String> = None;
    if let Some(rest) = body.strip_prefix("solve ") {
        body = rest.trim();
        if let Some(r) = body.strip_prefix("for ") {
            let r = r.trim_start();
            let mut end = r.len();
            for (i, ch) in r.char_indices() {
                if ch.is_whitespace() || ch == ':' {
                    end = i;
                    break;
                }
            }
            let var = r[..end].trim().trim_matches(':');
            if var.is_empty() {
                return Err(CalcError::InvalidInput(
                    "use 'solve for <variable>: <equation>'".into(),
                ));
            }
            explicit_var = Some(var.to_string());
            let mut after = r[end..].trim_start();
            if let Some(a) = after.strip_prefix(':') {
                after = a.trim_start();
            }
            body = after;
        }
        if let Some(r) = body.strip_prefix("the equation ") {
            body = r.trim();
        } else if let Some(r) = body.strip_prefix("equation ") {
            body = r.trim();
        }
    }
    if explicit_var.is_none() {
        if let Some((left, right)) = body.rsplit_once(" for ") {
            let candidate = right.trim().trim_matches(':');
            if is_identifier(candidate) {
                explicit_var = Some(candidate.to_string());
                body = left.trim();
            }
        }
    }
    let (lhs_text, rhs_text) = body.split_once('=').ok_or_else(|| {
        CalcError::InvalidInput(format!(
            "could not find an equation to solve in '{text}'; use '=' between the two sides"
        ))
    })?;
    if lhs_text.trim().is_empty() || rhs_text.trim().is_empty() {
        return Err(CalcError::InvalidInput(
            "both sides of the equation are required".into(),
        ));
    }
    if rhs_text.contains('=') {
        return Err(CalcError::Unsupported(
            "chained equalities are not supported".into(),
        ));
    }
    let lhs = parse_expression(lhs_text.trim())?;
    let rhs = parse_expression(rhs_text.trim())?;
    let difference = Expr::sub(lhs.clone(), rhs.clone());
    let vars = non_constant_vars(&difference);

    if let Some(var) = &explicit_var {
        if !is_identifier(var) {
            return Err(CalcError::InvalidInput(format!(
                "invalid variable name '{var}'"
            )));
        }
        if let Some(other) = vars.iter().find(|v| v != &var) {
            return Err(CalcError::Unsupported(format!(
                "the equation also contains '{other}'; only equations in a single variable are supported"
            )));
        }
    }

    // A variable-free equation is simply true or false.
    if vars.is_empty() && explicit_var.is_none() {
        let left = eval(&lhs, &Context::new())?;
        let right = eval(&rhs, &Context::new())?;
        let equal = (left.to_f64() - right.to_f64()).abs()
            <= 1e-10 * left.to_f64().abs().max(right.to_f64().abs()).max(1.0);
        let answer = if equal {
            format!("True: both sides equal {}.", left.format_exact())
        } else {
            format!(
                "False: the left side is {} and the right side is {}.",
                left.format_exact(),
                right.format_exact()
            )
        };
        let steps = vec![
            format!("Evaluate the left side: {lhs} = {}.", left.format_exact()),
            format!("Evaluate the right side: {rhs} = {}.", right.format_exact()),
            "Compare the two values (tolerance 1e-10 for floating-point results).".into(),
        ];
        return Ok(Some(CalcResult::new(
            "Equation check",
            format!("{lhs} = {rhs}"),
            vec![answer],
            steps,
            Vec::new(),
        )));
    }

    let var = if let Some(v) = explicit_var.clone() {
        v
    } else if vars.contains("x") {
        "x".to_string()
    } else if vars.len() == 1 {
        vars.iter().next().cloned().unwrap_or_else(|| "x".into())
    } else {
        return Err(CalcError::Unsupported(format!(
            "the equation has several variables ({}); add 'solve for <variable>' or use a single variable",
            vars.into_iter().collect::<Vec<_>>().join(", ")
        )));
    };

    // Substitute π, e, τ, φ so equations such as x^2 = 2π can be solved numerically.
    let numeric_difference = replace_constants(&difference);
    let solution = solve_polynomial_equation(&numeric_difference, &var)?;
    let mut steps = vec![format!(
        "Start from {lhs} = {rhs} and move every term to one side."
    )];
    steps.extend(solution.steps.clone());
    let answer: Vec<String> = match solution.status {
        SolveStatus::Roots => solution
            .roots
            .iter()
            .map(|entry| {
                let base = format!("{var} = {}", entry.root.format());
                if entry.multiplicity > 1 {
                    format!("{base} (multiplicity {})", entry.multiplicity)
                } else {
                    base
                }
            })
            .collect(),
        SolveStatus::AllRealNumbers => {
            vec![format!(
                "All values of {var} are solutions (the equation is an identity)."
            )]
        }
        SolveStatus::NoSolution => vec![format!("No solution for {var}.")],
    };
    Ok(Some(CalcResult::new(
        "Equation solutions",
        format!("solve {lhs} = {rhs} for {var}"),
        answer,
        steps,
        solution.notes,
    )))
}

// ---------------------------------------------------------------------------
// Number theory

fn prime_factorization_result(n: i128) -> Result<CalcResult> {
    if n == 0 {
        return Ok(CalcResult::new(
            "Prime factorization",
            "prime factorization of 0",
            vec!["0 has no prime factorization.".into()],
            vec!["Every integer greater than 1 is a unique product of primes; 0 has infinitely many divisors and is not covered by the theorem.".into()],
            Vec::new(),
        ));
    }
    if n == 1 {
        return Ok(CalcResult::new(
            "Prime factorization",
            "prime factorization of 1",
            vec!["1 has no prime factors.".into()],
            vec!["1 is a unit; its empty product is 1.".into()],
            Vec::new(),
        ));
    }
    let (negative, factors) = factor_i128(n)?;
    let product = format_factorization(&factors);
    let displayed = if negative {
        format!("-1 × {product}")
    } else {
        product
    };
    let answer = format!("{n} = {displayed}");
    let steps = vec![
        format!("Factor {} into primes.", n.unsigned_abs()),
        "Primality is tested with deterministic Miller–Rabin; composites are split with Pollard's rho algorithm.".into(),
        format!("Write the prime powers together: {answer}."),
    ];
    let notes = if negative {
        vec!["The sign is carried as a separate factor of −1.".into()]
    } else {
        Vec::new()
    };
    Ok(CalcResult::new(
        "Prime factorization",
        format!("prime factorization of {n}"),
        vec![answer],
        steps,
        notes,
    ))
}

fn split_integer_arguments(text: &str) -> Result<Vec<i128>> {
    let trimmed = text.trim();
    let parts: Vec<String> = if trimmed.contains(" and ") {
        trimmed
            .split(" and ")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    } else if trimmed.contains(',') {
        trimmed
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    } else {
        trimmed.split_whitespace().map(|s| s.to_string()).collect()
    };
    if parts.is_empty() {
        return Err(CalcError::InvalidInput(
            "expected one or more integers".into(),
        ));
    }
    let mut values = Vec::with_capacity(parts.len());
    for part in parts {
        values.push(integer_text_value(&part)?);
    }
    Ok(values)
}

fn try_number_theory(text: &str) -> Result<Option<CalcResult>> {
    // Primality: "is 97 prime", "is 97 a prime number".
    if let Some(rest) = text.strip_prefix("is ") {
        let core = rest
            .strip_suffix(" prime number")
            .or_else(|| rest.strip_suffix(" prime"));
        if let Some(core) = core {
            let mut candidate = core.trim();
            if let Some(c) = candidate
                .strip_suffix(" a")
                .or_else(|| candidate.strip_suffix(" an"))
            {
                candidate = c.trim();
            }
            if let Ok(n) = integer_text_value(candidate) {
                let answer = if n < 0 {
                    format!("{n} is not prime.")
                } else if n > u64::MAX as i128 {
                    return Err(CalcError::Unsupported(
                        "primality testing supports integers up to 2^64 − 1".into(),
                    ));
                } else if is_prime(n as u64) {
                    format!("{n} is prime.")
                } else {
                    format!("{n} is not prime.")
                };
                let steps = vec![
                    format!("Test whether {n} is divisible by any integer other than 1 and itself."),
                    "Use deterministic Miller–Rabin for 64-bit integers, plus small-prime trial division.".into(),
                ];
                return Ok(Some(CalcResult::new(
                    "Primality test",
                    format!("is {n} prime"),
                    vec![answer],
                    steps,
                    Vec::new(),
                )));
            }
        }
    }
    // Next prime.
    for prefix in ["next prime after ", "next prime greater than "] {
        if let Some(rest) = text.strip_prefix(prefix) {
            let n = integer_text_value(rest)?;
            let answer = if n < 2 {
                "The next prime after a number below 2 is 2.".to_string()
            } else if n >= u64::MAX as i128 {
                return Err(CalcError::Unsupported(
                    "next-prime search supports integers up to 2^64 − 1".into(),
                ));
            } else {
                let p = next_prime(n as u64).ok_or_else(|| {
                    CalcError::Unsupported("no larger prime fits in 64 bits".into())
                })?;
                format!("The next prime after {n} is {p}.")
            };
            return Ok(Some(CalcResult::new(
                "Next prime",
                format!("next prime after {n}"),
                vec![answer],
                vec!["Search consecutive integers and apply deterministic Miller–Rabin.".into()],
                Vec::new(),
            )));
        }
    }
    // GCD / LCM in words.
    let gcd_lcm: [(&str, &str); 5] = [
        ("greatest common divisor of ", "gcd"),
        ("least common multiple of ", "lcm"),
        ("gcd of ", "gcd"),
        ("hcf of ", "gcd"),
        ("lcm of ", "lcm"),
    ];
    for (prefix, function) in gcd_lcm {
        if let Some(rest) = text.strip_prefix(prefix) {
            let ints = split_integer_arguments(rest)?;
            if ints.len() < 2 {
                return Err(CalcError::InvalidInput(
                    "give at least two integers, for example 'gcd of 12 and 18'".into(),
                ));
            }
            let args: Vec<Number> = ints.iter().map(|&v| Number::int(v as i128)).collect();
            let value = apply_function(function, &args)?;
            let label = if function == "gcd" {
                format!(
                    "gcd({})",
                    ints.iter()
                        .map(|v| v.to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            } else {
                format!(
                    "lcm({})",
                    ints.iter()
                        .map(|v| v.to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            };
            let steps = if function == "gcd" {
                vec!["Apply the Euclidean algorithm to all arguments.".into()]
            } else {
                vec!["Use lcm(a, b) = |a·b| / gcd(a, b) repeatedly.".into()]
            };
            return Ok(Some(CalcResult::new(
                if function == "gcd" { "GCD" } else { "LCM" },
                label.clone(),
                value.answer_lines(),
                steps,
                Vec::new(),
            )));
        }
    }
    // Prime factorization in words.
    for prefix in [
        "prime factorization of ",
        "prime factorisation of ",
        "prime factors of ",
        "factorization of ",
        "factorisation of ",
    ] {
        if let Some(rest) = text.strip_prefix(prefix) {
            let n = integer_text_value(rest)?;
            return prime_factorization_result(n).map(Some);
        }
    }
    // Fibonacci.
    for prefix in ["fibonacci number ", "fibonacci of ", "fibonacci ", "fib "] {
        if let Some(rest) = text.strip_prefix(prefix) {
            let n = integer_text_value(rest)?;
            if n < 0 {
                return Err(CalcError::InvalidInput(
                    "fibonacci needs a non-negative integer".into(),
                ));
            }
            let value = apply_function("fibonacci", &[Number::int(n)])?;
            return Ok(Some(CalcResult::new(
                "Fibonacci number",
                format!("fibonacci({n})"),
                value.answer_lines(),
                vec![
                    "Use F(0) = 0, F(1) = 1 and F(n) = F(n − 1) + F(n − 2).".into(),
                    if n <= 186 {
                        "Compute iteratively with exact integers.".into()
                    } else {
                        "For large indices Binet's formula is used, so the result is an approximation."
                            .to_string()
                    },
                ],
                Vec::new(),
            )));
        }
    }
    Ok(None)
}

// ---------------------------------------------------------------------------
// Statistics

fn parse_data_list(text: &str) -> Result<Vec<Number>> {
    let cleaned = text
        .trim()
        .trim_matches(|c: char| c == '{' || c == '}' || c == '[' || c == ']')
        .trim();
    let normalized = cleaned.replace(" and ", ",").replace(';', ",");
    let parts: Vec<&str> = if normalized.contains(',') {
        normalized
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect()
    } else {
        normalized.split_whitespace().collect()
    };
    if parts.is_empty() {
        return Err(CalcError::InvalidInput("expected a list of numbers".into()));
    }
    parts
        .into_iter()
        .map(|p| eval_text(p))
        .collect::<Result<Vec<Number>>>()
}

fn try_statistics(text: &str) -> Result<Option<CalcResult>> {
    let patterns: [(&str, &str); 10] = [
        ("standard deviation of ", "stdev"),
        ("std dev of ", "stdev"),
        ("std of ", "stdev"),
        ("mean of ", "mean"),
        ("average of ", "mean"),
        ("median of ", "median"),
        ("variance of ", "variance"),
        ("sum of ", "sum"),
        ("total of ", "sum"),
        ("mean ", "mean"),
    ];
    for (prefix, function) in patterns {
        if let Some(rest) = text.strip_prefix(prefix) {
            if rest.trim().is_empty() {
                continue;
            }
            let values = parse_data_list(rest)?;
            // For the bare "mean ..." form, require the rest to look like data,
            // not prose such as a variable name.
            let value = apply_function(function, &values)?;
            let title = match function {
                "stdev" => "Standard deviation",
                "mean" => "Mean",
                "median" => "Median",
                "variance" => "Variance",
                "sum" => "Sum",
                _ => "Statistics",
            };
            let label = match function {
                "stdev" => "standard deviation",
                "mean" => "mean",
                "median" => "median",
                "variance" => "variance",
                "sum" => "sum",
                _ => function,
            };
            let list = values
                .iter()
                .map(|v| v.format_exact())
                .collect::<Vec<_>>()
                .join(", ");
            let mut steps = vec![format!("Use the data values: {list}.")];
            let notes = match function {
                "stdev" => {
                    steps.push(
                        "Compute the population variance (divide by n), then take its square root."
                            .into(),
                    );
                    vec!["Standard deviation and variance here are population measures (divided by n).".into()]
                }
                "variance" => {
                    steps.push(
                        "Compute the mean, then average the squared deviations (divide by n)."
                            .into(),
                    );
                    vec!["Variance is the population variance (divided by n).".into()]
                }
                "mean" => {
                    steps.push("Add all values and divide by the number of values.".into());
                    Vec::new()
                }
                "median" => {
                    steps.push("Sort the values; take the middle value, or the average of the two middle values for an even count.".into());
                    Vec::new()
                }
                "sum" => {
                    steps.push("Add all values.".into());
                    Vec::new()
                }
                _ => Vec::new(),
            };
            return Ok(Some(CalcResult::new(
                title,
                format!("{label}({list})"),
                value.answer_lines(),
                steps,
                notes,
            )));
        }
    }
    Ok(None)
}

// ---------------------------------------------------------------------------
// Percentages

fn percentage_result(interpreted: String, value: Number, steps: Vec<String>) -> CalcResult {
    CalcResult::new(
        "Percentage",
        interpreted,
        value.answer_lines(),
        steps,
        Vec::new(),
    )
}

fn try_percentage(text: &str) -> Result<Option<CalcResult>> {
    // "15% of 250"
    if let Some((left, right)) = text.split_once("% of ") {
        let left = left.trim();
        if left.is_empty() {
            return Ok(None);
        }
        let a = eval_text(left)?;
        let b = eval_text(right.trim())?;
        let value = a.div(Number::int(100))?.mul(b);
        let steps = vec![
            format!(
                "Write the percentage as a fraction: {}% = {}.",
                a.format_exact(),
                a.div(Number::int(100))?.format_exact()
            ),
            format!(
                "Multiply by {}: {} × {} = {}.",
                b.format_exact(),
                a.div(Number::int(100))?.format_exact(),
                b.format_exact(),
                value.format_exact()
            ),
        ];
        return Ok(Some(percentage_result(
            format!("{}% of {}", a.format_exact(), b.format_exact()),
            value,
            steps,
        )));
    }
    let mut increase = false;
    let mut candidate: Option<(&str, &str)> = None;
    for (marker, is_increase) in [(" increased by ", true), (" decreased by ", false)] {
        if let Some((left, right)) = text.split_once(marker) {
            increase = is_increase;
            candidate = Some((left, right));
            break;
        }
    }
    if candidate.is_none() {
        for (prefix, is_increase) in [("increase ", true), ("decrease ", false)] {
            if let Some(rest) = text.strip_prefix(prefix) {
                if let Some((left, right)) = rest.split_once(" by ") {
                    increase = is_increase;
                    candidate = Some((left, right));
                    break;
                }
            }
        }
    }
    if let Some((left, right)) = candidate {
        let right = right.trim();
        if !right.ends_with('%') {
            return Ok(None);
        }
        let base = eval_text(left.trim())?;
        let percent = eval_text(right.trim_end_matches('%').trim())?;
        let rate = percent.div(Number::int(100))?;
        let factor = if increase {
            Number::int(1).add(rate)
        } else {
            Number::int(1).sub(rate)
        };
        let value = base.mul(factor);
        let steps = vec![
            format!(
                "The percentage rate is {}% = {}.",
                percent.format_exact(),
                rate.format_exact()
            ),
            format!(
                "{} by {:.3}% gives the multiplier {}.",
                if increase { "Increase" } else { "Decrease" },
                percent.to_f64(),
                factor.format_exact()
            ),
            format!(
                "{} × {} = {}.",
                base.format_exact(),
                factor.format_exact(),
                value.format_exact()
            ),
        ];
        return Ok(Some(percentage_result(
            format!(
                "{} {} by {}%",
                base.format_exact(),
                if increase { "increased" } else { "decreased" },
                percent.format_exact()
            ),
            value,
            steps,
        )));
    }
    Ok(None)
}

// ---------------------------------------------------------------------------
// Algebra: expand, simplify, factor

fn try_simplify_expand_factor(text: &str) -> Result<Option<CalcResult>> {
    if let Some(rest) = strip_command(text, "expand") {
        if rest.is_empty() {
            return Err(CalcError::InvalidInput(
                "expand needs an expression, for example 'expand (x + 1)^2'".into(),
            ));
        }
        let expr = parse_expression(rest)?;
        let expanded = expand(&expr);
        let mut steps = vec![
            format!("Original expression: {expr}."),
            "Apply the distributive law and collect like terms.".into(),
        ];
        if expanded == expr {
            steps.push("The expression is already expanded.".into());
        } else {
            steps.push(format!("Expanded expression: {expanded}."));
        }
        return Ok(Some(CalcResult::new(
            "Expanded form",
            format!("expand({expr})"),
            vec![expanded.to_string()],
            steps,
            Vec::new(),
        )));
    }
    if let Some(rest) = strip_command(text, "simplify") {
        if rest.is_empty() {
            return Err(CalcError::InvalidInput(
                "simplify needs an expression".into(),
            ));
        }
        let expr = parse_expression(rest)?;
        let simplified = simplify_flat_polynomial(&expr);
        let steps = vec![
            format!("Original expression: {expr}."),
            "Cancel zeros and ones, fold numbers, combine like terms and collect a flat polynomial where possible.".into(),
        ];
        return Ok(Some(CalcResult::new(
            "Simplified form",
            format!("simplify({expr})"),
            vec![simplified.to_string()],
            steps,
            Vec::new(),
        )));
    }
    for keyword in ["factorise", "factorize", "factor"] {
        if let Some(rest) = strip_command(text, keyword) {
            if rest.is_empty() {
                return Err(CalcError::InvalidInput(
                    "factor needs an integer or a polynomial, for example 'factor 360' or 'factor x^2 - 1'".into(),
                ));
            }
            let expr = parse_expression(rest)?;
            let vars = non_constant_vars(&expr);
            if vars.is_empty() {
                if let Ok(value) = eval(&expr, &Context::new()) {
                    if let Some(n) = value.as_i128() {
                        return prime_factorization_result(n).map(Some);
                    }
                }
            }
            let var = choose_variable(&expr, "x");
            let result = factor_polynomial(&expr, &var)?;
            let mut steps = vec![format!("Factor {expr} with respect to {var}.")];
            steps.extend(result.steps.clone());
            return Ok(Some(CalcResult::new(
                "Factored form",
                format!("factor({expr})"),
                vec![result.factored.to_string()],
                steps,
                result.notes,
            )));
        }
    }
    Ok(None)
}

// ---------------------------------------------------------------------------
// Plain evaluation

fn evaluate_generic(text: &str) -> Result<CalcResult> {
    let expr = parse_expression(text).map_err(|e| match e {
        CalcError::Parse(msg) => CalcError::Parse(format!("{msg} (while reading '{text}')")),
        other => other,
    })?;
    let value = eval(&expr, &Context::new())?;
    let kind = if value.is_exact() {
        "Exact result"
    } else {
        "Numerical result"
    };
    let mut notes = Vec::new();
    if let Some(r) = value.as_rational() {
        if r.denominator() != 1 {
            notes.push(
                "The fraction is exact; its decimal form is an approximation when non-terminating."
                    .into(),
            );
        }
    }
    Ok(CalcResult::new(
        kind,
        expr.to_string(),
        value.answer_lines(),
        vec![format!("Interpreted as: {expr}.")],
        notes,
    ))
}
