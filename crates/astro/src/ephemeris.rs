//! Low-precision geocentric positions of the Sun, Moon and planets.
//!
//! Sun: Meeus low-accuracy apparent longitude. Moon: Schlyter's truncated
//! series with the main perturbations. Planets: JPL approximate Keplerian
//! elements (1800–2050) and a two-body solve. Angles are tropical degrees of
//! date unless stated otherwise.

use crate::time::CivilDateTime;
use crate::{AstroError, Result};
use std::f64::consts::PI;

pub const DEG: f64 = PI / 180.0;
pub const J2000: f64 = 2_451_545.0;

/// Normalise an angle to `[0, 360)`.
pub fn norm360(x: f64) -> f64 {
    let r = x % 360.0;
    if r < 0.0 {
        r + 360.0
    } else {
        r
    }
}

/// Normalise an angle to `[-180, 180)`.
pub fn norm180(x: f64) -> f64 {
    let r = norm360(x + 180.0) - 180.0;
    if r >= 180.0 {
        r - 360.0
    } else {
        r
    }
}

/// Signed angular difference `a - b` in `[-180, 180)`.
pub fn angle_difference(a: f64, b: f64) -> f64 {
    norm180(a - b)
}

/// Mean obliquity of the ecliptic in degrees.
pub fn mean_obliquity(jd: f64) -> f64 {
    let t = (jd - J2000) / 36_525.0;
    23.439_291_111 - 0.013_004_166_7 * t - 1.666_7e-7 * t * t + 5.027_8e-7 * t * t * t
}

/// Greenwich Mean Sidereal Time in degrees.
pub fn gmst_deg(jd: f64) -> f64 {
    let t = (jd - J2000) / 36_525.0;
    norm360(
        280.460_618_37 + 360.985_647_366_29 * (jd - J2000) + 0.000_387_933 * t * t
            - t * t * t / 38_710_000.0,
    )
}

/// Local Apparent (mean) Sidereal Time in degrees.
pub fn lst_deg(jd: f64, longitude_east: f64) -> f64 {
    norm360(gmst_deg(jd) + longitude_east)
}

/// Mean longitude of the Sun (degrees).
pub fn sun_mean_longitude(jd: f64) -> f64 {
    let t = (jd - J2000) / 36_525.0;
    norm360(280.466_46 + 36_000.769_83 * t + 0.000_303_2 * t * t)
}

/// Apparent geocentric tropical longitude of the Sun (degrees).
pub fn sun_longitude(jd: f64) -> f64 {
    let t = (jd - J2000) / 36_525.0;
    let l0 = sun_mean_longitude(jd);
    let m = 357.529_11 + 35_999.050_29 * t - 0.000_153_7 * t * t;
    let m_rad = m * DEG;
    let c = (1.914_602 - 0.004_817 * t - 0.000_014 * t * t) * m_rad.sin()
        + (0.019_993 - 0.000_101 * t) * (2.0 * m_rad).sin()
        + 0.000_289 * (3.0 * m_rad).sin();
    let true_long = l0 + c;
    let omega = 125.04 - 1934.136 * t;
    norm360(true_long - 0.005_69 - 0.004_78 * (omega * DEG).sin())
}

/// Right ascension of the Sun (degrees) from its apparent longitude.
pub fn sun_right_ascension(jd: f64) -> f64 {
    let lambda = sun_longitude(jd) * DEG;
    let t = (jd - J2000) / 36_525.0;
    let omega = 125.04 - 1934.136 * t;
    let eps = (mean_obliquity(jd) + 0.002_56 * (omega * DEG).cos()) * DEG;
    norm360((eps.cos() * lambda.sin()).atan2(lambda.cos()) / DEG)
}

/// Equation of time in minutes (apparent solar time minus mean solar time).
pub fn equation_of_time_minutes(jd: f64) -> f64 {
    let l0 = sun_mean_longitude(jd);
    let ra = sun_right_ascension(jd);
    // Standard low-precision expression; the nutation term is below a second.
    4.0 * (l0 - 0.005_718_3 - ra)
}

