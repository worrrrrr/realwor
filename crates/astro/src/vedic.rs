//! Indian / Vedic astrology (Jyotish): sidereal positions with a selectable
//! ayanamsa (Lahiri, Krishnamurti/KP or Raman), the nine grahas (Rahu/Ketu as
//! the mean lunar nodes), whole-sign houses from the Lagna, nakshatras and
//! padas, the full Shodashavarga (D1–D60), graha drishti, Panchang elements and
//! the Vimshottari dasha sequence with antardashas.

use crate::ephemeris::{
    ascendant as tropical_ascendant, body_longitude, body_speed, norm360, validate_geo, Body,
};
use crate::time::{weekday_from_jdn, Moment};
use crate::{AstroError, Result};
use std::fmt;
use std::str::FromStr;

/// Ayanamsa (sidereal zero-point) conventions supported by the engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Ayanamsa {
    /// Lahiri / Chitrapaksha (Indian national standard).
    #[default]
    Lahiri,
    /// Krishnamurti (KP) ayanamsa.
    Krishnamurti,
    /// B. V. Raman ayanamsa.
    Raman,
}

impl Ayanamsa {
    pub const ALL: [Ayanamsa; 3] = [Ayanamsa::Lahiri, Ayanamsa::Krishnamurti, Ayanamsa::Raman];

    pub fn name(self) -> &'static str {
        match self {
            Ayanamsa::Lahiri => "Lahiri (Chitrapaksha)",
            Ayanamsa::Krishnamurti => "Krishnamurti (KP)",
            Ayanamsa::Raman => "Raman (B. V. Raman)",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Ayanamsa::Lahiri => "lahiri",
            Ayanamsa::Krishnamurti => "krishnamurti",
            Ayanamsa::Raman => "raman",
        }
    }

    /// Ayanamsa value in degrees for a Julian Day (UT).
    ///
    /// Lahiri is a linear fit to a yearly Swiss-Ephemeris-derived table (see
    /// [`lahiri_ayanamsa`]). KP and Raman are anchored to the same table's
    /// 1 January 2000 values: KP ≈ Lahiri − 5′47″, Raman ≈ Lahiri − 1°26′45″.
    pub fn value(self, jd: f64) -> f64 {
        match self {
            Ayanamsa::Lahiri => lahiri_ayanamsa(jd),
            Ayanamsa::Krishnamurti => lahiri_ayanamsa(jd) - 0.0966,
            Ayanamsa::Raman => lahiri_ayanamsa(jd) - 1.44599,
        }
    }
}

impl fmt::Display for Ayanamsa {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for Ayanamsa {
    type Err = AstroError;

    fn from_str(s: &str) -> Result<Self> {
        match s
            .trim()
            .to_ascii_lowercase()
            .replace([' ', '_', '-'], "")
            .as_str()
        {
            "lahiri" | "chitrapaksha" | "default" => Ok(Ayanamsa::Lahiri),
            "kp" | "krishnamurti" | "krishnamurtipaddhati" => Ok(Ayanamsa::Krishnamurti),
            "raman" | "bvraman" => Ok(Ayanamsa::Raman),
            other => Err(AstroError::InvalidInput(format!(
                "unknown ayanamsa '{other}' (use lahiri, kp or raman)"
            ))),
        }
    }
}

/// The nine grahas of Jyotish.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Graha {
    Sun,
    Moon,
    Mars,
    Mercury,
    Jupiter,
    Venus,
    Saturn,
    Rahu,
    Ketu,
}

impl Graha {
    pub const ALL: [Graha; 9] = [
        Graha::Sun,
        Graha::Moon,
        Graha::Mars,
        Graha::Mercury,
        Graha::Jupiter,
        Graha::Venus,
        Graha::Saturn,
        Graha::Rahu,
        Graha::Ketu,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Graha::Sun => "Sun",
            Graha::Moon => "Moon",
            Graha::Mars => "Mars",
            Graha::Mercury => "Mercury",
            Graha::Jupiter => "Jupiter",
            Graha::Venus => "Venus",
            Graha::Saturn => "Saturn",
            Graha::Rahu => "Rahu",
            Graha::Ketu => "Ketu",
        }
    }

    pub fn sanskrit(self) -> &'static str {
        match self {
            Graha::Sun => "Surya",
            Graha::Moon => "Chandra",
            Graha::Mars => "Mangala",
            Graha::Mercury => "Budha",
            Graha::Jupiter => "Guru",
            Graha::Venus => "Shukra",
            Graha::Saturn => "Shani",
            Graha::Rahu => "Rahu",
            Graha::Ketu => "Ketu",
        }
    }

    /// Sidereal longitude of the graha.
    pub fn sidereal_longitude(self, jd: f64, ayanamsa: f64) -> f64 {
        let tropical = match self {
            Graha::Rahu => body_longitude(Body::NorthNode, jd),
            Graha::Ketu => body_longitude(Body::NorthNode, jd) + 180.0,
            Graha::Sun => body_longitude(Body::Sun, jd),
            Graha::Moon => body_longitude(Body::Moon, jd),
            Graha::Mars => body_longitude(Body::Mars, jd),
            Graha::Mercury => body_longitude(Body::Mercury, jd),
            Graha::Jupiter => body_longitude(Body::Jupiter, jd),
            Graha::Venus => body_longitude(Body::Venus, jd),
            Graha::Saturn => body_longitude(Body::Saturn, jd),
        };
        norm360(tropical - ayanamsa)
    }

    /// Retrograde motion (Rahu and Ketu are always retrograde in the mean-node
    /// model; the Sun and Moon are never retrograde).
    pub fn is_retrograde(self, jd: f64) -> bool {
        match self {
            Graha::Rahu | Graha::Ketu => true,
            Graha::Sun | Graha::Moon => false,
            Graha::Mars => body_speed(Body::Mars, jd) < 0.0,
            Graha::Mercury => body_speed(Body::Mercury, jd) < 0.0,
            Graha::Jupiter => body_speed(Body::Jupiter, jd) < 0.0,
            Graha::Venus => body_speed(Body::Venus, jd) < 0.0,
            Graha::Saturn => body_speed(Body::Saturn, jd) < 0.0,
        }
    }
}

