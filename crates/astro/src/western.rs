//! Western tropical astrology: planets, signs, houses, aspects and the Moon's
//! phase. Houses can be Placidus, Equal or Whole Sign.

use crate::ephemeris::{
    ascendant, body_longitude, body_speed, lst_deg, mean_obliquity, midheaven, norm360,
    validate_geo, DEG,
};
use crate::time::Moment;
use crate::{AstroError, Result};
use std::fmt;
use std::str::FromStr;

/// The twelve tropical zodiac signs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ZodiacSign(pub usize);

impl ZodiacSign {
    pub const ARIES: ZodiacSign = ZodiacSign(0);
    pub const TAURUS: ZodiacSign = ZodiacSign(1);
    pub const GEMINI: ZodiacSign = ZodiacSign(2);
    pub const CANCER: ZodiacSign = ZodiacSign(3);
    pub const LEO: ZodiacSign = ZodiacSign(4);
    pub const VIRGO: ZodiacSign = ZodiacSign(5);
    pub const LIBRA: ZodiacSign = ZodiacSign(6);
    pub const SCORPIO: ZodiacSign = ZodiacSign(7);
    pub const SAGITTARIUS: ZodiacSign = ZodiacSign(8);
    pub const CAPRICORN: ZodiacSign = ZodiacSign(9);
    pub const AQUARIUS: ZodiacSign = ZodiacSign(10);
    pub const PISCES: ZodiacSign = ZodiacSign(11);

    pub const ALL: [ZodiacSign; 12] = [
        ZodiacSign(0),
        ZodiacSign(1),
        ZodiacSign(2),
        ZodiacSign(3),
        ZodiacSign(4),
        ZodiacSign(5),
        ZodiacSign(6),
        ZodiacSign(7),
        ZodiacSign(8),
        ZodiacSign(9),
        ZodiacSign(10),
        ZodiacSign(11),
    ];

    pub fn from_longitude(longitude: f64) -> Self {
        let i = (norm360(longitude) / 30.0).floor() as usize;
        ZodiacSign(i.min(11))
    }

    pub fn index(self) -> usize {
        self.0 % 12
    }

    pub fn name(self) -> &'static str {
        const NAMES: [&str; 12] = [
            "Aries",
            "Taurus",
            "Gemini",
            "Cancer",
            "Leo",
            "Virgo",
            "Libra",
            "Scorpio",
            "Sagittarius",
            "Capricorn",
            "Aquarius",
            "Pisces",
        ];
        NAMES[self.index()]
    }

    pub fn thai(self) -> &'static str {
        const NAMES: [&str; 12] = [
            "เมษ",
            "พฤษภ",
            "เมถุน",
            "กรกฎ",
            "สิงห์",
            "กันย์",
            "ตุล",
            "พิจิก",
            "ธนู",
            "มังกร",
            "กุมภ์",
            "มีน",
        ];
        NAMES[self.index()]
    }

    pub fn element(self) -> SignElement {
        SignElement::ALL[self.index() % 4]
    }

    pub fn modality(self) -> Modality {
        Modality::ALL[self.index() % 3]
    }
}

impl fmt::Display for ZodiacSign {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Classical element of a sign.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignElement {
    Fire,
    Earth,
    Air,
    Water,
}

impl SignElement {
    pub const ALL: [SignElement; 4] = [
        SignElement::Fire,
        SignElement::Earth,
        SignElement::Air,
        SignElement::Water,
    ];

    pub fn name(self) -> &'static str {
        match self {
            SignElement::Fire => "Fire",
            SignElement::Earth => "Earth",
            SignElement::Air => "Air",
            SignElement::Water => "Water",
        }
    }
}

/// Modality (quadruplicity) of a sign.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modality {
    Cardinal,
    Fixed,
    Mutable,
}

impl Modality {
    pub const ALL: [Modality; 3] = [Modality::Cardinal, Modality::Fixed, Modality::Mutable];

    pub fn name(self) -> &'static str {
        match self {
            Modality::Cardinal => "Cardinal",
            Modality::Fixed => "Fixed",
            Modality::Mutable => "Mutable",
        }
    }
}

/// House systems supported by the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HouseSystem {
    Placidus,
    Porphyry,
    Equal,
    WholeSign,
}

