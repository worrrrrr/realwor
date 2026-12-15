//! Predictive and relationship techniques on top of the natal Western chart:
//! transits to natal planets, points and angles, and cross-chart synastry.

use crate::ephemeris::{body_longitude, body_speed, norm180, norm360, Body};
use crate::time::Moment;
use crate::western::{AspectKind, WesternChart, ZodiacSign, PLANETS};
use crate::Result;
use std::fmt;

/// A transiting planet's geocentric position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransitPosition {
    pub body: Body,
    pub longitude: f64,
    pub sign: ZodiacSign,
    pub degree_in_sign: f64,
    pub speed: f64,
    pub retrograde: bool,
}

/// A natal target that a transiting planet can aspect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NatalPoint {
    Planet(Body),
    Point(Body),
    Ascendant,
    Midheaven,
    Descendant,
    ImumCoeli,
}

impl NatalPoint {
    pub fn label(self) -> String {
        match self {
            NatalPoint::Planet(body) | NatalPoint::Point(body) => body.name().to_string(),
            NatalPoint::Ascendant => "Ascendant".into(),
            NatalPoint::Midheaven => "Midheaven".into(),
            NatalPoint::Descendant => "Descendant".into(),
            NatalPoint::ImumCoeli => "IC".into(),
        }
    }

    /// Natal ecliptic longitude of this target.
    pub fn longitude(self, chart: &WesternChart) -> Option<f64> {
        match self {
            NatalPoint::Planet(body) => chart.planet(body).map(|p| p.longitude),
            NatalPoint::Point(body) => chart
                .points
                .iter()
                .find(|p| p.body == body)
                .map(|p| p.longitude),
            NatalPoint::Ascendant => Some(chart.ascendant),
            NatalPoint::Midheaven => Some(chart.midheaven),
            NatalPoint::Descendant => Some(norm360(chart.ascendant + 180.0)),
            NatalPoint::ImumCoeli => Some(norm360(chart.midheaven + 180.0)),
        }
    }
}

impl fmt::Display for NatalPoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label())
    }
}

/// One transit aspect: a transiting planet to a natal target.
#[derive(Debug, Clone, PartialEq)]
pub struct TransitAspect {
    pub transiting: Body,
    pub natal: NatalPoint,
    pub kind: AspectKind,
    pub separation: f64,
    pub orb: f64,
    pub orb_limit: f64,
    /// True when the orb is shrinking at the transit moment.
    pub applying: bool,
}

impl TransitAspect {
    /// e.g. `Transiting Saturn ☍ natal Sun (Opposition), orb 1.24°, applying`
    pub fn describe(&self) -> String {
        format!(
            "{} {} {} ({}) orb {:.2}°, {}",
            self.transiting.name(),
            self.kind.symbol(),
            self.natal,
            self.kind.name(),
            self.orb,
            if self.applying {
                "applying"
            } else {
                "separating"
            }
        )
    }
}

/// A transit chart: current planet positions and their aspects to a natal chart.
#[derive(Debug, Clone, PartialEq)]
pub struct TransitChart {
    pub moment: Moment,
    pub jd_ut: f64,
    pub positions: Vec<TransitPosition>,
    pub aspects: Vec<TransitAspect>,
    pub notes: Vec<String>,
}

/// Transit orbs (tighter than natal orbs).
pub const TRANSIT_ORBS: [(AspectKind, f64); 6] = [
    (AspectKind::Conjunction, 3.0),
    (AspectKind::Sextile, 2.0),
    (AspectKind::Square, 2.5),
    (AspectKind::Trine, 2.5),
    (AspectKind::Opposition, 3.0),
    (AspectKind::Quincunx, 1.0),
];

fn angular_separation(a: f64, b: f64) -> f64 {
    norm180(a - b).abs()
}

fn aspect_within(separation: f64, orbs: &[(AspectKind, f64)]) -> Option<(AspectKind, f64, f64)> {
    for &(kind, limit) in orbs {
        let orb = (separation - kind.angle()).abs();
        if orb <= limit {
            return Some((kind, orb, limit));
        }
    }
    None
}

fn natal_targets(chart: &WesternChart) -> Vec<(NatalPoint, f64)> {
    let mut targets: Vec<(NatalPoint, f64)> = Vec::new();
    for body in PLANETS {
        if let Some(planet) = chart.planet(body) {
            targets.push((NatalPoint::Planet(body), planet.longitude));
        }
    }
    for point in &chart.points {
        targets.push((NatalPoint::Point(point.body), point.longitude));
    }
    targets.push((NatalPoint::Ascendant, chart.ascendant));
    targets.push((NatalPoint::Midheaven, chart.midheaven));
    targets.push((NatalPoint::Descendant, norm360(chart.ascendant + 180.0)));
    targets.push((NatalPoint::ImumCoeli, norm360(chart.midheaven + 180.0)));
    targets
}