impl fmt::Display for Graha {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.sanskrit(), self.name())
    }
}

pub const RASHI_NAMES: [&str; 12] = [
    "Mesha",
    "Vrishabha",
    "Mithuna",
    "Karka",
    "Simha",
    "Kanya",
    "Tula",
    "Vrishchika",
    "Dhanu",
    "Makara",
    "Kumbha",
    "Meena",
];

pub const RASHI_THAI: [&str; 12] = [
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

/// The 27 nakshatras (lunar mansions).
pub const NAKSHATRA_NAMES: [&str; 27] = [
    "Ashwini",
    "Bharani",
    "Krittika",
    "Rohini",
    "Mrigashira",
    "Ardra",
    "Punarvasu",
    "Pushya",
    "Ashlesha",
    "Magha",
    "Purva Phalguni",
    "Uttara Phalguni",
    "Hasta",
    "Chitra",
    "Swati",
    "Vishakha",
    "Anuradha",
    "Jyeshtha",
    "Mula",
    "Purva Ashadha",
    "Uttara Ashadha",
    "Shravana",
    "Dhanishta",
    "Shatabhisha",
    "Purva Bhadrapada",
    "Uttara Bhadrapada",
    "Revati",
];

const TITHI_NAMES: [&str; 15] = [
    "Pratipada",
    "Dwitiya",
    "Tritiya",
    "Chaturthi",
    "Panchami",
    "Shashthi",
    "Saptami",
    "Ashtami",
    "Navami",
    "Dashami",
    "Ekadashi",
    "Dwadashi",
    "Trayodashi",
    "Chaturdashi",
    "Purnima",
];

const YOGA_NAMES: [&str; 27] = [
    "Vishkambha",
    "Priti",
    "Ayushman",
    "Saubhagya",
    "Shobhana",
    "Atiganda",
    "Sukarma",
    "Dhriti",
    "Shula",
    "Ganda",
    "Vriddha",
    "Dhruva",
    "Vyaghata",
    "Harshana",
    "Vajra",
    "Siddhi",
    "Vyatipata",
    "Variyana",
    "Parigha",
    "Shiva",
    "Siddha",
    "Sadhya",
    "Shubha",
    "Shukla",
    "Brahma",
    "Indra",
    "Vaidhriti",
];

const KARANA_MOVABLE: [&str; 7] = [
    "Bava", "Balava", "Kaulava", "Taitila", "Gara", "Vanija", "Vishti",
];

const VAARA_NAMES: [&str; 7] = [
    "Ravivara (Sunday)",
    "Somavara (Monday)",
    "Mangalavara (Tuesday)",
    "Budhavara (Wednesday)",
    "Guruvara (Thursday)",
    "Shukravara (Friday)",
    "Shanivara (Saturday)",
];

/// The Lahiri (Chitrapaksha) ayanamsa in degrees. Fitted to the yearly
/// Swiss-Ephemeris-derived table (Vedara, CC BY 4.0): 23.857073° at
/// 2000-01-01 00:00 UTC with a precession rate of 50.288″/year.
pub fn lahiri_ayanamsa(jd: f64) -> f64 {
    let years = (jd - 2_451_544.5) / 365.2425;
    23.857_073 + years * (50.288 / 3600.0)
}

/// Result of a 360° / 27 division, with a final clamp at the upper boundary.
fn nakshatra_index(sidereal_longitude: f64) -> usize {
    let size = 360.0 / 27.0;
    ((norm360(sidereal_longitude) / size).floor() as usize).min(26)
}

fn nakshatra_pada(sidereal_longitude: f64) -> u8 {
    let size = 360.0 / 27.0;
    let within = norm360(sidereal_longitude) % size;
    (((within / (size / 4.0)).floor() as u8) + 1).min(4)
}

/// The sixteen Parashari divisional charts (Shodashavarga), plus the extra
/// D11 Rudramsa used by some schools.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Varga {
    D1,
    D2,
    D3,
    D4,
    D7,
    D9,
    D10,
    D11,
    D12,
    D16,
    D20,
    D24,
    D27,
    D30,
    D40,
    D45,
    D60,
}

impl Varga {
    pub const ALL: [Varga; 17] = [
        Varga::D1,
        Varga::D2,
        Varga::D3,
        Varga::D4,
        Varga::D7,
        Varga::D9,
        Varga::D10,
        Varga::D11,
        Varga::D12,
        Varga::D16,
        Varga::D20,
        Varga::D24,
        Varga::D27,
        Varga::D30,
        Varga::D40,
        Varga::D45,
        Varga::D60,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Varga::D1 => "D1",
            Varga::D2 => "D2",
            Varga::D3 => "D3",
            Varga::D4 => "D4",
            Varga::D7 => "D7",
            Varga::D9 => "D9",
            Varga::D10 => "D10",
            Varga::D11 => "D11",
            Varga::D12 => "D12",
            Varga::D16 => "D16",
            Varga::D20 => "D20",
            Varga::D24 => "D24",
            Varga::D27 => "D27",
            Varga::D30 => "D30",
            Varga::D40 => "D40",
            Varga::D45 => "D45",
            Varga::D60 => "D60",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Varga::D1 => "Rashi",
            Varga::D2 => "Hora",
            Varga::D3 => "Drekkana",
            Varga::D4 => "Chaturthamsa",
            Varga::D7 => "Saptamsa",
            Varga::D9 => "Navamsa",
            Varga::D10 => "Dasamsa",
            Varga::D11 => "Rudramsa",
            Varga::D12 => "Dwadasamsa",
            Varga::D16 => "Shodasamsa",
            Varga::D20 => "Vimsamsa",
            Varga::D24 => "Chaturvimsamsa",
            Varga::D27 => "Bhamsa",
            Varga::D30 => "Trimsamsa",
            Varga::D40 => "Khavedamsa",
            Varga::D45 => "Akshavedamsa",
            Varga::D60 => "Shashtiamsa",
        }
    }

    pub fn division(self) -> u32 {
        match self {
            Varga::D1 => 1,
            Varga::D2 => 2,
            Varga::D3 => 3,
            Varga::D4 => 4,
            Varga::D7 => 7,
            Varga::D9 => 9,
            Varga::D10 => 10,
            Varga::D11 => 11,
            Varga::D12 => 12,
            Varga::D16 => 16,
            Varga::D20 => 20,
            Varga::D24 => 24,
            Varga::D27 => 27,
            Varga::D30 => 30,
            Varga::D40 => 40,
            Varga::D45 => 45,
            Varga::D60 => 60,
        }
    }
}