impl HouseSystem {
    pub fn name(self) -> &'static str {
        match self {
            HouseSystem::Placidus => "placidus",
            HouseSystem::Porphyry => "porphyry",
            HouseSystem::Equal => "equal",
            HouseSystem::WholeSign => "whole-sign",
        }
    }
}

impl fmt::Display for HouseSystem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for HouseSystem {
    type Err = AstroError;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "placidus" | "placid" => Ok(HouseSystem::Placidus),
            "porphyry" | "porphyrius" => Ok(HouseSystem::Porphyry),
            "equal" | "equal-house" => Ok(HouseSystem::Equal),
            "whole-sign" | "wholesign" | "whole" | "sign" => Ok(HouseSystem::WholeSign),
            other => Err(AstroError::InvalidInput(format!(
                "unknown house system '{other}' (use placidus, porphyry, equal or whole-sign)"
            ))),
        }
    }
}

/// Essential dignity of a planet in a sign (traditional fivefold scheme).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dignity {
    Domicile,
    Exaltation,
    Detriment,
    Fall,
    Peregrine,
}

impl Dignity {
    pub fn name(self) -> &'static str {
        match self {
            Dignity::Domicile => "domicile",
            Dignity::Exaltation => "exaltation",
            Dignity::Detriment => "detriment",
            Dignity::Fall => "fall",
            Dignity::Peregrine => "peregrine",
        }
    }

    /// Traditional numerical score: domicile +5, exaltation +4, detriment −5,
    /// fall −4, peregrine 0.
    pub fn score(self) -> i32 {
        match self {
            Dignity::Domicile => 5,
            Dignity::Exaltation => 4,
            Dignity::Detriment => -5,
            Dignity::Fall => -4,
            Dignity::Peregrine => 0,
        }
    }
}

impl fmt::Display for Dignity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Sign indices ruled (domicile) by each planet. Traditional rulers are used;
/// Uranus, Neptune and Pluto follow their modern rulerships.
fn domicile_signs(body: crate::ephemeris::Body) -> &'static [usize] {
    use crate::ephemeris::Body;
    match body {
        Body::Sun => &[4],         // Leo
        Body::Moon => &[3],        // Cancer
        Body::Mercury => &[2, 5],  // Gemini, Virgo
        Body::Venus => &[1, 6],    // Taurus, Libra
        Body::Mars => &[0, 7],     // Aries, Scorpio
        Body::Jupiter => &[8, 11], // Sagittarius, Pisces
        Body::Saturn => &[9, 10],  // Capricorn, Aquarius
        Body::Uranus => &[10],     // Aquarius
        Body::Neptune => &[11],    // Pisces
        Body::Pluto => &[7],       // Scorpio
        Body::NorthNode => &[],
    }
}

/// Exaltation sign of the seven traditional planets. Outer-planet
/// exaltations are disputed and are left as `None`.
fn exaltation_sign(body: crate::ephemeris::Body) -> Option<usize> {
    use crate::ephemeris::Body;
    match body {
        Body::Sun => Some(0),     // Aries
        Body::Moon => Some(1),    // Taurus
        Body::Mercury => Some(5), // Virgo
        Body::Venus => Some(11),  // Pisces
        Body::Mars => Some(9),    // Capricorn
        Body::Jupiter => Some(3), // Cancer
        Body::Saturn => Some(6),  // Libra
        _ => None,
    }
}

/// Essential dignity of `body` in `sign`. The North Node and other points
/// have no essential dignity and return `None`.
pub fn essential_dignity(body: crate::ephemeris::Body, sign: ZodiacSign) -> Option<Dignity> {
    use crate::ephemeris::Body;
    if body == Body::NorthNode {
        return None;
    }
    let s = sign.index();
    let domiciles = domicile_signs(body);
    let exaltation = exaltation_sign(body);
    if domiciles.contains(&s) {
        Some(Dignity::Domicile)
    } else if exaltation == Some(s) {
        Some(Dignity::Exaltation)
    } else if domiciles.iter().any(|d| (d + 6) % 12 == s) {
        Some(Dignity::Detriment)
    } else if exaltation.is_some_and(|e| (e + 6) % 12 == s) {
        Some(Dignity::Fall)
    } else {
        Some(Dignity::Peregrine)
    }
}