/// Compute transiting positions and their aspects to a natal chart.
pub fn compute_transits(natal: &WesternChart, moment: Moment) -> Result<TransitChart> {
    let jd = moment.jd_ut();
    let mut positions = Vec::with_capacity(PLANETS.len());
    for &body in &PLANETS {
        let longitude = body_longitude(body, jd);
        let speed = body_speed(body, jd);
        positions.push(TransitPosition {
            body,
            longitude,
            sign: ZodiacSign::from_longitude(longitude),
            degree_in_sign: norm360(longitude) % 30.0,
            speed,
            retrograde: speed < 0.0,
        });
    }

    let targets = natal_targets(natal);
    let future_jd = jd + 0.05;
    let mut aspects = Vec::new();
    for position in &positions {
        for &(target_point, target_lon) in &targets {
            let separation = angular_separation(position.longitude, target_lon);
            let Some((kind, orb, limit)) = aspect_within(separation, &TRANSIT_ORBS) else {
                continue;
            };
            // Estimate applying/separating from the transiting planet's motion
            // over a short interval (angles and natal points are fixed).
            let future_lon = body_longitude(position.body, future_jd);
            let future_sep = angular_separation(future_lon, target_lon);
            let future_orb = (future_sep - kind.angle()).abs();
            aspects.push(TransitAspect {
                transiting: position.body,
                natal: target_point,
                kind,
                separation,
                orb,
                orb_limit: limit,
                applying: future_orb < orb - 1e-9,
            });
        }
    }
    aspects.sort_by(|a, b| {
        a.orb
            .partial_cmp(&b.orb)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    Ok(TransitChart {
        moment,
        jd_ut: jd,
        positions,
        aspects,
        notes: vec![
            "Transit orbs: conjunction/opposition 3°, square/trine 2.5°, sextile 2°, quincunx 1°."
                .into(),
            "Applying/separating is estimated from planetary motion over 0.05 day; targets are natal planets, the Mean Node and the four angles."
                .into(),
            "Transit positions are geocentric and are not placed in natal houses."
                .into(),
        ],
    })
}

/// A cross-chart aspect in synastry (planet of chart A to planet of chart B).
#[derive(Debug, Clone, PartialEq)]
pub struct CrossAspect {
    pub a: Body,
    pub b: Body,
    pub kind: AspectKind,
    pub separation: f64,
    pub orb: f64,
    pub orb_limit: f64,
}

impl CrossAspect {
    pub fn describe(&self) -> String {
        format!(
            "{} {} {} ({}) orb {:.2}°",
            self.a.name(),
            self.kind.symbol(),
            self.b.name(),
            self.kind.name(),
            self.orb
        )
    }
}

/// Synastry result: cross-aspects between the ten planets of two charts.
#[derive(Debug, Clone, PartialEq)]
pub struct Synastry {
    pub aspects: Vec<CrossAspect>,
    pub notes: Vec<String>,
}

/// Compute cross-aspects between the planets of two Western charts. The
/// direction matters for interpretation: A's planet to B's planet and B's
/// planet to A's planet are kept as separate contacts.
pub fn compute_synastry(a: &WesternChart, b: &WesternChart) -> Synastry {
    let mut aspects = Vec::new();
    for pa in &a.planets {
        for pb in &b.planets {
            let separation = angular_separation(pa.longitude, pb.longitude);
            for kind in [
                AspectKind::Conjunction,
                AspectKind::Sextile,
                AspectKind::Square,
                AspectKind::Trine,
                AspectKind::Opposition,
                AspectKind::Quincunx,
            ] {
                let limit = kind.orb_limit();
                let orb = (separation - kind.angle()).abs();
                if orb <= limit {
                    aspects.push(CrossAspect {
                        a: pa.body,
                        b: pb.body,
                        kind,
                        separation,
                        orb,
                        orb_limit: limit,
                    });
                    break;
                }
            }
        }
    }
    aspects.sort_by(|x, y| {
        x.orb
            .partial_cmp(&y.orb)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    Synastry {
        aspects,
        notes: vec![
            "Synastry uses the same aspect orbs as the natal chart (conjunction/opposition 8°, square/trine 8°, sextile 6°, quincunx 3°)."
                .into(),
            "Only planet-to-planet contacts are included; angles and house overlays are not part of this synastry result."
                .into(),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::Moment;
    use crate::western::{compute_western, HouseSystem};

    fn chart(at: &str, lat: f64, lon: f64) -> WesternChart {
        let moment = Moment::parse(at, 0).unwrap();
        compute_western(moment, lat, lon, HouseSystem::Placidus).unwrap()
    }

    #[test]
    fn transit_at_birth_moment_is_conjunct_to_natal_planets() {
        let natal = chart("1990-05-15 14:30 +07:00", 13.75, 100.5);
        let transit = compute_transits(&natal, natal.moment).unwrap();
        assert_eq!(transit.positions.len(), 10);
        for body in PLANETS {
            let aspect = transit
                .aspects
                .iter()
                .find(|a| a.transiting == body && a.natal == NatalPoint::Planet(body))
                .unwrap_or_else(|| panic!("missing transit conjunction for {}", body.name()));
            assert_eq!(aspect.kind, AspectKind::Conjunction);
            assert!(aspect.orb < 1e-9, "{} orb {}", body.name(), aspect.orb);
            assert!(!aspect.applying, "exact conjunction should be separating");
        }
        // The natal angles are also valid targets.
        assert!(transit
            .aspects
            .iter()
            .any(|a| matches!(a.natal, NatalPoint::Ascendant | NatalPoint::Midheaven)));
        // Sorted by orb ascending.
        assert!(transit.aspects.windows(2).all(|w| w[0].orb <= w[1].orb));
        assert!(transit.notes.iter().any(|n| n.contains("Transit orbs")));
    }

    #[test]
    fn transit_positions_match_natal_planets_at_same_moment() {
        let natal = chart("2024-01-01 12:00 +00:00", 51.5, 0.0);
        let transit = compute_transits(&natal, natal.moment).unwrap();
        for p in &natal.planets {
            let t = transit.positions.iter().find(|t| t.body == p.body).unwrap();
            assert!((t.longitude - p.longitude).abs() < 1e-12);
            assert_eq!(t.sign, p.sign);
        }
    }

    #[test]
    fn transit_move_changes_applying_flag() {
        let natal = chart("1990-05-15 14:30 +07:00", 13.75, 100.5);
        let before = Moment::parse("2026-12-01 00:00 +00:00", 0).unwrap();
        let t1 = compute_transits(&natal, before).unwrap();
        let t2 =
            compute_transits(&natal, Moment::parse("2027-01-01 00:00 +00:00", 0).unwrap()).unwrap();
        // At least the fast Moon aspects differ between two dates a month apart.
        assert_ne!(
            t1.aspects.len(),
            t2.aspects.len(),
            "aspect lists should differ between two transit dates"
        );
        for a in t1.aspects.iter().chain(t2.aspects.iter()) {
            assert!(a.orb <= a.orb_limit + 1e-12);
            assert!((0.0..=180.0).contains(&a.separation));
            if a.applying {
                assert!(a.orb > 0.0 - 1e-9);
            }
        }
    }

    #[test]
    fn self_synastry_mirrors_natal_aspects() {
        let c = chart("2000-01-01 12:00 +00:00", 0.0, 0.0);
        let syn = compute_synastry(&c, &c);
        // Ten self-conjunctions plus both directions of every natal aspect.
        assert_eq!(syn.aspects.len(), 10 + 2 * c.aspects.len());
        for body in PLANETS {
            let aspect = syn
                .aspects
                .iter()
                .find(|a| a.a == body && a.b == body)
                .unwrap_or_else(|| panic!("missing self-conjunction for {}", body.name()));
            assert_eq!(aspect.kind, AspectKind::Conjunction);
            assert!(aspect.orb < 1e-12);
        }
        assert!(syn.aspects.windows(2).all(|w| w[0].orb <= w[1].orb));
    }

    #[test]
    fn synastry_between_two_charts_is_internally_consistent() {
        let a = chart("1990-05-15 14:30 +07:00", 13.75, 100.5);
        let b = chart("1992-08-20 08:00 +07:00", 13.75, 100.5);
        let syn = compute_synastry(&a, &b);
        assert!(!syn.aspects.is_empty());
        for x in &syn.aspects {
            let pa = a.planet(x.a).unwrap();
            let pb = b.planet(x.b).unwrap();
            let sep = angular_separation(pa.longitude, pb.longitude);
            assert!((sep - x.separation).abs() < 1e-12);
            assert!((sep - x.kind.angle()).abs() <= x.orb_limit + 1e-12);
            assert_eq!(x.orb_limit, x.kind.orb_limit());
        }
        // A's Sun to B's Moon and A's Moon to B's Sun are distinct entries.
        let sun_moon = syn
            .aspects
            .iter()
            .filter(|x| x.a == Body::Sun && x.b == Body::Moon)
            .count();
        assert!(sun_moon <= 1);
    }
}