impl fmt::Display for Varga {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.code(), self.name())
    }
}

/// First sign (0-based) for a "start from X" divisional scheme.
fn varga_base(rashi: usize, start: usize) -> usize {
    (rashi + start) % 12
}

/// Trimsanmsa (D30) part bounds and sign for a sign/degree-in-sign.
fn trimsamsa_bounds(rashi: usize, within: f64) -> (f64, f64, usize) {
    // Odd signs (rashi 0, 2, …): Mars 0–5 (Aries), Saturn 5–10 (Aquarius),
    // Jupiter 10–18 (Sagittarius), Mercury 18–25 (Gemini), Venus 25–30 (Libra).
    // Even signs reverse the order with signs in the female/even series.
    let odd = rashi % 2 == 0;
    let table: [(f64, f64, usize); 5] = if odd {
        [
            (0.0, 5.0, 0),   // Aries
            (5.0, 10.0, 10), // Aquarius
            (10.0, 18.0, 8), // Sagittarius
            (18.0, 25.0, 2), // Gemini
            (25.0, 30.0, 6), // Libra
        ]
    } else {
        [
            (0.0, 5.0, 1),    // Taurus
            (5.0, 12.0, 5),   // Virgo
            (12.0, 20.0, 11), // Pisces
            (20.0, 25.0, 9),  // Capricorn
            (25.0, 30.0, 7),  // Scorpio
        ]
    };
    for (start, end, sign) in table {
        if within < end || (end == 30.0 && within < 30.0) {
            return (start, end, sign);
        }
    }
    (25.0, 30.0, table[4].2)
}

/// Sign index (0 = Mesha) of a sidereal longitude in a divisional chart.
pub fn varga_rashi(sidereal_longitude: f64, varga: Varga) -> usize {
    let lon = norm360(sidereal_longitude);
    let rashi = ((lon / 30.0).floor() as usize) % 12;
    let within = lon % 30.0;
    // Half-open parts: a boundary belongs to the later division.
    let part_of = |n: u32| -> usize {
        let size = 30.0 / n as f64;
        ((within / size).floor() as usize).min((n - 1) as usize)
    };
    match varga {
        Varga::D1 => rashi,
        Varga::D2 => {
            // Odd signs: Leo then Cancer; even signs: Cancer then Leo.
            let (odd_first, odd_second) = (4usize, 3usize);
            if rashi % 2 == 0 {
                if within < 15.0 {
                    odd_first
                } else {
                    odd_second
                }
            } else if within < 15.0 {
                odd_second
            } else {
                odd_first
            }
        }
        Varga::D3 => varga_base(rashi, part_of(3) * 4),
        Varga::D4 => varga_base(rashi, part_of(4) * 3),
        Varga::D7 => {
            let base = if rashi % 2 == 0 {
                rashi
            } else {
                varga_base(rashi, 6)
            };
            varga_base(base, part_of(7))
        }
        Varga::D9 => (rashi * 9 + part_of(9)) % 12,
        Varga::D10 => {
            let base = if rashi % 2 == 0 {
                rashi
            } else {
                varga_base(rashi, 8)
            };
            varga_base(base, part_of(10))
        }
        Varga::D11 => varga_base((12 - rashi) % 12, part_of(11)),
        Varga::D12 => varga_base(rashi, part_of(12)),
        Varga::D16 => {
            let base = match rashi % 3 {
                0 => 0, // movable: Aries
                1 => 4, // fixed: Leo
                _ => 8, // dual: Sagittarius
            };
            varga_base(base, part_of(16))
        }
        Varga::D20 => {
            let base = match rashi % 3 {
                0 => 0, // movable: Aries
                1 => 8, // fixed: Sagittarius
                _ => 4, // dual: Leo
            };
            varga_base(base, part_of(20))
        }
        Varga::D24 => {
            let base = if rashi % 2 == 0 { 4 } else { 3 }; // odd Leo, even Cancer
            varga_base(base, part_of(24))
        }
        Varga::D27 => {
            let base = match rashi % 4 {
                0 => 0, // fire: Aries
                1 => 3, // earth: Cancer
                2 => 6, // air: Libra
                _ => 9, // water: Capricorn
            };
            varga_base(base, part_of(27))
        }
        Varga::D30 => trimsamsa_bounds(rashi, within).2,
        Varga::D40 => {
            let base = if rashi % 2 == 0 { 0 } else { 6 }; // odd Aries, even Libra
            varga_base(base, part_of(40))
        }
        Varga::D45 => {
            let base = match rashi % 3 {
                0 => 0,
                1 => 4,
                _ => 8,
            };
            varga_base(base, part_of(45))
        }
        Varga::D60 => varga_base(rashi, part_of(60)),
    }
}

/// Degree (0–30) inside the divisional sign. For D30 the uneven part is scaled
/// linearly to 0–30; for even divisions it is `(degree_in_sign × n) mod 30`.
pub fn varga_degree(sidereal_longitude: f64, varga: Varga) -> f64 {
    let lon = norm360(sidereal_longitude);
    let rashi = ((lon / 30.0).floor() as usize) % 12;
    let within = lon % 30.0;
    match varga {
        Varga::D1 => within,
        Varga::D30 => {
            let (start, end, _) = trimsamsa_bounds(rashi, within);
            ((within - start) / (end - start) * 30.0).clamp(0.0, 30.0)
        }
        other => {
            let n = other.division() as f64;
            let deg = (within * n) % 30.0;
            if deg < 0.0 {
                deg + 30.0
            } else {
                deg
            }
        }
    }
}