/// Solve the equation of the centre for eccentric anomaly, returning degrees.
fn eccentric_anomaly_deg(mean_anomaly_deg: f64, e: f64) -> f64 {
    let m = norm360(mean_anomaly_deg) * DEG;
    let mut ea = m + e * m.sin();
    for _ in 0..20 {
        let delta = (ea - e * ea.sin() - m) / (1.0 - e * ea.cos());
        ea -= delta;
        if delta.abs() < 1e-13 {
            break;
        }
    }
    ea / DEG
}

/// The eleven bodies exposed by the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Body {
    Sun,
    Moon,
    Mercury,
    Venus,
    Mars,
    Jupiter,
    Saturn,
    Uranus,
    Neptune,
    Pluto,
    NorthNode,
}

impl Body {
    /// Order used by Western charts (North Node last).
    pub const ALL: [Body; 11] = [
        Body::Sun,
        Body::Moon,
        Body::Mercury,
        Body::Venus,
        Body::Mars,
        Body::Jupiter,
        Body::Saturn,
        Body::Uranus,
        Body::Neptune,
        Body::Pluto,
        Body::NorthNode,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Body::Sun => "Sun",
            Body::Moon => "Moon",
            Body::Mercury => "Mercury",
            Body::Venus => "Venus",
            Body::Mars => "Mars",
            Body::Jupiter => "Jupiter",
            Body::Saturn => "Saturn",
            Body::Uranus => "Uranus",
            Body::Neptune => "Neptune",
            Body::Pluto => "Pluto",
            Body::NorthNode => "North Node",
        }
    }
}

/// Apparent geocentric longitude of the North Node (mean lunar node).
pub fn mean_node_longitude(jd: f64) -> f64 {
    let t = (jd - J2000) / 36_525.0;
    norm360(125.044_547_9 - 1934.136_289_1 * t + 0.002_075_4 * t * t + t * t * t / 467_441.0)
}

/// Geocentric tropical longitude of the Moon using Schlyter's series.
pub fn moon_longitude(jd: f64) -> f64 {
    let d = jd - 2_451_543.5;
    // Orbital elements (degrees / Earth radii).
    let n = 125.122_8 - 0.052_953_808_3 * d;
    let i = 5.145_4;
    let w = 318.063_4 + 0.164_357_322_3 * d;
    let a = 60.266_6;
    let e = 0.054_900;
    let m = 115.365_4 + 13.064_992_950_9 * d;

    // Sun's mean elements, needed for the perturbations.
    let ws = 282.940_4 + 4.709_35e-5 * d;
    let ms = 356.047_0 + 0.985_600_258_5 * d;
    let ls = norm360(ms + ws);

    let ea = eccentric_anomaly_deg(m, e) * DEG;
    let xv = a * (ea.cos() - e);
    let yv = a * (1.0 - e * e).sqrt() * ea.sin();
    let v = yv.atan2(xv) / DEG;
    let r = (xv * xv + yv * yv).sqrt();

    let (nn, ii, vw) = (n * DEG, i * DEG, (v + w) * DEG);
    let xh = r * (nn.cos() * vw.cos() - nn.sin() * vw.sin() * ii.cos());
    let yh = r * (nn.sin() * vw.cos() + nn.cos() * vw.sin() * ii.cos());
    let zh = r * vw.sin() * ii.sin();

    let mut lon = yh.atan2(xh) / DEG;
    let mut lat = zh.atan2((xh * xh + yh * yh).sqrt()) / DEG;

    let lm = norm360(n + w + m);
    let d_arg = norm360(lm - ls) * DEG;
    let f = norm360(lm - n) * DEG;
    let mm = norm360(m) * DEG;
    let ms_rad = norm360(ms) * DEG;

    lon += -1.274 * (mm - 2.0 * d_arg).sin() + 0.658 * (2.0 * d_arg).sin()
        - 0.186 * ms_rad.sin()
        - 0.059 * (2.0 * mm - 2.0 * d_arg).sin()
        - 0.057 * (mm - 2.0 * d_arg + ms_rad).sin()
        + 0.053 * (mm + 2.0 * d_arg).sin()
        + 0.046 * (2.0 * d_arg - ms_rad).sin()
        + 0.041 * (mm - ms_rad).sin()
        - 0.035 * d_arg.sin()
        - 0.031 * (mm + ms_rad).sin()
        - 0.015 * (2.0 * f - 2.0 * d_arg).sin()
        + 0.011 * (mm - 4.0 * d_arg).sin();

    lat += -0.173 * (f - 2.0 * d_arg).sin()
        - 0.055 * (mm - f - 2.0 * d_arg).sin()
        - 0.046 * (mm + f - 2.0 * d_arg).sin()
        + 0.033 * (f + 2.0 * d_arg).sin()
        + 0.017 * (2.0 * mm + f).sin();

    // The latitude is not needed by the chart engines, but keeping the
    // calculation documents the full vector. (No output dependency.)
    let _ = lat;
    norm360(lon)
}

