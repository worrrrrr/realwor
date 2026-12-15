//! 64-bit primality testing (deterministic Miller–Rabin), Pollard's rho
//! factorization and prime helpers.

use crate::CalcError;

fn gcd_u64(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

fn mul_mod(a: u64, b: u64, m: u64) -> u64 {
    ((a as u128 * b as u128) % m as u128) as u64
}

fn add_mod(a: u64, b: u64, m: u64) -> u64 {
    ((a as u128 + b as u128) % m as u128) as u64
}

fn pow_mod(mut base: u64, mut exponent: u64, m: u64) -> u64 {
    let mut result = 1u64 % m;
    base %= m;
    while exponent > 0 {
        if exponent & 1 == 1 {
            result = mul_mod(result, base, m);
        }
        exponent >>= 1;
        if exponent > 0 {
            base = mul_mod(base, base, m);
        }
    }
    result
}

/// Deterministic Miller–Rabin for all 64-bit integers.
pub fn is_prime(n: u64) -> bool {
    if n < 2 {
        return false;
    }
    for p in [2u64, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37] {
        if n % p == 0 {
            return n == p;
        }
    }
    let mut d = n - 1;
    let s = d.trailing_zeros();
    d >>= s;
    // Deterministic bases for n < 2^64.
    for a in [2u64, 325, 9375, 28178, 450775, 9780504, 1795265022] {
        if a % n == 0 {
            continue;
        }
        let mut x = pow_mod(a % n, d, n);
        if x == 1 || x == n - 1 {
            continue;
        }
        let mut composite = true;
        for _ in 1..s {
            x = mul_mod(x, x, n);
            if x == n - 1 {
                composite = false;
                break;
            }
        }
        if composite {
            return false;
        }
    }
    true
}

fn next_random(state: &mut u64) -> u64 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *state = x;
    x
}

fn pollard_rho(n: u64) -> u64 {
    if n % 2 == 0 {
        return 2;
    }
    if n % 3 == 0 {
        return 3;
    }
    let mut state = n ^ 0x9e37_79b9_7f4a_7c15 | 1;
    loop {
        let c = next_random(&mut state) % (n - 1) + 1;
        let mut x = next_random(&mut state) % (n - 2) + 2;
        let mut y = x;
        let mut d = 1u64;
        let f = |v: u64| add_mod(mul_mod(v, v, n), c, n);
        while d == 1 {
            x = f(x);
            y = f(f(y));
            let diff = x.abs_diff(y);
            d = gcd_u64(diff, n);
        }
        if d != n {
            return d;
        }
    }
}

fn factor_rec(n: u64, out: &mut Vec<u64>) {
    if n == 1 {
        return;
    }
    if is_prime(n) {
        out.push(n);
        return;
    }
    let d = pollard_rho(n);
    factor_rec(d, out);
    factor_rec(n / d, out);
}

/// Prime factorization of `n` (for `n >= 2`) as sorted `(prime, exponent)`.
pub fn factor_integer(n: u64) -> Vec<(u64, u32)> {
    if n < 2 {
        return Vec::new();
    }
    let mut factors = Vec::new();
    factor_rec(n, &mut factors);
    factors.sort_unstable();
    let mut grouped: Vec<(u64, u32)> = Vec::new();
    for p in factors {
        if let Some(last) = grouped.last_mut() {
            if last.0 == p {
                last.1 += 1;
                continue;
            }
        }
        grouped.push((p, 1));
    }
    grouped
}

/// Format a prime factorization as `2^3 × 3^2 × 5`.
pub fn format_factorization(factors: &[(u64, u32)]) -> String {
    if factors.is_empty() {
        return "1".into();
    }
    factors
        .iter()
        .map(|(p, e)| {
            if *e == 1 {
                p.to_string()
            } else {
                format!("{p}^{e}")
            }
        })
        .collect::<Vec<_>>()
        .join(" × ")
}

/// The smallest prime strictly greater than `n`.
pub fn next_prime(n: u64) -> Option<u64> {
    if n < 2 {
        return Some(2);
    }
    let mut candidate = n.checked_add(1)?;
    if candidate > 2 && candidate % 2 == 0 {
        candidate = candidate.checked_add(1)?;
    }
    loop {
        if is_prime(candidate) {
            return Some(candidate);
        }
        candidate = candidate.checked_add(2)?;
    }
}

/// Factor an arbitrary-precision integer input (restricted to `|n| <= u64::MAX`).
pub fn factor_i128(n: i128) -> Result<(bool, Vec<(u64, u32)>), CalcError> {
    let magnitude = n.unsigned_abs();
    if magnitude > u64::MAX as u128 {
        return Err(CalcError::Unsupported(
            "prime factorization supports integers up to 2^64 − 1".into(),
        ));
    }
    Ok((n < 0, factor_integer(magnitude as u64)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primality_small_and_large() {
        assert!(!is_prime(0));
        assert!(!is_prime(1));
        assert!(is_prime(2));
        assert!(is_prime(97));
        assert!(!is_prime(561)); // Carmichael number
        assert!(!is_prime(1_000_000_007 * 1_000_000_009));
        assert!(is_prime(1_000_000_007));
        assert!(is_prime((1u64 << 61) - 1)); // Mersenne prime
        assert!(!is_prime(u64::MAX));
    }

    #[test]
    fn factorization() {
        assert_eq!(factor_integer(360), vec![(2, 3), (3, 2), (5, 1)]);
        assert_eq!(factor_integer(97), vec![(97, 1)]);
        assert_eq!(factor_integer(1), vec![]);
        assert_eq!(factor_integer(4), vec![(2, 2)]);
        assert_eq!(
            factor_integer(1_000_000_007 * 1_000_000_009),
            vec![(1_000_000_007, 1), (1_000_000_009, 1)]
        );
        assert_eq!(format_factorization(&factor_integer(360)), "2^3 × 3^2 × 5");
    }

    #[test]
    fn next_prime_helper() {
        assert_eq!(next_prime(0), Some(2));
        assert_eq!(next_prime(2), Some(3));
        assert_eq!(next_prime(100), Some(101));
        assert_eq!(next_prime(1_000_000_006), Some(1_000_000_007));
    }
}