/// Navamsa (D9) sign index for a sidereal longitude.
pub fn navamsa_rashi(sidereal_longitude: f64) -> usize {
    varga_rashi(sidereal_longitude, Varga::D9)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tithi {
    /// 1…30 (Shukla 1–15, Krishna 1–15).
    pub number: u8,
    pub paksha: &'static str,
    pub name: String,
}

/// Tithi from the Moon–Sun elongation in degrees.
pub fn tithi_from_elongation(elongation: f64) -> Tithi {
    let elongation = norm360(elongation);
    let index = ((elongation / 12.0).floor() as usize).min(29);
    if index < 15 {
        Tithi {
            number: (index + 1) as u8,
            paksha: "Shukla",
            name: format!("Shukla {}", TITHI_NAMES[index]),
        }
    } else {
        let k = index - 15;
        let name = if k == 14 {
            "Krishna Amavasya".to_string()
        } else {
            format!("Krishna {}", TITHI_NAMES[k])
        };
        Tithi {
            number: (index + 1) as u8,
            paksha: "Krishna",
            name,
        }
    }
}

/// Nitya yoga from the sum of sidereal Sun and Moon longitudes.
pub fn yoga_from_longitudes(sun_sidereal: f64, moon_sidereal: f64) -> (usize, &'static str) {
    let sum = norm360(sun_sidereal + moon_sidereal);
    let idx = ((sum / (360.0 / 27.0)).floor() as usize).min(26);
    (idx + 1, YOGA_NAMES[idx])
}

/// Karana (half-tithi) from the Moon–Sun elongation.
pub fn karana_from_elongation(elongation: f64) -> (usize, String) {
    let idx = (((norm360(elongation)) / 6.0).floor() as usize).min(59);
    let name = if idx == 0 {
        "Kimstughna".to_string()
    } else if idx <= 56 {
        KARANA_MOVABLE[(idx - 1) % 7].to_string()
    } else {
        ["Shakuni", "Chatushpada", "Naga"][idx - 57].to_string()
    };
    (idx + 1, name)
}

/// One graha in a Vedic chart.
#[derive(Debug, Clone, PartialEq)]
pub struct VedicPlanet {
    pub graha: Graha,
    /// Sidereal longitude, `[0, 360)`.
    pub longitude: f64,
    /// Rashi index, 0 = Mesha.
    pub rashi: usize,
    pub degree_in_sign: f64,
    /// Nakshatra index, 0 = Ashwini.
    pub nakshatra: usize,
    pub pada: u8,
    /// Navamsa rashi index.
    pub navamsa: usize,
    /// Whole-sign house from the Lagna (1…12).
    pub house: usize,
    pub retrograde: bool,
}

impl VedicPlanet {
    pub fn rashi_name(&self) -> &'static str {
        RASHI_NAMES[self.rashi]
    }

    pub fn nakshatra_name(&self) -> &'static str {
        NAKSHATRA_NAMES[self.nakshatra]
    }
}

/// A Vedic graha aspect (drishti) from one graha to another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrahaAspect {
    pub from: Graha,
    pub to: Graha,
    /// House counted from the aspecting graha: 1 = same sign, 7 = opposite.
    pub offset: usize,
    /// Sign index of the aspected graha (0 = Mesha).
    pub target_rashi: usize,
}

impl fmt::Display for GrahaAspect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} → {} ({}th)",
            self.from.name(),
            self.to.name(),
            self.offset
        )
    }
}

/// Houses (counted from the graha's own sign) that a graha aspects.
///
/// All grahas aspect the 7th. By the classical Parashara rule Mars adds the
/// 4th and 8th, Jupiter the 5th and 9th, and Saturn the 3rd and 10th. Schools
/// differ on Rahu/Ketu; this engine uses only the 7th aspect for the nodes.
pub fn graha_aspect_offsets(graha: Graha) -> &'static [usize] {
    match graha {
        Graha::Mars => &[4, 7, 8],
        Graha::Jupiter => &[5, 7, 9],
        Graha::Saturn => &[3, 7, 10],
        Graha::Sun | Graha::Moon | Graha::Mercury | Graha::Venus | Graha::Rahu | Graha::Ketu => {
            &[7]
        }
    }
}

/// Compute all graha drishti among the nine grahas of a chart.
pub fn compute_graha_aspects(planets: &[VedicPlanet]) -> Vec<GrahaAspect> {
    let mut aspects = Vec::new();
    for from in planets {
        for to in planets {
            if from.graha == to.graha {
                continue;
            }
            let offset = (to.rashi + 12 - from.rashi) % 12 + 1;
            if graha_aspect_offsets(from.graha).contains(&offset) {
                aspects.push(GrahaAspect {
                    from: from.graha,
                    to: to.graha,
                    offset,
                    target_rashi: to.rashi,
                });
            }
        }
    }
    aspects
}

/// One Vimshottari antardasha (bhukti) inside a mahadasha.
#[derive(Debug, Clone, PartialEq)]
pub struct Antardasha {
    pub lord: Graha,
    pub start_jd: f64,
    pub end_jd: f64,
    pub start_age_years: f64,
    pub years: f64,
}

/// One Vimshottari mahadasha.
#[derive(Debug, Clone, PartialEq)]
pub struct DashaPeriod {
    pub lord: Graha,
    pub start_jd: f64,
    pub end_jd: f64,
    pub start_age_years: f64,
    pub years: f64,
    /// Nine antardashas of this mahadasha. For the first mahadasha the
    /// antardashas are reckoned from its conceptual full-length start, so the
    /// earliest ones can predate birth (negative `start_age_years`).
    pub antardashas: Vec<Antardasha>,
}

/// Vimshottari dasha sequence starting at birth.
#[derive(Debug, Clone, PartialEq)]
pub struct Vimshottari {
    /// Lord of the birth nakshatra.
    pub birth_lord: Graha,
    /// Fraction of that lord's period remaining at birth, in years.
    pub balance_years: f64,
    pub periods: Vec<DashaPeriod>,
    pub notes: Vec<String>,
}