/// A planet (or point) placed on the zodiac and in a house.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlanetPosition {
    pub body: crate::ephemeris::Body,
    pub longitude: f64,
    pub sign: ZodiacSign,
    /// Degrees within the sign, `[0, 30)`.
    pub degree_in_sign: f64,
    /// House 1…12.
    pub house: usize,
    /// Daily motion in longitude (degrees/day).
    pub speed: f64,
    pub retrograde: bool,
    /// Essential dignity in the occupied sign (not defined for the Node).
    pub dignity: Option<Dignity>,
}

/// A major or minor aspect between two planets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aspect {
    pub a: crate::ephemeris::Body,
    pub b: crate::ephemeris::Body,
    pub kind: AspectKind,
    /// The exact angle of the aspect (degrees).
    pub exact_angle: f64,
    /// Actual angular separation between the two bodies (0…180).
    pub separation: f64,
    /// Distance from exactness.
    pub orb: f64,
    pub orb_limit: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AspectKind {
    Conjunction,
    Sextile,
    Square,
    Trine,
    Opposition,
    Quincunx,
}

impl AspectKind {
    pub fn angle(self) -> f64 {
        match self {
            AspectKind::Conjunction => 0.0,
            AspectKind::Sextile => 60.0,
            AspectKind::Square => 90.0,
            AspectKind::Trine => 120.0,
            AspectKind::Opposition => 180.0,
            AspectKind::Quincunx => 150.0,
        }
    }

    pub fn orb_limit(self) -> f64 {
        match self {
            AspectKind::Conjunction => 8.0,
            AspectKind::Sextile => 6.0,
            AspectKind::Square => 8.0,
            AspectKind::Trine => 8.0,
            AspectKind::Opposition => 8.0,
            AspectKind::Quincunx => 3.0,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            AspectKind::Conjunction => "Conjunction",
            AspectKind::Sextile => "Sextile",
            AspectKind::Square => "Square",
            AspectKind::Trine => "Trine",
            AspectKind::Opposition => "Opposition",
            AspectKind::Quincunx => "Quincunx",
        }
    }

    /// Conventional glyph / symbol.
    pub fn symbol(self) -> &'static str {
        match self {
            AspectKind::Conjunction => "☌",
            AspectKind::Sextile => "⚹",
            AspectKind::Square => "□",
            AspectKind::Trine => "△",
            AspectKind::Opposition => "☍",
            AspectKind::Quincunx => "⚻",
        }
    }

    /// True for the traditional hard aspects (conjunction, square, opposition).
    pub fn is_hard(self) -> bool {
        matches!(
            self,
            AspectKind::Conjunction | AspectKind::Square | AspectKind::Opposition
        )
    }
}

impl fmt::Display for AspectKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.symbol(), self.name())
    }
}

/// The eight conventional lunar phases.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoonPhase {
    NewMoon,
    WaxingCrescent,
    FirstQuarter,
    WaxingGibbous,
    FullMoon,
    WaningGibbous,
    LastQuarter,
    WaningCrescent,
}