/// Keplerian elements for one planet at a given Julian century T.
struct Elements {
    a: f64,
    e: f64,
    i: f64,
    l: f64,
    peri: f64,
    node: f64,
}

fn planet_elements(body: Body, t: f64) -> Option<Elements> {
    // Each row: a0, adot, e0, edot, i0, idot, L0, ldot, peri0, peridot, node0, nodedot
    // (angles in degrees, rates per Julian century).
    let row: [f64; 12] = match body {
        Body::Mercury => [
            0.387_099_27,
            0.000_000_37,
            0.205_635_93,
            0.000_019_06,
            7.004_979_02,
            -0.005_947_49,
            252.250_323_50,
            149_472.674_111_75,
            77.457_796_28,
            0.160_476_89,
            48.330_765_93,
            -0.125_340_81,
        ],
        Body::Venus => [
            0.723_335_66,
            0.000_003_90,
            0.006_776_72,
            -0.000_041_07,
            3.394_676_05,
            -0.000_788_90,
            181.979_099_50,
            58_517.815_387_29,
            131.602_467_18,
            0.002_683_29,
            76.679_842_55,
            -0.277_694_18,
        ],
        // Earth–Moon barycentre
        Body::Sun => [
            1.000_002_61,
            0.000_005_62,
            0.016_711_23,
            -0.000_043_92,
            -0.000_015_31,
            -0.012_946_68,
            100.464_571_66,
            35_999.372_449_81,
            102.937_681_93,
            0.323_273_64,
            0.0,
            0.0,
        ],
        Body::Mars => [
            1.523_710_34,
            0.000_018_47,
            0.093_394_10,
            0.000_078_82,
            1.849_691_42,
            -0.008_131_31,
            -4.553_432_05,
            19_140.302_684_99,
            -23.943_629_59,
            0.444_410_88,
            49.559_538_91,
            -0.292_573_43,
        ],
        Body::Jupiter => [
            5.202_887_00,
            -0.000_116_07,
            0.048_386_24,
            -0.000_132_53,
            1.304_396_95,
            -0.001_837_14,
            34.396_440_51,
            3034.746_127_75,
            14.728_479_83,
            0.212_526_68,
            100.473_909_09,
            0.204_691_06,
        ],
        Body::Saturn => [
            9.536_675_94,
            -0.001_250_60,
            0.053_861_79,
            -0.000_509_91,
            2.485_991_87,
            0.001_936_09,
            49.954_244_23,
            1222.493_622_01,
            92.598_878_31,
            -0.418_972_16,
            113.662_424_48,
            -0.288_677_94,
        ],
        Body::Uranus => [
            19.189_164_64,
            -0.001_961_76,
            0.047_257_44,
            -0.000_043_97,
            0.772_637_83,
            -0.002_429_39,
            313.238_104_51,
            428.482_027_85,
            170.954_276_30,
            0.408_052_81,
            74.016_925_03,
            0.042_405_89,
        ],
        Body::Neptune => [
            30.069_922_76,
            0.000_262_91,
            0.008_590_48,
            0.000_051_05,
            1.770_043_47,
            0.000_353_72,
            -55.120_029_69,
            218.459_453_25,
            44.964_762_27,
            -0.322_414_64,
            131.784_225_74,
            -0.005_086_64,
        ],
        Body::Pluto => [
            39.482_116_75,
            -0.000_315_96,
            0.248_827_30,
            0.000_051_70,
            17.140_012_06,
            0.000_048_18,
            238.929_038_33,
            145.207_805_15,
            224.068_916_29,
            -0.040_629_42,
            110.303_936_84,
            -0.011_834_82,
        ],
        _ => return None,
    };
    Some(Elements {
        a: row[0] + row[1] * t,
        e: row[2] + row[3] * t,
        i: row[4] + row[5] * t,
        l: row[6] + row[7] * t,
        peri: row[8] + row[9] * t,
        node: row[10] + row[11] * t,
    })
}