/// A complete Vedic chart.
#[derive(Debug, Clone, PartialEq)]
pub struct VedicChart {
    pub moment: Moment,
    pub latitude: f64,
    pub longitude_east: f64,
    /// Ayanamsa convention used for this chart.
    pub ayanamsa_kind: Ayanamsa,
    /// Ayanamsa value in degrees.
    pub ayanamsa: f64,
    /// Tropical ascendant (for reference).
    pub tropical_ascendant: f64,
    /// Sidereal ascendant (Lagna).
    pub ascendant: f64,
    pub lagna_rashi: usize,
    pub lagna_nakshatra: usize,
    pub lagna_pada: u8,
    pub lagna_navamsa: usize,
    pub planets: Vec<VedicPlanet>,
    /// Graha drishti among the nine grahas.
    pub aspects: Vec<GrahaAspect>,
    pub tithi: Tithi,
    /// (1-based index, name)
    pub yoga: (usize, &'static str),
    /// (1-based index, name)
    pub karana: (usize, String),
    pub vaara: &'static str,
    pub dasha: Vimshottari,
    pub notes: Vec<String>,
}

impl VedicChart {
    pub fn lagna_rashi_name(&self) -> &'static str {
        RASHI_NAMES[self.lagna_rashi]
    }

    pub fn planet(&self, graha: Graha) -> Option<&VedicPlanet> {
        self.planets.iter().find(|p| p.graha == graha)
    }

    /// Lagna sign in a divisional chart (D1…D60).
    pub fn varga_lagna(&self, varga: Varga) -> usize {
        varga_rashi(self.ascendant, varga)
    }

    /// Sign of a graha in a divisional chart (D1…D60).
    pub fn varga_sign(&self, graha: Graha, varga: Varga) -> Option<usize> {
        self.planet(graha).map(|p| varga_rashi(p.longitude, varga))
    }

    /// All graha aspects cast by one graha.
    pub fn aspects_from(&self, graha: Graha) -> Vec<&GrahaAspect> {
        self.aspects.iter().filter(|a| a.from == graha).collect()
    }
}

const VIMSHOTTARI_LORDS: [Graha; 9] = [
    Graha::Ketu,
    Graha::Venus,
    Graha::Sun,
    Graha::Moon,
    Graha::Mars,
    Graha::Rahu,
    Graha::Jupiter,
    Graha::Saturn,
    Graha::Mercury,
];
const VIMSHOTTARI_YEARS: [f64; 9] = [7.0, 20.0, 6.0, 10.0, 7.0, 18.0, 16.0, 19.0, 17.0];
const TROPICAL_YEAR_DAYS: f64 = 365.2425;

/// Build the Vimshottari mahadasha sequence from the Moon's sidereal longitude.
pub fn vimshottari(moon_sidereal: f64, birth_jd: f64) -> Vimshottari {
    let size = 360.0 / 27.0;
    let lon = norm360(moon_sidereal);
    let nak = ((lon / size).floor() as usize).min(26);
    let within = lon - (nak as f64) * size;
    let fraction = (within / size).clamp(0.0, 1.0);
    let start_lord_index = nak % 9;
    let birth_lord = VIMSHOTTARI_LORDS[start_lord_index];
    let full_years = VIMSHOTTARI_YEARS[start_lord_index];
    let balance_years = (1.0 - fraction) * full_years;

    let mut periods = Vec::with_capacity(9);
    let mut cursor_jd = birth_jd;
    let mut cursor_age = 0.0;
    for k in 0..9 {
        let idx = (start_lord_index + k) % 9;
        let years = if k == 0 {
            balance_years
        } else {
            VIMSHOTTARI_YEARS[idx]
        };
        let end_jd = cursor_jd + years * TROPICAL_YEAR_DAYS;
        let full_years = VIMSHOTTARI_YEARS[idx];
        // For the first (partial) mahadasha the antardashas are reckoned from
        // the conceptual full-length start, which lies before birth.
        let full_start_jd = end_jd - full_years * TROPICAL_YEAR_DAYS;
        let mut antardashas = Vec::with_capacity(9);
        let mut cursor = full_start_jd;
        for j in 0..9 {
            let sub_idx = (idx + j) % 9;
            let sub_years = full_years * VIMSHOTTARI_YEARS[sub_idx] / 120.0;
            let sub_end = cursor + sub_years * TROPICAL_YEAR_DAYS;
            antardashas.push(Antardasha {
                lord: VIMSHOTTARI_LORDS[sub_idx],
                start_jd: cursor,
                end_jd: sub_end,
                start_age_years: (cursor - birth_jd) / TROPICAL_YEAR_DAYS,
                years: sub_years,
            });
            cursor = sub_end;
        }
        periods.push(DashaPeriod {
            lord: VIMSHOTTARI_LORDS[idx],
            start_jd: cursor_jd,
            end_jd,
            start_age_years: cursor_age,
            years,
            antardashas,
        });
        cursor_jd = end_jd;
        cursor_age += years;
    }
    Vimshottari {
        birth_lord,
        balance_years,
        periods,
        notes: vec![
            "Vimshottari uses 365.2425-day years; some schools use 360-day years.".to_string(),
            "Each mahadasha contains nine antardashas; for the first mahadasha they are reckoned from its conceptual start and may predate birth.".to_string(),
        ],
    }
}

/// Options for [`compute_vedic_with_options`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VedicOptions {
    pub ayanamsa: Ayanamsa,
}

/// Compute a Vedic chart using Lahiri ayanamsa and default conventions.
pub fn compute_vedic(moment: Moment, latitude: f64, longitude_east: f64) -> Result<VedicChart> {
    compute_vedic_with_options(moment, latitude, longitude_east, &VedicOptions::default())
}

