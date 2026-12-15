use calc::{calculate, CalcError};

fn result(query: &str) -> calc::CalcResult {
    calculate(query).unwrap_or_else(|e| panic!("query '{query}' failed: {e}"))
}

fn answer(query: &str) -> String {
    result(query).answer_text()
}

#[test]
fn arithmetic_and_natural_language() {
    assert_eq!(answer("What is 1/3 + 1/4?"), "7/12\n≈ 0.583333333333");
    assert_eq!(answer("2 + 3 * 4"), "14");
    assert_eq!(answer("what is 2 plus 3 times 4?"), "14");
    assert_eq!(answer("2^10"), "1024");
    assert_eq!(answer("50%"), "0.5");
    assert_eq!(answer("sqrt(16)"), "4");
    assert_eq!(answer("sin(pi/2)"), "1");
    assert_eq!(answer("5!"), "120");
    assert_eq!(result("2 + 3 * 4").input, "2 + 3 * 4");
    assert_eq!(result("1,000 + 2,500").answer[0], "3500");
}

#[test]
fn percentages() {
    assert_eq!(answer("what is 15% of 250?"), "37.5");
    assert_eq!(answer("15 percent of 250"), "37.5");
    assert_eq!(answer("increase 200 by 15%"), "230");
    assert_eq!(answer("200 increased by 15%"), "230");
    assert_eq!(answer("decrease 200 by 15%"), "170");
    assert_eq!(answer("200 decreased by 15%"), "170");
    let r = result("15% of 250");
    assert_eq!(r.kind, "Percentage");
    assert!(!r.steps.is_empty());
}

#[test]
fn unit_conversions() {
    let r = result("convert 10 km to miles");
    assert_eq!(r.kind, "Unit conversion");
    assert_eq!(r.answer[0], "10 km = 6.213711922373 mi");
    assert_eq!(result("100 c to f").answer[0], "100 °C = 212 °F");
    assert_eq!(result("32 f to c").answer[0], "32 °F = 0 °C");
    assert_eq!(result("10 m/s to km/h").answer[0], "10 m/s = 36 km/h");
    assert_eq!(result("1 km to m").answer[0], "1 km = 1000 m");
    assert_eq!(result("5 kg to lbs").answer[0], "5 kg = 11.023113109244 lb");
    assert_eq!(result("what is 10 km in miles?").kind, "Unit conversion");
    assert_eq!(
        result("how many km in 10 miles?").answer[0],
        "10 mi = 16.09344 km"
    );
    assert_eq!(
        result("convert 1 GiB to MB").answer[0],
        "1 GiB = 1073.741824 MB"
    );
    assert_eq!(result("1 acre to m2").answer[0], "1 acre = 4046.8564224 m²");
    assert_eq!(
        result("180 deg to rad").answer[0],
        "180 ° = 3.14159265359 rad"
    );
    assert!(matches!(
        calculate("10 kg to miles"),
        Err(CalcError::UnitMismatch(_))
    ));
    assert!(matches!(
        calculate("convert 10 km to furlongs"),
        Err(CalcError::InvalidUnit(_))
    ));
    assert!(matches!(
        calculate("10 furlongs to km"),
        Err(CalcError::InvalidUnit(_))
    ));
}

#[test]
fn derivatives() {
    assert_eq!(answer("what is the derivative of x^2?"), "2x");
    assert_eq!(answer("d/dx (x^3 - 2x)"), "3x^2 - 2");
    assert_eq!(
        answer("derivative of x^2 * sin(x)"),
        "2 * x * sin(x) + x^2 * cos(x)"
    );
    assert_eq!(answer("differentiate sin(x) with respect to x"), "cos(x)");
    assert_eq!(answer("second derivative of x^3"), "6x");
    assert_eq!(answer("derivative of t^2"), "2t");
    assert_eq!(result("d/dx (x^2 + 1)^3").answer[0], "6 * x * (x^2 + 1)^2");
    assert_eq!(answer("derivative of ln(x^2 + 1)"), "2x / (x^2 + 1)");
    assert_eq!(answer("d/dx x^x"), "x^x * (ln(x) + 1)");
    assert!(calculate("d/dx floor(x)").is_err());
}

