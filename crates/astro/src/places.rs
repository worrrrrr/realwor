//! A small offline place lookup for the one-line quick report.
//!
//! Coordinates for Thai provinces are approximate city/province-centre values
//! (the data file records the convention). The built-in table intentionally
//! contains no DST-observing locations: use the full commands with an explicit
//! `--tz` and `--lat/--lon` for historical or DST-sensitive charts.

/// One built-in place.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub name: String,
    pub thai_name: String,
    pub country: String,
    pub latitude: f64,
    pub longitude: f64,
    pub utc_offset_minutes: i32,
    pub aliases: Vec<String>,
}

impl Place {
    pub fn label(&self) -> String {
        if self.thai_name.is_empty() {
            format!("{}, {}", self.name, self.country)
        } else {
            format!("{} / {} ({})", self.name, self.thai_name, self.country)
        }
    }
}

const PLACES_TSV: &str = include_str!("../data/places.tsv");

fn normalize(query: &str) -> String {
    let mut cleaned = String::with_capacity(query.len());
    for character in query.chars() {
        if character.is_alphanumeric() || is_thai(character) {
            cleaned.extend(character.to_lowercase());
        } else {
            cleaned.push(' ');
        }
    }
    let mut words: Vec<String> = cleaned
        .split_whitespace()
        .map(|word| word.to_string())
        .collect();
    words.retain(|word| {
        !matches!(
            word.as_str(),
            "thailand"
                | "ประเทศไทย"
                | "province"
                | "changwat"
                | "จังหวัด"
                | "จ"
                | "country"
        )
    });
    // Thai province prefixes are commonly written without a space
    // ("จังหวัดยะลา"), so strip them from the start of a token as well.
    let mut normalized = Vec::new();
    for word in words {
        if let Some(rest) = word.strip_prefix("จังหวัด") {
            if !rest.is_empty() {
                normalized.push(rest.to_string());
            }
        } else {
            normalized.push(word);
        }
    }
    normalized.join(" ")
}

fn is_thai(character: char) -> bool {
    ('\u{0E00}'..='\u{0E7F}').contains(&character)
}

fn parse_places() -> Vec<Place> {
    let mut places = Vec::new();
    for line in PLACES_TSV.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split('|').collect();
        if fields.len() < 7 {
            continue;
        }
        let latitude = fields[3].trim().parse::<f64>().unwrap_or(f64::NAN);
        let longitude = fields[4].trim().parse::<f64>().unwrap_or(f64::NAN);
        let offset = fields[5].trim().parse::<i32>().unwrap_or(i32::MIN);
        if !latitude.is_finite() || !longitude.is_finite() || offset == i32::MIN {
            continue;
        }
        let aliases = fields[6]
            .split(',')
            .map(|alias| alias.trim().to_string())
            .filter(|alias| !alias.is_empty())
            .collect();
        places.push(Place {
            name: fields[0].trim().to_string(),
            thai_name: fields[1].trim().to_string(),
            country: fields[2].trim().to_string(),
            latitude,
            longitude,
            utc_offset_minutes: offset,
            aliases,
        });
    }
    places
}

/// Look up a place by English name, Thai name, or alias. Matching is
/// case-insensitive, ignores punctuation, and accepts a trailing country or
/// province marker such as "Yala, Thailand" or "จังหวัดยะลา".
pub fn find_place(query: &str) -> Option<Place> {
    let target = normalize(query);
    if target.is_empty() {
        return None;
    }
    let places = parse_places();
    for place in &places {
        let mut candidates = vec![
            normalize(&place.name),
            normalize(&place.thai_name),
            normalize(&format!("{} {}", place.name, place.country)),
            normalize(&format!("{} {}", place.thai_name, place.country)),
            normalize(&format!("{} {}", place.name, place.thai_name)),
        ];
        for alias in &place.aliases {
            candidates.push(normalize(alias));
            candidates.push(normalize(&format!("{} {}", alias, place.country)));
        }
        if candidates.iter().any(|candidate| candidate == &target) {
            return Some(place.clone());
        }
    }
    None
}

/// All built-in places, mainly useful for documentation and tests.
pub fn all_places() -> Vec<Place> {
    parse_places()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_yala_in_several_forms() {
        for query in ["Yala", "yala", "ยะลา", "จังหวัดยะลา", "Yala, Thailand"]
        {
            let place = find_place(query).unwrap_or_else(|| panic!("missing {query}"));
            assert_eq!(place.country, "Thailand");
            assert!((place.latitude - 6.5411).abs() < 1e-9, "{query}");
            assert!((place.longitude - 101.2804).abs() < 1e-9, "{query}");
            assert_eq!(place.utc_offset_minutes, 420);
        }
    }

    #[test]
    fn finds_thai_aliases_and_international_places() {
        assert_eq!(find_place("Chonburi").unwrap().name, "Chon Buri");
        assert_eq!(find_place("Bangkok").unwrap().name, "Bangkok");
        assert_eq!(find_place("กรุงเทพมหานคร").unwrap().name, "Bangkok");
        assert_eq!(find_place("กทม").unwrap().name, "Bangkok");
        assert_eq!(find_place("Vientiane").unwrap().utc_offset_minutes, 420);
        assert_eq!(find_place("Singapore").unwrap().utc_offset_minutes, 480);
        assert_eq!(find_place("Tokyo").unwrap().utc_offset_minutes, 540);
    }

    #[test]
    fn built_in_thai_province_count_is_complete() {
        let thai = all_places()
            .into_iter()
            .filter(|place| place.country == "Thailand")
            .count();
        assert_eq!(thai, 77, "expected all 77 Thai provinces");
    }

    #[test]
    fn unknown_place_returns_none() {
        assert!(find_place("Atlantis").is_none());
        assert!(find_place("").is_none());
    }
}