/// Compute a Vedic (sidereal, whole-sign) chart with the chosen ayanamsa.
pub fn compute_vedic_with_options(
    moment: Moment,
    latitude: f64,
    longitude_east: f64,
    options: &VedicOptions,
) -> Result<VedicChart> {
    validate_geo(latitude, longitude_east)?;
    let jd = moment.jd_ut();
    let ayanamsa = options.ayanamsa.value(jd);

    let tropical_asc = tropical_ascendant(jd, latitude, longitude_east)?;
    let asc_sidereal = norm360(tropical_asc - ayanamsa);
    let lagna_rashi = ((asc_sidereal / 30.0).floor() as usize).min(11);
    let lagna_nakshatra = nakshatra_index(asc_sidereal);
    let lagna_pada = nakshatra_pada(asc_sidereal);
    let lagna_navamsa = navamsa_rashi(asc_sidereal);

    let mut planets = Vec::with_capacity(9);
    for graha in Graha::ALL {
        let lon = graha.sidereal_longitude(jd, ayanamsa);
        let rashi = ((lon / 30.0).floor() as usize).min(11);
        planets.push(VedicPlanet {
            graha,
            longitude: lon,
            rashi,
            degree_in_sign: lon % 30.0,
            nakshatra: nakshatra_index(lon),
            pada: nakshatra_pada(lon),
            navamsa: navamsa_rashi(lon),
            house: (rashi + 12 - lagna_rashi) % 12 + 1,
            retrograde: graha.is_retrograde(jd),
        });
    }

    let sun = planets
        .iter()
        .find(|p| p.graha == Graha::Sun)
        .expect("Sun present")
        .longitude;
    let moon = planets
        .iter()
        .find(|p| p.graha == Graha::Moon)
        .expect("Moon present")
        .longitude;
    let elongation = norm360(moon - sun);
    let tithi = tithi_from_elongation(elongation);
    let yoga = yoga_from_longitudes(sun, moon);
    let karana = karana_from_elongation(elongation);
    let weekday = weekday_from_jdn(moment.local_jdn()) as usize;
    let vaara = VAARA_NAMES[weekday % 7];
    let dasha = vimshottari(moon, jd);
    let aspects = compute_graha_aspects(&planets);

    Ok(VedicChart {
        moment,
        latitude,
        longitude_east,
        ayanamsa_kind: options.ayanamsa,
        ayanamsa,
        tropical_ascendant: tropical_asc,
        ascendant: asc_sidereal,
        lagna_rashi,
        lagna_nakshatra,
        lagna_pada,
        lagna_navamsa,
        planets,
        aspects,
        tithi,
        yoga,
        karana,
        vaara,
        dasha,
        notes: vec![
            format!(
                "{} ayanamsa (Lahiri fit to a yearly Swiss-Ephemeris table; KP/Raman with fixed offsets).",
                options.ayanamsa.name()
            ),
            "Rahu/Ketu use the mean lunar node; houses are whole-sign from the Lagna.".to_string(),
            "Graha drishti follows the classical Parashara offsets; Rahu/Ketu cast only the 7th aspect here (schools differ).".to_string(),
            "Vaara follows the local civil weekday, not sunrise-based Vedic day reckoning."
                .to_string(),
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::CivilDateTime;

    #[test]
    fn ayanamsa_matches_reference_table() {
        let jd = CivilDateTime::new(2024, 1, 1, 0, 0, 0.0).unwrap().jd();
        let a = lahiri_ayanamsa(jd);
        assert!((a - 24.192_344).abs() < 0.0005, "ayanamsa {a}");
        let jd2000 = CivilDateTime::new(2000, 1, 1, 0, 0, 0.0).unwrap().jd();
        assert!((lahiri_ayanamsa(jd2000) - 23.857_073).abs() < 1e-6);
        let jd2025 = CivilDateTime::new(2025, 1, 1, 0, 0, 0.0).unwrap().jd();
        assert!((lahiri_ayanamsa(jd2025) - 24.206_343).abs() < 0.001);
    }

    #[test]
    fn nakshatra_and_pada_boundaries() {
        let size = 360.0 / 27.0;
        assert_eq!(nakshatra_index(0.0), 0);
        assert_eq!(nakshatra_index(size - 0.001), 0);
        assert_eq!(nakshatra_index(size + 0.001), 1);
        assert_eq!(nakshatra_index(359.999), 26);
        assert_eq!(nakshatra_pada(0.0), 1);
        assert_eq!(nakshatra_pada(size / 4.0 - 0.001), 1);
        assert_eq!(nakshatra_pada(size / 4.0 + 0.001), 2);
        assert_eq!(nakshatra_pada(size - 0.001), 4);
        assert_eq!(nakshatra_index(40.0), 3); // Rohini
        assert_eq!(NAKSHATRA_NAMES[3], "Rohini");
    }

    #[test]
    fn navamsa_standard_examples() {
        assert_eq!(navamsa_rashi(0.0), 0); // Aries 0° → Aries
        assert_eq!(navamsa_rashi(3.0), 0); // still the first navamsa
        assert_eq!(navamsa_rashi(3.5), 1); // Aries 3°30 → Taurus
        assert_eq!(navamsa_rashi(30.0), 9); // Taurus 0° → Capricorn
        assert_eq!(navamsa_rashi(33.5), 10); // Taurus 3°30 → Aquarius
        assert_eq!(navamsa_rashi(60.0), 6); // Gemini 0° → Libra
        assert_eq!(navamsa_rashi(90.0), 3); // Cancer 0° → Cancer
        assert_eq!(navamsa_rashi(359.9), 11); // Pisces end → Pisces
    }

    #[test]
    fn tithi_karana_yoga_helpers() {
        let t0 = tithi_from_elongation(0.0);
        assert_eq!(t0.name, "Shukla Pratipada");
        assert_eq!(t0.number, 1);
        let full = tithi_from_elongation(179.9);
        assert_eq!(full.name, "Shukla Purnima");
        assert_eq!(full.number, 15);
        let after_full = tithi_from_elongation(180.1);
        assert_eq!(after_full.name, "Krishna Pratipada");
        assert_eq!(after_full.number, 16);
        let new_moon = tithi_from_elongation(359.9);
        assert_eq!(new_moon.name, "Krishna Amavasya");
        assert_eq!(new_moon.number, 30);
        assert_eq!(karana_from_elongation(0.0).1, "Kimstughna");
        assert_eq!(karana_from_elongation(6.5), (2, "Bava".to_string()));
        assert_eq!(karana_from_elongation(359.9), (60, "Naga".to_string()));
        assert_eq!(yoga_from_longitudes(0.0, 0.0), (1, "Vishkambha"));
    }

    #[test]
    fn chart_sun_sign_january_2024() {
        let m = Moment::parse("2024-01-01 12:00 +05:30", 0).unwrap();
        let c = compute_vedic(m, 28.6139, 77.2090).unwrap();
        let sun = c.planet(Graha::Sun).unwrap();
        // Tropical Sun ≈ 280.3°; minus Lahiri ≈ 24.19° → sidereal ≈ 256.1°.
        assert_eq!(sun.rashi_name(), "Dhanu");
        assert!((sun.longitude - 256.1).abs() < 0.2, "sun {}", sun.longitude);
        assert_eq!(sun.nakshatra_name(), "Purva Ashadha");
        assert_eq!(sun.house, (sun.rashi + 12 - c.lagna_rashi) % 12 + 1);
        for p in &c.planets {
            assert!((1..=12).contains(&p.house));
            assert!((1..=4).contains(&p.pada));
        }
        // Computers should not crash on the Ketu = Rahu + 180° relation.
        let rahu = c.planet(Graha::Rahu).unwrap();
        let ketu = c.planet(Graha::Ketu).unwrap();
        assert!((norm360(rahu.longitude + 180.0) - ketu.longitude).abs() < 1e-9);
    }

    #[test]
    fn vimshottari_balance_and_sequence() {
        // Moon at the start of Ashwini: Ketu (7 years) full balance.
        let v = vimshottari(0.0, 2_460_000.5);
        assert_eq!(v.birth_lord, Graha::Ketu);
        assert!((v.balance_years - 7.0).abs() < 1e-9);
        assert_eq!(v.periods.len(), 9);
        assert_eq!(v.periods[0].lord, Graha::Ketu);
        assert_eq!(v.periods[1].lord, Graha::Venus);
        assert!((v.periods[0].years - 7.0).abs() < 1e-9);
        // Halfway through Ashwini: 3.5 years of Ketu left.
        let half = vimshottari(360.0 / 27.0 / 2.0, 2_460_000.5);
        assert!((half.balance_years - 3.5).abs() < 1e-9);
        // Mid-Rohini (nakshatra 3) → index 3 → Moon lord.
        let moon_lord = vimshottari((3.0 + 0.5) * (360.0 / 27.0), 2_460_000.5);
        assert_eq!(moon_lord.birth_lord, Graha::Moon);
        // Periods are contiguous and start at birth.
        for w in v.periods.windows(2) {
            assert!((w[0].end_jd - w[1].start_jd).abs() < 1e-9);
        }
    }

    #[test]
    fn vaara_uses_local_weekday() {
        // 2024-01-01 was a Monday.
        let m = Moment::parse("2024-01-01 12:00 +07:00", 0).unwrap();
        let c = compute_vedic(m, 13.75, 100.5).unwrap();
        assert!(c.vaara.contains("Monday"));
    }

    #[test]
    fn ayanamsa_variants_match_reference_values() {
        let jd2000 = CivilDateTime::new(2000, 1, 1, 0, 0, 0.0).unwrap().jd();
        let la = Ayanamsa::Lahiri.value(jd2000);
        let kp = Ayanamsa::Krishnamurti.value(jd2000);
        let ra = Ayanamsa::Raman.value(jd2000);
        // Reference table (Rani Astro): 2000-01-01 KP 23°45′38″, Raman 22°24′40″.
        assert!((kp - 23.760_556).abs() < 0.0005, "KP at 2000: {kp}");
        assert!((ra - 22.411_111).abs() < 0.0005, "Raman at 2000: {ra}");
        assert!(la > kp && kp > ra);
        let jd2025 = CivilDateTime::new(2025, 1, 1, 0, 0, 0.0).unwrap().jd();
        assert!((Ayanamsa::Krishnamurti.value(jd2025) - 24.109_722).abs() < 0.001);
        assert!((Ayanamsa::Raman.value(jd2025) - 22.760_278).abs() < 0.001);
        assert_eq!("KP".parse::<Ayanamsa>().unwrap(), Ayanamsa::Krishnamurti);
        assert_eq!("raman".parse::<Ayanamsa>().unwrap(), Ayanamsa::Raman);
        assert_eq!(
            "chitrapaksha".parse::<Ayanamsa>().unwrap(),
            Ayanamsa::Lahiri
        );
        assert!("not-an-ayanamsa".parse::<Ayanamsa>().is_err());

        let m = Moment::parse("2024-01-01 12:00 +05:30", 0).unwrap();
        let chart = compute_vedic_with_options(
            m,
            28.6139,
            77.2090,
            &VedicOptions {
                ayanamsa: Ayanamsa::Krishnamurti,
            },
        )
        .unwrap();
        assert_eq!(chart.ayanamsa_kind, Ayanamsa::Krishnamurti);
        assert!((chart.ayanamsa - Ayanamsa::Krishnamurti.value(m.jd_ut())).abs() < 1e-12);
        assert_eq!(chart.planet(Graha::Sun).unwrap().rashi_name(), "Dhanu");
        assert!(chart.notes[0].contains("Krishnamurti"));
    }

    #[test]
    fn varga_worked_example_and_boundaries() {
        // Worked example: sidereal 256.859923° = Sagittarius 16.859923°.
        let lon = 256.859_923;
        assert_eq!(varga_rashi(lon, Varga::D1), 8);
        assert_eq!(varga_rashi(lon, Varga::D2), 3); // Cancer
        assert_eq!(varga_rashi(lon, Varga::D9), 5); // Virgo
        assert_eq!(varga_rashi(lon, Varga::D11), 10); // Aquarius
        assert_eq!(varga_rashi(lon, Varga::D30), 8); // Sagittarius

        // D2 Hora: odd signs Leo→Cancer, even signs Cancer→Leo.
        assert_eq!(varga_rashi(10.0, Varga::D2), 4);
        assert_eq!(varga_rashi(20.0, Varga::D2), 3);
        assert_eq!(varga_rashi(40.0, Varga::D2), 3);
        assert_eq!(varga_rashi(50.0, Varga::D2), 4);
        // D3: same sign, 5th, 9th.
        assert_eq!(varga_rashi(5.0, Varga::D3), 0);
        assert_eq!(varga_rashi(15.0, Varga::D3), 4);
        assert_eq!(varga_rashi(25.0, Varga::D3), 8);
        // D10: odd from same sign, even from the 9th.
        assert_eq!(varga_rashi(2.0, Varga::D10), 0);
        assert_eq!(varga_rashi(27.0, Varga::D10), 9);
        // Taurus 5° is in its second dasamsa, counted from Capricorn → Aquarius.
        assert_eq!(varga_rashi(35.0, Varga::D10), 10);
        // D12: always from the same sign.
        assert_eq!(varga_rashi(25.0, Varga::D12), 10);
        // D30 unequal parts for odd (Aries) and even (Taurus) signs.
        for (lon, expected) in [
            (3.0, 0),  // Aries: Mars → Aries
            (33.0, 1), // Taurus: Venus → Taurus
            (26.0, 6), // Aries: Venus → Libra
            (56.0, 7), // Taurus: Mars → Scorpio
            (11.0, 8), // Aries: Jupiter → Sagittarius
            (41.0, 5), // Taurus: Mercury → Virgo
            (20.0, 2), // Aries: Mercury from 18 → Gemini
            (50.0, 9), // Taurus: Saturn from 20 → Capricorn
        ] {
            assert_eq!(varga_rashi(lon, Varga::D30), expected, "D30 at {lon}");
        }
        // D40 odd from Aries, even from Libra.
        assert_eq!(varga_rashi(0.8, Varga::D40), 1);
        assert_eq!(varga_rashi(30.8, Varga::D40), 7);
        // D60 from the same sign in half-degree steps.
        assert_eq!(varga_rashi(0.6, Varga::D60), 1);
        assert_eq!(varga_rashi(30.6, Varga::D60), 2);
        // Half-open boundaries: 3°20′ of Aries starts the second navamsa.
        assert_eq!(varga_rashi(3.0 + 1.0 / 3.0 + 1e-9, Varga::D9), 1);
        // Degree within varga: (5° in Taurus) in D10 is 20° of its varga sign.
        assert!((varga_degree(35.0, Varga::D10) - 20.0).abs() < 1e-9);
        assert!((varga_degree(6.0, Varga::D30) - 6.0).abs() < 1e-9);
        assert_eq!(Varga::ALL.len(), 17);
        assert_eq!(Varga::D60.division(), 60);
    }

    #[test]
    fn chart_varga_helpers_agree_with_planets() {
        let m = Moment::parse("2024-01-01 12:00 +05:30", 0).unwrap();
        let c = compute_vedic(m, 28.6139, 77.2090).unwrap();
        assert_eq!(c.varga_lagna(Varga::D1), c.lagna_rashi);
        assert_eq!(c.varga_lagna(Varga::D9), c.lagna_navamsa);
        for p in &c.planets {
            assert_eq!(c.varga_sign(p.graha, Varga::D1), Some(p.rashi));
            assert_eq!(c.varga_sign(p.graha, Varga::D9), Some(p.navamsa));
            for varga in Varga::ALL {
                let sign = c.varga_sign(p.graha, varga).unwrap();
                assert!(sign < 12);
            }
        }
    }

    #[test]
    fn graha_drishti_offsets_and_chart_aspects() {
        assert_eq!(graha_aspect_offsets(Graha::Sun), &[7]);
        assert_eq!(graha_aspect_offsets(Graha::Moon), &[7]);
        assert_eq!(graha_aspect_offsets(Graha::Mars), &[4, 7, 8]);
        assert_eq!(graha_aspect_offsets(Graha::Jupiter), &[5, 7, 9]);
        assert_eq!(graha_aspect_offsets(Graha::Saturn), &[3, 7, 10]);
        assert_eq!(graha_aspect_offsets(Graha::Rahu), &[7]);
        assert_eq!(graha_aspect_offsets(Graha::Ketu), &[7]);

        let m = Moment::parse("2024-01-01 12:00 +05:30", 0).unwrap();
        let c = compute_vedic(m, 28.6139, 77.2090).unwrap();
        for aspect in &c.aspects {
            assert_ne!(aspect.from, aspect.to);
            let from = c.planet(aspect.from).unwrap();
            let to = c.planet(aspect.to).unwrap();
            let offset = (to.rashi + 12 - from.rashi) % 12 + 1;
            assert_eq!(aspect.offset, offset);
            assert!(graha_aspect_offsets(aspect.from).contains(&aspect.offset));
            assert_eq!(aspect.target_rashi, to.rashi);
        }
        let saturn_aspects: Vec<_> = c.aspects_from(Graha::Saturn);
        assert!(saturn_aspects
            .iter()
            .all(|a| matches!(a.offset, 3 | 7 | 10)));
        // Every pair of grahas is checked, so the count equals a direct scan.
        let mut expected = 0usize;
        for from in &c.planets {
            for to in &c.planets {
                if from.graha == to.graha {
                    continue;
                }
                let offset = (to.rashi + 12 - from.rashi) % 12 + 1;
                if graha_aspect_offsets(from.graha).contains(&offset) {
                    expected += 1;
                }
            }
        }
        assert_eq!(c.aspects.len(), expected);
    }

    #[test]
    fn antardashas_are_proportional_and_contiguous() {
        let v = vimshottari(0.0, 2_460_000.5);
        let first = &v.periods[0];
        assert_eq!(first.antardashas.len(), 9);
        assert_eq!(first.antardashas[0].lord, Graha::Ketu);
        assert_eq!(first.antardashas[1].lord, Graha::Venus);
        // Ketu–Ketu = 7 × 7 / 120 years.
        assert!((first.antardashas[0].years - 49.0 / 120.0).abs() < 1e-12);
        let sum: f64 = first.antardashas.iter().map(|a| a.years).sum();
        assert!((sum - 7.0).abs() < 1e-9);
        assert!((first.antardashas.last().unwrap().end_jd - first.end_jd).abs() < 1e-9);
        for w in first.antardashas.windows(2) {
            assert!((w[0].end_jd - w[1].start_jd).abs() < 1e-9);
        }
        for md in &v.periods {
            assert_eq!(md.antardashas.len(), 9);
            assert_eq!(md.antardashas[0].lord, md.lord);
        }
        // Halfway through Ashwini: the first antardasha began 3.5 years before birth.
        let half = vimshottari(360.0 / 27.0 / 2.0, 2_460_000.5);
        let first_ad = &half.periods[0].antardashas[0];
        assert!((first_ad.start_age_years + 3.5).abs() < 1e-9);
        assert!((half.periods[0].end_jd - half.periods[1].start_jd).abs() < 1e-9);
    }
}