#[test]
fn integrals() {
    let r = result("integral of x^2 dx");
    assert_eq!(r.kind, "Indefinite integral");
    assert_eq!(r.answer[0], "1/3 * x^3 + C");
    assert_eq!(answer("integrate sin(2x) dx"), "-cos(2x) / 2 + C");
    assert_eq!(answer("what is the integral of cos(x) dx?"), "sin(x) + C");
    let r = result("integrate x^2 from 0 to 1");
    assert_eq!(r.kind, "Definite integral");
    assert_eq!(r.answer, vec!["1/3", "≈ 0.333333333333"]);
    let r = result("integral of sin(x) dx from 0 to pi");
    assert_eq!(r.answer[0], "2");
    assert!(r.steps.iter().any(|s| s.contains("F(3.14159")));
    let r = result("integrate exp(-x^2) from 0 to 1");
    assert!(r.answer[0].starts_with("≈ 0.74682413"), "{:?}", r.answer);
    assert!(r
        .notes
        .iter()
        .any(|n| n.to_lowercase().contains("quadrature")));
    assert_eq!(result("integral from 0 to 1 of x^2 dx").answer[0], "1/3");
    assert_eq!(result("integrate from 0 to 1 of x^2 dx").answer[0], "1/3");
    assert!(calculate("integrate sin(x^2) dx").is_err());
}

#[test]
fn equation_solving() {
    let r = result("solve x^2 - 5x + 6 = 0");
    assert_eq!(r.kind, "Equation solutions");
    assert_eq!(r.answer, vec!["x = 2", "x = 3"]);
    assert_eq!(result("solve x^2 + 1 = 0").answer, vec!["x = i", "x = -i"]);
    assert_eq!(
        result("solve x^2 + 2x + 5 = 0").answer,
        vec!["x = -1 + 2i", "x = -1 - 2i"]
    );
    assert_eq!(result("solve for y: 2y + 3 = 7").answer, vec!["y = 2"]);
    assert_eq!(result("2x + 3 = 7 for x").answer, vec!["x = 2"]);
    assert_eq!(result("x^2 = 4").answer, vec!["x = -2", "x = 2"]);
    assert_eq!(
        result("solve x^2 - 2x + 1 = 0").answer,
        vec!["x = 1 (multiplicity 2)"]
    );
    assert_eq!(
        result("solve x^3 - 6x^2 + 11x - 6 = 0").answer,
        vec!["x = 1", "x = 2", "x = 3"]
    );
    let r = result("solve x^3 - 1 = 0");
    assert_eq!(r.answer.len(), 3);
    assert!(r.answer.iter().any(|a| a.starts_with("x = 1")));
    assert!(r.answer.iter().any(|a| a.contains('i')));
    let r = result("solve x^5 - x - 1 = 0");
    assert_eq!(r.answer.len(), 5);
    assert!(r.answer.iter().any(|a| a.starts_with("x = 1.16730")));
    let r = result("solve x^2 = 2pi");
    assert!(r.answer[0].starts_with("x = -2.5066"), "{:?}", r.answer);
    assert!(result("1 + 1 = 2").answer[0].starts_with("True"));
    assert!(result("1 + 1 = 3").answer[0].starts_with("False"));
    assert!(calculate("solve x^2 = y for x").is_err());
    assert!(calculate("solve sin(x) = 0").is_err());
    assert!(result("solve for x: 1 = 1").answer[0].contains("identity"));
    assert!(result("solve for x: 1 = 2").answer[0].contains("No solution"));
}