impl MoonPhase {
    pub fn name(self) -> &'static str {
        match self {
            MoonPhase::NewMoon => "New Moon",
            MoonPhase::WaxingCrescent => "Waxing Crescent",
            MoonPhase::FirstQuarter => "First Quarter",
            MoonPhase::WaxingGibbous => "Waxing Gibbous",
            MoonPhase::FullMoon => "Full Moon",
            MoonPhase::WaningGibbous => "Waning Gibbous",
            MoonPhase::LastQuarter => "Last Quarter",
            MoonPhase::WaningCrescent => "Waning Crescent",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MoonPhaseInfo {
    pub phase: MoonPhase,
    /// Moon longitude minus Sun longitude, `[0, 360)`.
    pub elongation: f64,
    /// Illuminated fraction of the lunar disc, `[0, 1]`.
    pub illumination: f64,
}

/// A complete Western chart.
#[derive(Debug, Clone, PartialEq)]
pub struct WesternChart {
    pub moment: Moment,
    pub latitude: f64,
    pub longitude_east: f64,
    pub house_system: HouseSystem,
    /// The ten planets: Sun through Pluto.
    pub planets: Vec<PlanetPosition>,
    /// Extra points, currently the Mean North Node.
    pub points: Vec<PlanetPosition>,
    pub ascendant: f64,
    pub midheaven: f64,
    /// House cusps 1…12 in zodiacal order starting from the Ascendant.
    pub cusps: [f64; 12],
    pub aspects: Vec<Aspect>,
    pub sign_counts: [usize; 12],
    pub element_counts: [usize; 4],
    pub modality_counts: [usize; 3],
    pub moon_phase: MoonPhaseInfo,
}

impl WesternChart {
    pub fn planet(&self, body: crate::ephemeris::Body) -> Option<&PlanetPosition> {
        self.planets.iter().find(|p| p.body == body)
    }

    pub fn ascendant_sign(&self) -> ZodiacSign {
        ZodiacSign::from_longitude(self.ascendant)
    }

    pub fn midheaven_sign(&self) -> ZodiacSign {
        ZodiacSign::from_longitude(self.midheaven)
    }
}

/// The ten planets in chart order.
pub const PLANETS: [crate::ephemeris::Body; 10] = [
    crate::ephemeris::Body::Sun,
    crate::ephemeris::Body::Moon,
    crate::ephemeris::Body::Mercury,
    crate::ephemeris::Body::Venus,
    crate::ephemeris::Body::Mars,
    crate::ephemeris::Body::Jupiter,
    crate::ephemeris::Body::Saturn,
    crate::ephemeris::Body::Uranus,
    crate::ephemeris::Body::Neptune,
    crate::ephemeris::Body::Pluto,
];

/// Format an ecliptic longitude as `10°22′ Capricorn`.
pub fn format_zodiac_longitude(longitude: f64) -> String {
    let total_seconds = (norm360(longitude) * 3600.0).round() as i64 % (360 * 3600);
    let sign_idx = (total_seconds / 108_000) as usize;
    let within = total_seconds % 108_000;
    let deg = within / 3600;
    let min = (within % 3600) / 60;
    format!("{deg}°{min:02}′ {}", ZodiacSign(sign_idx).name())
}

/// Format the degree and minute inside a sign.
pub fn format_sign_degree(longitude: f64) -> String {
    let within = norm360(longitude) % 30.0;
    let total_minutes = (within * 60.0).round() as i64;
    let deg = total_minutes / 60;
    let min = total_minutes % 60;
    format!("{deg}°{min:02}′")
}

/// Compute the twelve house cusps for the given system.
pub fn house_cusps(
    system: HouseSystem,
    jd: f64,
    latitude: f64,
    longitude_east: f64,
) -> Result<[f64; 12]> {
    validate_geo(latitude, longitude_east)?;
    let asc = ascendant(jd, latitude, longitude_east)?;
    let mc = midheaven(jd, longitude_east)?;
    match system {
        HouseSystem::Placidus => placidus_cusps(jd, latitude, longitude_east, asc, mc),
        HouseSystem::Porphyry => Ok(porphyry_cusps(asc, mc)),
        HouseSystem::Equal => {
            let mut c = [0.0; 12];
            for (i, cusp) in c.iter_mut().enumerate() {
                *cusp = norm360(asc + 30.0 * i as f64);
            }
            Ok(c)
        }
        HouseSystem::WholeSign => {
            let start = (asc / 30.0).floor() * 30.0;
            let mut c = [0.0; 12];
            for (i, cusp) in c.iter_mut().enumerate() {
                *cusp = norm360(start + 30.0 * i as f64);
            }
            Ok(c)
        }
    }
}

/// Porphyry houses: trisect the four ecliptic quadrants between the angles.
fn porphyry_cusps(asc: f64, mc: f64) -> [f64; 12] {
    let ic = norm360(mc + 180.0);
    let dsc = norm360(asc + 180.0);
    let mut cusps = [0.0f64; 12];
    cusps[0] = asc;
    cusps[3] = ic;
    cusps[6] = dsc;
    cusps[9] = mc;
    // Houses 2 and 3 trisect Asc → IC.
    let arc = norm360(ic - asc);
    cusps[1] = norm360(asc + arc / 3.0);
    cusps[2] = norm360(asc + 2.0 * arc / 3.0);
    // Houses 5 and 6 trisect IC → Descendant.
    let arc = norm360(dsc - ic);
    cusps[4] = norm360(ic + arc / 3.0);
    cusps[5] = norm360(ic + 2.0 * arc / 3.0);
    // Houses 8 and 9 trisect Descendant → MC.
    let arc = norm360(mc - dsc);
    cusps[7] = norm360(dsc + arc / 3.0);
    cusps[8] = norm360(dsc + 2.0 * arc / 3.0);
    // Houses 11 and 12 trisect MC → Ascendant.
    let arc = norm360(asc - mc);
    cusps[10] = norm360(mc + arc / 3.0);
    cusps[11] = norm360(mc + 2.0 * arc / 3.0);
    cusps
}

fn placidus_cusps(
    jd: f64,
    latitude: f64,
    longitude_east: f64,
    asc: f64,
    mc: f64,
) -> Result<[f64; 12]> {
    // Cusp 1 = Asc, 10 = MC. We solve cusps 11, 12, 2, 3 iteratively.
    // Each cusp sits at a fraction of its own semi-arc from the meridian:
    //   RA = RAMC + offset + fraction × ascensional difference.
    let ramc = lst_deg(jd, longitude_east);
    let eps = mean_obliquity(jd) * DEG;
    let phi = latitude * DEG;
    let mut cusps = [0.0f64; 12];
    cusps[0] = asc;
    cusps[9] = mc;
    cusps[6] = norm360(asc + 180.0);
    cusps[3] = norm360(mc + 180.0);

    let specs: [(usize, f64, f64); 4] = [
        (10, 30.0, 1.0 / 3.0), // 11th house
        (11, 60.0, 2.0 / 3.0), // 12th house
        (1, 120.0, 2.0 / 3.0), // 2nd house
        (2, 150.0, 1.0 / 3.0), // 3rd house
    ];
    for (index, offset, fraction) in specs {
        let base = (ramc + offset) * DEG;
        let mut ra = base;
        for _ in 0..64 {
            let lambda = ra.sin().atan2(ra.cos() * eps.cos());
            let declination = (eps.sin() * lambda.sin()).asin();
            let ad_arg = phi.tan() * declination.tan();
            if !ad_arg.is_finite() || ad_arg.abs() >= 1.0 {
                return Err(AstroError::Unsupported(format!(
                    "Placidus houses are undefined near latitude {latitude:.1}°; use Equal or Whole Sign houses"
                )));
            }
            let ad = ad_arg.asin();
            let new_ra = base + fraction * ad;
            if (new_ra - ra).abs() < 1e-12 {
                ra = new_ra;
                break;
            }
            ra = new_ra;
        }
        let lambda = ra.sin().atan2(ra.cos() * eps.cos());
        cusps[index] = norm360(lambda / DEG);
    }
    cusps[4] = norm360(cusps[10] + 180.0); // 5th opposite 11th
    cusps[5] = norm360(cusps[11] + 180.0); // 6th opposite 12th
    cusps[7] = norm360(cusps[1] + 180.0); // 8th opposite 2nd
    cusps[8] = norm360(cusps[2] + 180.0); // 9th opposite 3rd
    Ok(cusps)
}

/// Which house (1…12) contains an ecliptic longitude.
pub fn house_of(longitude: f64, cusps: &[f64; 12]) -> usize {
    let lon = norm360(longitude);
    for i in 0..12 {
        let start = cusps[i];
        let end = cusps[(i + 1) % 12];
        let width = norm360(end - start);
        let offset = norm360(lon - start);
        if offset < width {
            return i + 1;
        }
    }
    // Degenerate cusp set: pick the house whose cusp is closest behind.
    let mut best = 1;
    let mut best_offset = f64::INFINITY;
    for (i, cusp) in cusps.iter().enumerate() {
        let offset = norm360(lon - cusp);
        if offset < best_offset {
            best_offset = offset;
            best = i + 1;
        }
    }
    best
}

/// Position of one body at a Julian Day, given house cusps.
fn position_for(body: crate::ephemeris::Body, jd: f64, cusps: &[f64; 12]) -> PlanetPosition {
    let lon = body_longitude(body, jd);
    let speed = body_speed(body, jd);
    let sign = ZodiacSign::from_longitude(lon);
    let dignity = essential_dignity(body, sign);
    PlanetPosition {
        body,
        longitude: lon,
        sign,
        degree_in_sign: norm360(lon) % 30.0,
        house: house_of(lon, cusps),
        speed,
        retrograde: speed < 0.0,
        dignity,
    }
}

/// Lunar phase from the Sun and Moon longitudes.
pub fn moon_phase_info(jd: f64) -> MoonPhaseInfo {
    let elongation = norm360(
        body_longitude(crate::ephemeris::Body::Moon, jd)
            - body_longitude(crate::ephemeris::Body::Sun, jd),
    );
    let phase = match elongation {
        e if !(22.5..337.5).contains(&e) => MoonPhase::NewMoon,
        e if e < 67.5 => MoonPhase::WaxingCrescent,
        e if e < 112.5 => MoonPhase::FirstQuarter,
        e if e < 157.5 => MoonPhase::WaxingGibbous,
        e if e < 202.5 => MoonPhase::FullMoon,
        e if e < 247.5 => MoonPhase::WaningGibbous,
        e if e < 292.5 => MoonPhase::LastQuarter,
        _ => MoonPhase::WaningCrescent,
    };
    let illumination = (1.0 - (elongation * DEG).cos()) / 2.0;
    MoonPhaseInfo {
        phase,
        elongation,
        illumination,
    }
}

fn find_aspects(planets: &[PlanetPosition]) -> Vec<Aspect> {
    let mut aspects = Vec::new();
    for i in 0..planets.len() {
        for j in (i + 1)..planets.len() {
            let separation = (norm360(planets[i].longitude - planets[j].longitude) + 180.0)
                .rem_euclid(360.0)
                - 180.0;
            let separation = separation.abs();
            for kind in [
                AspectKind::Conjunction,
                AspectKind::Sextile,
                AspectKind::Square,
                AspectKind::Trine,
                AspectKind::Opposition,
                AspectKind::Quincunx,
            ] {
                let orb = (separation - kind.angle()).abs();
                if orb <= kind.orb_limit() {
                    aspects.push(Aspect {
                        a: planets[i].body,
                        b: planets[j].body,
                        kind,
                        exact_angle: kind.angle(),
                        separation,
                        orb,
                        orb_limit: kind.orb_limit(),
                    });
                    break;
                }
            }
        }
    }
    aspects
}

/// Compute a tropical Western chart.
pub fn compute_western(
    moment: Moment,
    latitude: f64,
    longitude_east: f64,
    house_system: HouseSystem,
) -> Result<WesternChart> {
    validate_geo(latitude, longitude_east)?;
    let jd = moment.jd_ut();
    let cusps = house_cusps(house_system, jd, latitude, longitude_east)?;
    // The Ascendant and Midheaven are astronomical points independent of the
    // house system. Whole-sign houses start at 0° of the rising sign, so their
    // first cusp is not the Ascendant degree.
    let asc = ascendant(jd, latitude, longitude_east)?;
    let mc = midheaven(jd, longitude_east)?;

    let planets: Vec<PlanetPosition> = PLANETS
        .iter()
        .map(|&b| position_for(b, jd, &cusps))
        .collect();
    let points = vec![position_for(crate::ephemeris::Body::NorthNode, jd, &cusps)];
    let aspects = find_aspects(&planets);

    let mut sign_counts = [0usize; 12];
    for p in &planets {
        sign_counts[p.sign.index()] += 1;
    }
    let mut element_counts = [0usize; 4];
    let mut modality_counts = [0usize; 3];
    for (i, count) in sign_counts.iter().enumerate() {
        element_counts[i % 4] += *count;
        modality_counts[i % 3] += *count;
    }

    Ok(WesternChart {
        moment,
        latitude,
        longitude_east,
        house_system,
        planets,
        points,
        ascendant: asc,
        midheaven: mc,
        cusps,
        aspects,
        sign_counts,
        element_counts,
        modality_counts,
        moon_phase: moon_phase_info(jd),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ephemeris::Body;
    use crate::time::CivilDateTime;

    fn moment(s: &str) -> Moment {
        Moment::parse(s, 0).unwrap()
    }

    #[test]
    fn sun_is_capricorn_at_j2000() {
        let m = moment("2000-01-01 12:00");
        let c = compute_western(m, 13.75, 100.5, HouseSystem::Placidus).unwrap();
        let sun = c.planet(Body::Sun).unwrap();
        assert_eq!(sun.sign, ZodiacSign::CAPRICORN);
        assert!(
            (sun.degree_in_sign - 10.37).abs() < 0.1,
            "{}",
            sun.degree_in_sign
        );
        assert!(sun.house >= 1 && sun.house <= 12);
    }

    #[test]
    fn houses_share_first_and_tenth_angles() {
        let m = moment("1990-05-15 14:30 +07:00");
        for sys in [
            HouseSystem::Placidus,
            HouseSystem::Porphyry,
            HouseSystem::Equal,
            HouseSystem::WholeSign,
        ] {
            let c = compute_western(m, 13.75, 100.5, sys).unwrap();
            if matches!(sys, HouseSystem::Placidus | HouseSystem::Porphyry) {
                assert_eq!(c.cusps[0], c.ascendant);
                assert_eq!(c.cusps[9], c.midheaven);
            } else if sys == HouseSystem::Equal {
                assert_eq!(c.cusps[0], c.ascendant);
            } else {
                let rising_sign_start = (c.ascendant / 30.0).floor() * 30.0;
                assert_eq!(c.cusps[0], rising_sign_start);
                assert_eq!(house_of(c.ascendant, &c.cusps), 1);
            }
            // Every planet lands in exactly one house.
            for p in &c.planets {
                assert!((1..=12).contains(&p.house));
            }
        }
    }

    #[test]
    fn houses_are_monotonic_for_placidus_at_mid_latitudes() {
        let m = moment("2024-06-01 12:00");
        let c = compute_western(m, 51.5, 0.0, HouseSystem::Placidus).unwrap();
        for i in 0..12 {
            let next = (i + 1) % 12;
            let width = norm360(c.cusps[next] - c.cusps[i]);
            assert!(width > 5.0 && width < 80.0, "house {i} width {width}");
        }
    }

    #[test]
    fn porphyry_trisects_the_four_quadrants() {
        for (lat, lon) in [(13.75, 100.5), (51.5, 0.0), (-33.9, 151.2)] {
            let m = moment("1990-05-15 14:30 +07:00");
            let c = compute_western(m, lat, lon, HouseSystem::Porphyry).unwrap();
            assert_eq!(c.cusps[0], c.ascendant);
            assert_eq!(c.cusps[9], c.midheaven);
            assert!((c.cusps[6] - norm360(c.ascendant + 180.0)).abs() < 1e-9);
            assert!((c.cusps[3] - norm360(c.midheaven + 180.0)).abs() < 1e-9);
            // Asc → IC quadrant is divided into three equal arcs.
            let arc = norm360(c.cusps[3] - c.cusps[0]);
            assert!((norm360(c.cusps[1] - c.cusps[0]) - arc / 3.0).abs() < 1e-9);
            assert!((norm360(c.cusps[2] - c.cusps[1]) - arc / 3.0).abs() < 1e-9);
            // MC → Asc quadrant likewise.
            let arc = norm360(c.cusps[0] - c.cusps[9]);
            assert!((norm360(c.cusps[10] - c.cusps[9]) - arc / 3.0).abs() < 1e-9);
            for i in 0..12 {
                let next = (i + 1) % 12;
                let width = norm360(c.cusps[next] - c.cusps[i]);
                assert!(width > 1.0 && width < 179.0, "house {i} width {width}");
            }
        }
        // Unlike Placidus, Porphyry remains defined at high latitudes.
        let m = moment("2024-06-01 12:00");
        assert!(compute_western(m, 80.0, 0.0, HouseSystem::Porphyry).is_ok());
    }

    #[test]
    fn whole_sign_starts_at_rising_sign() {
        let m = moment("1990-05-15 14:30 +07:00");
        let c = compute_western(m, 13.75, 100.5, HouseSystem::WholeSign).unwrap();
        let start = (c.ascendant / 30.0).floor() * 30.0;
        for i in 0..12 {
            assert!((c.cusps[i] - norm360(start + 30.0 * i as f64)).abs() < 1e-9);
        }
    }

    #[test]
    fn placidus_fails_gracefully_in_polar_region() {
        let m = moment("2024-06-01 12:00");
        let res = compute_western(m, 80.0, 0.0, HouseSystem::Placidus);
        assert!(res.is_err());
        // Whole-sign still works.
        assert!(compute_western(m, 80.0, 0.0, HouseSystem::WholeSign).is_ok());
    }

    #[test]
    fn mercury_retrograde_april_2024() {
        let jd = CivilDateTime::new(2024, 4, 10, 12, 0, 0.0).unwrap().jd();
        assert!(body_speed(Body::Mercury, jd) < 0.0);
        let jd_direct = CivilDateTime::new(2024, 4, 30, 12, 0, 0.0).unwrap().jd();
        assert!(body_speed(Body::Mercury, jd_direct) > 0.0);
    }

    #[test]
    fn full_moon_opposition_january_2024() {
        // Full Moon: 2024-01-25 17:54 UTC.
        let m = moment("2024-01-25 18:00");
        let c = compute_western(m, 0.0, 0.0, HouseSystem::Equal).unwrap();
        assert_eq!(c.moon_phase.phase, MoonPhase::FullMoon);
        let sun_moon = c
            .aspects
            .iter()
            .find(|a| {
                (a.a == Body::Sun && a.b == Body::Moon) || (a.a == Body::Moon && a.b == Body::Sun)
            })
            .expect("Sun–Moon opposition");
        assert_eq!(sun_moon.kind, AspectKind::Opposition);
        assert!(sun_moon.orb < 0.5, "orb {}", sun_moon.orb);
    }

    #[test]
    fn formatting_rounds_at_sign_boundary() {
        assert_eq!(format_zodiac_longitude(29.99999), "0°00′ Taurus");
        assert_eq!(format_zodiac_longitude(280.37), "10°22′ Capricorn");
    }

    #[test]
    fn house_system_parsing() {
        assert_eq!(
            "Placidus".parse::<HouseSystem>().unwrap(),
            HouseSystem::Placidus
        );
        assert_eq!(
            "whole_sign".parse::<HouseSystem>().unwrap(),
            HouseSystem::WholeSign
        );
        assert_eq!(
            "Porphyry".parse::<HouseSystem>().unwrap(),
            HouseSystem::Porphyry
        );
        assert!("unknown".parse::<HouseSystem>().is_err());
    }

    #[test]
    fn essential_dignities() {
        use super::Dignity;
        assert_eq!(
            essential_dignity(Body::Sun, ZodiacSign::LEO),
            Some(Dignity::Domicile)
        );
        assert_eq!(
            essential_dignity(Body::Sun, ZodiacSign::ARIES),
            Some(Dignity::Exaltation)
        );
        assert_eq!(
            essential_dignity(Body::Sun, ZodiacSign::AQUARIUS),
            Some(Dignity::Detriment)
        );
        assert_eq!(
            essential_dignity(Body::Sun, ZodiacSign::LIBRA),
            Some(Dignity::Fall)
        );
        assert_eq!(
            essential_dignity(Body::Sun, ZodiacSign::GEMINI),
            Some(Dignity::Peregrine)
        );
        assert_eq!(
            essential_dignity(Body::Moon, ZodiacSign::TAURUS),
            Some(Dignity::Exaltation)
        );
        assert_eq!(
            essential_dignity(Body::Saturn, ZodiacSign::ARIES),
            Some(Dignity::Fall)
        );
        assert_eq!(
            essential_dignity(Body::Mars, ZodiacSign::LIBRA),
            Some(Dignity::Detriment)
        );
        assert_eq!(
            essential_dignity(Body::Jupiter, ZodiacSign::CANCER),
            Some(Dignity::Exaltation)
        );
        // Mercury in Virgo is both domicile and exaltation; domicile is reported.
        assert_eq!(
            essential_dignity(Body::Mercury, ZodiacSign::VIRGO),
            Some(Dignity::Domicile)
        );
        assert_eq!(
            essential_dignity(Body::Uranus, ZodiacSign::AQUARIUS),
            Some(Dignity::Domicile)
        );
        assert_eq!(
            essential_dignity(Body::Pluto, ZodiacSign::SCORPIO),
            Some(Dignity::Domicile)
        );
        assert_eq!(essential_dignity(Body::NorthNode, ZodiacSign::ARIES), None);
        assert_eq!(Dignity::Domicile.score(), 5);
        assert_eq!(Dignity::Fall.score(), -4);
    }

    #[test]
    fn dignity_is_attached_to_chart_planets() {
        let m = moment("2000-01-01 12:00");
        let c = compute_western(m, 0.0, 0.0, HouseSystem::Equal).unwrap();
        // Sun in Capricorn is peregrine; the Node has no dignity.
        let sun = c.planet(Body::Sun).unwrap();
        assert_eq!(sun.dignity, Some(Dignity::Peregrine));
        assert_eq!(c.points[0].dignity, None);
        for p in &c.planets {
            assert!(p.dignity.is_some());
        }
    }
}
