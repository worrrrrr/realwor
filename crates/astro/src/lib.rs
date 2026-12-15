//! `astro` — four astrology traditions on one shared astronomy core.
//!
//! * [`bazi`] — Chinese Four Pillars (BaZi)
//! * [`vedic`] — Indian / Vedic astrology (Jyotish)
//! * [`western`] — Western tropical astrology
//! * [`human_design`] — Human Design bodygraph
//!
//! All calculations are self-contained (no external ephemeris files) and are
//! based on the low-precision analytical algorithms of Meeus, Schlyter and the
//! JPL approximate planetary elements. Positions are typically within a few
//! arcminutes for the Sun, Moon and planets (outer planets can be further off)
//! and are intended for learning, exploration and application prototyping —
//! not for professional ephemerides or precise event timing.

pub mod bazi;
pub mod ephemeris;
pub mod human_design;
pub mod interpret;
pub mod places;
pub mod time;
pub mod transit;
pub mod vedic;
pub mod western;

use std::fmt;

/// Errors shared by all astrology engines.
#[derive(Debug, Clone, PartialEq)]
pub enum AstroError {
    InvalidDateTime(String),
    InvalidOffset(String),
    InvalidCoordinate(String),
    InvalidInput(String),
    Unsupported(String),
    Calculation(String),
}

impl fmt::Display for AstroError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AstroError::InvalidDateTime(s) => write!(f, "invalid date/time: {s}"),
            AstroError::InvalidOffset(s) => write!(f, "invalid UTC offset: {s}"),
            AstroError::InvalidCoordinate(s) => write!(f, "invalid coordinate: {s}"),
            AstroError::InvalidInput(s) => write!(f, "invalid input: {s}"),
            AstroError::Unsupported(s) => write!(f, "unsupported: {s}"),
            AstroError::Calculation(s) => write!(f, "calculation failed: {s}"),
        }
    }
}

impl std::error::Error for AstroError {}

pub type Result<T> = std::result::Result<T, AstroError>;