/// Heliocentric ecliptic rectangular coordinates in AU.
fn heliocentric(body: Body, jd: f64) -> Result<[f64; 3]> {
    let t = (jd - J2000) / 36_525.0;
    let el = planet_elements(body, t)
        .ok_or_else(|| AstroError::Unsupported(format!("no elements for {}", body.name())))?;
    let m = el.l - el.peri;
    let w = el.peri - el.node;
    let ea = eccentric_anomaly_deg(m, el.e) * DEG;
    let xv = el.a * (ea.cos() - el.e);
    let yv = el.a * (1.0 - el.e * el.e).sqrt() * ea.sin();
    let v = yv.atan2(xv);
    let r = (xv * xv + yv * yv).sqrt();
    let (nn, ii, vw) = (el.node * DEG, el.i * DEG, v + w * DEG);
    let vector = [
        r * (nn.cos() * vw.cos() - nn.sin() * vw.sin() * ii.cos()),
        r * (nn.sin() * vw.cos() + nn.cos() * vw.sin() * ii.cos()),
        r * vw.sin() * ii.sin(),
    ];
    Ok(apply_outer_planet_perturbations(body, jd, vector))
}

fn mean_anomaly_deg(body: Body, jd: f64) -> Option<f64> {
    let t = (jd - J2000) / 36_525.0;
    planet_elements(body, t).map(|el| el.l - el.peri)
}

/// Low-order Jupiter–Saturn–Uranus mutual perturbations (after Schlyter),
/// applied to heliocentric vectors before subtracting the Earth's vector.
fn apply_outer_planet_perturbations(body: Body, jd: f64, vector: [f64; 3]) -> [f64; 3] {
    if !matches!(body, Body::Jupiter | Body::Saturn | Body::Uranus) {
        return vector;
    }
    let (Some(mj), Some(ms), Some(mu)) = (
        mean_anomaly_deg(Body::Jupiter, jd),
        mean_anomaly_deg(Body::Saturn, jd),
        mean_anomaly_deg(Body::Uranus, jd),
    ) else {
        return vector;
    };
    let sin_deg = |x: f64| (x * DEG).sin();
    let cos_deg = |x: f64| (x * DEG).cos();
    let (dlon, dlat) = match body {
        Body::Jupiter => (
            -0.332 * sin_deg(2.0 * mj - 5.0 * ms - 67.6)
                - 0.056 * sin_deg(2.0 * mj - 2.0 * ms + 21.0)
                + 0.042 * sin_deg(3.0 * mj - 5.0 * ms + 21.0)
                - 0.036 * sin_deg(mj - 2.0 * ms)
                + 0.022 * cos_deg(mj - ms)
                + 0.023 * sin_deg(2.0 * mj - 3.0 * ms + 52.0)
                - 0.016 * sin_deg(mj - 5.0 * ms - 69.0),
            0.0,
        ),
        Body::Saturn => (
            0.812 * sin_deg(2.0 * mj - 5.0 * ms - 67.6)
                - 0.229 * cos_deg(2.0 * mj - 4.0 * ms - 2.0)
                + 0.119 * sin_deg(mj - 2.0 * ms - 3.0)
                + 0.046 * sin_deg(2.0 * mj - 6.0 * ms - 69.0)
                + 0.014 * sin_deg(mj - 3.0 * ms + 32.0),
            -0.020 * cos_deg(2.0 * mj - 4.0 * ms - 2.0)
                + 0.018 * sin_deg(2.0 * mj - 6.0 * ms - 49.0),
        ),
        Body::Uranus => (
            0.040 * sin_deg(ms - 2.0 * mu + 6.0) + 0.035 * sin_deg(ms - 3.0 * mu + 33.0)
                - 0.015 * sin_deg(mj - mu + 20.0),
            0.0,
        ),
        _ => (0.0, 0.0),
    };
    if dlon == 0.0 && dlat == 0.0 {
        return vector;
    }
    let [x, y, z] = vector;
    let r = (x * x + y * y + z * z).sqrt();
    if r == 0.0 {
        return vector;
    }
    let lon = y.atan2(x) + dlon * DEG;
    let lat = (z / r).clamp(-1.0, 1.0).asin() + dlat * DEG;
    [
        r * lat.cos() * lon.cos(),
        r * lat.cos() * lon.sin(),
        r * lat.sin(),
    ]
}