#[test]
fn expand_simplify_factor() {
    assert_eq!(answer("expand (x + 1)^3"), "x^3 + 3x^2 + 3x + 1");
    assert_eq!(answer("expand (x + y)^2"), "x^2 + 2 * x * y + y^2");
    assert_eq!(answer("expand (x - 1)(x + 1)"), "x^2 - 1");
    assert_eq!(answer("simplify 2x + 3x"), "5x");
    assert_eq!(answer("simplify 2(x + 1)"), "2(x + 1)");
    assert_eq!(answer("factor x^2 - 5x + 6"), "(x - 2) * (x - 3)");
    assert_eq!(answer("factor x^2 - 1"), "(x - 1) * (x + 1)");
    assert_eq!(answer("factorise x^3 - 1"), "(x - 1) * (x^2 + x + 1)");
    assert_eq!(answer("factor 2x^2 - 2"), "2 * (x - 1) * (x + 1)");
    assert_eq!(answer("factor x^2 + 1"), "x^2 + 1");
    assert!(calculate("factor sin(x)").is_err());
}

#[test]
fn number_theory_queries() {
    assert_eq!(answer("factor 360"), "360 = 2^3 × 3^2 × 5");
    assert_eq!(answer("prime factorization of 97"), "97 = 97");
    assert_eq!(result("factor -12").answer[0], "-12 = -1 × 2^2 × 3");
    assert_eq!(result("is 97 prime?").answer[0], "97 is prime.");
    assert_eq!(result("is 97 a prime number?").answer[0], "97 is prime.");
    assert_eq!(result("is 561 prime?").answer[0], "561 is not prime.");
    assert_eq!(result("is 1 prime?").answer[0], "1 is not prime.");
    assert_eq!(result("is -7 prime?").answer[0], "-7 is not prime.");
    assert_eq!(
        result("is 1000000007 prime?").answer[0],
        "1000000007 is prime."
    );
    assert_eq!(
        result("next prime after 100").answer[0],
        "The next prime after 100 is 101."
    );
    assert_eq!(result("gcd of 12 and 18").answer[0], "6");
    assert_eq!(result("lcm of 4, 6, 8").answer[0], "24");
    assert_eq!(
        result("greatest common divisor of 48 and 180").answer[0],
        "12"
    );
    assert_eq!(result("gcd(12, 18)").answer[0], "6");
    assert_eq!(result("fibonacci 20").answer[0], "6765");
    assert_eq!(result("fibonacci(20)").answer[0], "6765");
    assert_eq!(
        result("factor 0").answer[0],
        "0 has no prime factorization."
    );
    assert_eq!(result("factor 1").answer[0], "1 has no prime factors.");
}

#[test]
fn statistics() {
    assert_eq!(answer("mean of 1, 2, 3, 4"), "2.5");
    assert_eq!(answer("average of 1, 2, 3"), "2");
    assert_eq!(answer("median of 1, 2, 3, 100"), "2.5");
    assert_eq!(answer("sum of 1, 2, 3"), "6");
    assert_eq!(answer("mean(1, 2, 3)"), "2");
    let r = result("standard deviation of 1, 2, 3, 4");
    assert_eq!(r.answer[0], "1.11803398875");
    let r = result("variance of 1, 2, 3, 4");
    assert_eq!(r.answer[0], "1.25");
    assert!(result("median of 1, 2, 3, 100").notes.is_empty());
}

#[test]
fn errors_are_explicit() {
    assert!(calculate("").is_err());
    assert!(calculate("   ").is_err());
    assert!(matches!(
        calculate("x + 1"),
        Err(CalcError::UnknownVariable(_))
    ));
    assert!(matches!(calculate("1/0"), Err(CalcError::DivisionByZero)));
    assert!(calculate("(((").is_err());
    assert!(calculate("solve").is_err());
    assert!(calculate("integrate").is_err());
    assert!(calculate("expand").is_err());
    assert!(calculate("convert 10 km").is_err());
}