/// Geocentric tropical longitude for a body at a Julian Day (UT).
pub fn body_longitude(body: Body, jd: f64) -> f64 {
    match body {
        Body::Sun => sun_longitude(jd),
        Body::Moon => moon_longitude(jd),
        Body::NorthNode => mean_node_longitude(jd),
        _ => {
            let earth = heliocentric(Body::Sun, jd).expect("Earth elements are defined");
            let p = heliocentric(body, jd).expect("planet elements are defined");
            let x = p[0] - earth[0];
            let y = p[1] - earth[1];
            norm360(y.atan2(x) / DEG)
        }
    }
}

/// Daily motion in longitude (degrees/day, wrapped to ±180).
pub fn body_speed(body: Body, jd: f64) -> f64 {
    match body {
        // The Moon is fast; a one-day symmetric difference would wrap only for
        // very fast motion, so use a shorter interval for it.
        Body::Moon => angle_difference(moon_longitude(jd + 0.25), moon_longitude(jd - 0.25)) / 0.5,
        _ => angle_difference(
            body_longitude(body, jd + 0.5),
            body_longitude(body, jd - 0.5),
        ),
    }
}

pub fn is_retrograde(body: Body, jd: f64) -> bool {
    body_speed(body, jd) < 0.0
}

/// Solve for the JD near `approx_jd` at which the apparent solar longitude
/// equals `target_deg`. Uses Newton iteration (the Sun moves ~0.9856°/day).
pub fn solve_solar_longitude(target_deg: f64, approx_jd: f64) -> f64 {
    let mut jd = approx_jd;
    for _ in 0..20 {
        let diff = norm180(sun_longitude(jd) - target_deg);
        if diff.abs() < 1e-10 {
            break;
        }
        jd -= diff / 0.985_647_36;
    }
    jd
}

/// JD of the solar term with longitude `target_deg` in the "Li Chun year"
/// beginning at 315° in February of `year`. Terms from 315° through 300° map
/// to February of `year` through the following January.
pub fn solar_term_jd(year: i32, target_deg: f64) -> f64 {
    let offset_days = norm360(target_deg - 315.0) / 360.0 * 365.242_2;
    let feb4 = CivilDateTime::new(year, 2, 4, 0, 0, 0.0)
        .expect("valid date")
        .jd();
    solve_solar_longitude(target_deg, feb4 + offset_days)
}

/// JD of Li Chun (solar longitude 315°) for a Gregorian year.
pub fn li_chun_jd(year: i32) -> f64 {
    solar_term_jd(year, 315.0)
}

/// Ascendant in tropical ecliptic degrees.
pub fn ascendant(jd: f64, latitude: f64, longitude_east: f64) -> Result<f64> {
    validate_geo(latitude, longitude_east)?;
    let theta = lst_deg(jd, longitude_east) * DEG;
    let eps = mean_obliquity(jd) * DEG;
    let phi = latitude * DEG;
    let y = theta.cos();
    let x = -(theta.sin() * eps.cos() + phi.tan() * eps.sin());
    Ok(norm360(y.atan2(x) / DEG))
}

/// Midheaven (Medium Coeli) in tropical ecliptic degrees.
pub fn midheaven(jd: f64, longitude_east: f64) -> Result<f64> {
    validate_geo(0.0, longitude_east)?;
    let theta = lst_deg(jd, longitude_east) * DEG;
    let eps = mean_obliquity(jd) * DEG;
    Ok(norm360(theta.sin().atan2(theta.cos() * eps.cos()) / DEG))
}

pub fn validate_geo(latitude: f64, longitude_east: f64) -> Result<()> {
    if !latitude.is_finite() || !(-90.0..=90.0).contains(&latitude) {
        return Err(AstroError::InvalidCoordinate(format!(
            "latitude {latitude}"
        )));
    }
    if !longitude_east.is_finite() || !(-180.0..=360.0).contains(&longitude_east) {
        return Err(AstroError::InvalidCoordinate(format!(
            "longitude {longitude_east}"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sun_at_j2000() {
        // 2000-01-01 12:00 TT/UT: Sun ≈ 280.37° (10° Capricorn).
        let lon = sun_longitude(J2000);
        assert!((lon - 280.37).abs() < 0.05, "sun {lon}");
    }

    #[test]
    fn li_chun_2024_close_to_known_time() {
        // 2024 Li Chun: 2024-02-04 08:27 UTC (published).
        let jd = li_chun_jd(2024);
        let known = CivilDateTime::new(2024, 2, 4, 8, 27, 0.0).unwrap().jd();
        assert!(
            (jd - known).abs() * 1440.0 < 15.0,
            "diff minutes {}",
            (jd - known) * 1440.0
        );
    }

    #[test]
    fn moon_at_j2000() {
        // 2000-01-01 12:00 UT Moon ≈ 223.32° (Scorpio 13°) per JPL Horizons.
        let lon = moon_longitude(J2000);
        assert!((lon - 223.32).abs() < 0.1, "moon {lon}");
    }

    #[test]
    fn angle_helpers() {
        assert!((norm360(-10.0) - 350.0).abs() < 1e-12);
        assert!((norm180(190.0) + 170.0).abs() < 1e-12);
        assert!((angle_difference(10.0, 350.0) - 20.0).abs() < 1e-12);
    }

    #[test]
    fn planets_at_j2000_compared_with_jpl_horizons() {
        // Geocentric apparent ecliptic longitude from JPL Horizons,
        // 2000-01-01 12:00 UT (DE441), used as an accuracy benchmark.
        let cases = [
            (Body::Sun, 280.368_91, 0.01),
            (Body::Moon, 223.323_79, 0.05),
            (Body::Mercury, 271.889_27, 0.03),
            (Body::Venus, 241.565_78, 0.03),
            (Body::Mars, 327.963_29, 0.05),
            (Body::Jupiter, 25.253_07, 0.06),
            (Body::Saturn, 40.395_64, 0.08),
            (Body::Uranus, 314.809_17, 0.03),
            (Body::Neptune, 303.193_00, 0.03),
            (Body::Pluto, 251.454_76, 0.08),
        ];
        for (body, expected, tolerance) in cases {
            let got = body_longitude(body, J2000);
            let diff = angle_difference(got, expected).abs();
            assert!(
                diff < tolerance,
                "{}: got {got:.4}°, Horizons {expected:.4}°, difference {diff:.4}°",
                body.name()
            );
        }
    }
}
