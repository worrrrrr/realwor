use std::fmt::Write as _;

use agent_core::json::Json;
use agent_core::model::Profile;
use agent_core::{AppError, Result};
use astro::bazi::{compute_bazi, BaziOptions, Element, Gender};
use astro::ephemeris::Body;
use astro::human_design::compute_human_design;
use astro::interpret::{
    interpret_bazi, interpret_human_design, interpret_reading, interpret_vedic, interpret_western,
};
use astro::time::Moment;
use astro::vedic::{compute_vedic_with_options, Ayanamsa, VedicOptions, RASHI_NAMES};
use astro::western::{compute_western, format_zodiac_longitude, HouseSystem};

use crate::{optional_str, timezone_offset_minutes, Outcome, ToolContext};

enum System {
    Bazi,
    Vedic,
    Western,
    HumanDesign,
    Reading,
}

fn parse_system(input: &Json) -> Result<System> {
    let raw = input
        .get_str("system")
        .unwrap_or("reading")
        .trim()
        .to_ascii_lowercase();
    let normalized = raw.replace(['-', ' '], "_");
    match normalized.as_str() {
        "bazi" | "ba_zi" | "four_pillars" | "fourpillars" | "八字" => Ok(System::Bazi),
        "vedic" | "jyotish" | "vedic_astrology" => Ok(System::Vedic),
        "western" | "tropical" | "western_astrology" => Ok(System::Western),
        "human_design" | "humandesign" | "hd" => Ok(System::HumanDesign),
        "reading" | "full" | "all" | "synthesis" => Ok(System::Reading),
        other => Err(AppError::invalid(format!(
            "unknown astrology system '{other}' (use bazi, vedic, western, human_design or reading)"
        ))),
    }
}

fn parse_gender(value: Option<&str>) -> Result<Option<Gender>> {
    let Some(value) = value else {
        return Ok(None);
    };
    match value.trim().to_ascii_lowercase().as_str() {
        "male" | "m" | "man" | "ชาย" => Ok(Some(Gender::Male)),
        "female" | "f" | "woman" | "หญิง" => Ok(Some(Gender::Female)),
        other => Err(AppError::invalid(format!(
            "unknown gender '{other}' (use male or female)"
        ))),
    }
}

fn parse_ayanamsa(value: Option<&str>) -> Result<Ayanamsa> {
    let Some(value) = value else {
        return Ok(Ayanamsa::Lahiri);
    };
    match value.trim().to_ascii_lowercase().as_str() {
        "lahiri" | "chitrapaksha" => Ok(Ayanamsa::Lahiri),
        "krishnamurti" | "kp" => Ok(Ayanamsa::Krishnamurti),
        "raman" => Ok(Ayanamsa::Raman),
        other => Err(AppError::invalid(format!(
            "unknown ayanamsa '{other}' (use lahiri, krishnamurti or raman)"
        ))),
    }
}

fn parse_houses(value: Option<&str>) -> Result<HouseSystem> {
    let Some(value) = value else {
        return Ok(HouseSystem::Placidus);
    };
    value
        .parse::<HouseSystem>()
        .map_err(|error| AppError::invalid(error.to_string()))
}

fn profile_datetime(profile: &Profile) -> Option<String> {
    let date = profile.birth_date.as_ref()?.trim();
    if date.is_empty() {
        return None;
    }
    match profile.birth_time.as_ref().map(|time| time.trim()) {
        Some(time) if !time.is_empty() => Some(format!("{date} {time}")),
        _ => Some(date.to_string()),
    }
}

fn resolve_offset(input: &Json, profile: &Profile) -> Result<i32> {
    let zone = input
        .get_str("tz")
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| profile.timezone.clone());
    timezone_offset_minutes(&zone).ok_or_else(|| {
        AppError::invalid(format!(
            "cannot resolve timezone '{zone}'; pass a fixed UTC offset such as '+07:00'"
        ))
    })
}

fn fallback_now(offset: i32) -> Moment {
    Moment::now_utc().with_offset_minutes(offset)
}

pub(crate) fn astrology(context: &ToolContext<'_>, input: &Json) -> Result<Outcome> {
    let profile = context.db.profile()?;
    let system = parse_system(input)?;
    let interpret = input.get_bool("interpret").unwrap_or(true);
    let offset = resolve_offset(input, &profile)?;
    let datetime = optional_str(input, "datetime")
        .or_else(|| profile_datetime(&profile))
        .ok_or_else(|| {
            AppError::invalid(
                "birth datetime is required (provide 'datetime' or save it in the profile)",
            )
        })?;
    let moment = Moment::parse(&datetime, offset)
        .map_err(|error| AppError::invalid(format!("invalid datetime '{datetime}': {error}")))?;
    let now = match optional_str(input, "now") {
        Some(text) => Moment::parse(&text, offset).map_err(|error| {
            AppError::invalid(format!("invalid reference time '{text}': {error}"))
        })?,
        None => fallback_now(offset),
    };

    let longitude = input.get_f64("longitude").or(profile.longitude);
    let latitude = input.get_f64("latitude").or(profile.latitude);
    let gender = parse_gender(input.get_str("gender"))?;

    match system {
        System::Bazi => bazi(input, &moment, longitude, gender, interpret, now),
        System::Western => {
            let (latitude, longitude) = require_coordinates(latitude, longitude)?;
            western(input, &moment, latitude, longitude, interpret)
        }
        System::Vedic => {
            let (latitude, longitude) = require_coordinates(latitude, longitude)?;
            vedic(input, &moment, latitude, longitude, interpret, now)
        }
        System::HumanDesign => human_design(&moment, interpret, now),
        System::Reading => {
            let (latitude, longitude) = require_coordinates(latitude, longitude)?;
            reading(input, &moment, latitude, longitude, gender, interpret, now)
        }
    }
}

fn require_coordinates(latitude: Option<f64>, longitude: Option<f64>) -> Result<(f64, f64)> {
    match (latitude, longitude) {
        (Some(latitude), Some(longitude)) => Ok((latitude, longitude)),
        _ => Err(AppError::invalid(
            "latitude and longitude are required for this chart (provide them or save them in the profile)",
        )),
    }
}

fn interpret_text(flag: bool, text: String) -> String {
    if flag {
        text
    } else {
        String::new()
    }
}

// ---------------------------------------------------------------------------
// BaZi
// ---------------------------------------------------------------------------

fn bazi(
    input: &Json,
    moment: &Moment,
    longitude: Option<f64>,
    gender: Option<Gender>,
    interpret: bool,
    now: Moment,
) -> Result<Outcome> {
    let options = BaziOptions {
        use_true_solar_time: input.get_bool("use_true_solar_time").unwrap_or(false),
        late_zi_next_day: input.get_bool("late_zi_next_day").unwrap_or(false),
        gender,
    };
    if options.use_true_solar_time && longitude.is_none() {
        return Err(AppError::invalid(
            "use_true_solar_time requires a longitude",
        ));
    }
    let chart = compute_bazi(*moment, longitude, &options)
        .map_err(|error| AppError::tool(format!("BaZi calculation failed: {error}")))?;
    let mut facts = String::new();
    let _ = writeln!(facts, "BaZi — Four Pillars");
    let _ = writeln!(facts, "Birth: {}", chart.moment.format_with_offset());
    let labels = ["Year", "Month", "Day", "Hour"];
    for (label, pillar) in labels.iter().zip(chart.pillars.iter()) {
        let _ = writeln!(facts, "  {label}: {pillar}");
    }
    let _ = writeln!(
        facts,
        "Day master: {} ({}, {})",
        chart.day_master,
        chart.day_master.element(),
        chart.day_master.polarity()
    );
    let visible: Vec<String> = Element::ALL
        .iter()
        .enumerate()
        .map(|(index, element)| format!("{} {}", element.english(), chart.element_counts[index]))
        .collect();
    let _ = writeln!(facts, "Visible elements: {}", visible.join(", "));
    let hidden: Vec<String> = Element::ALL
        .iter()
        .enumerate()
        .map(|(index, element)| {
            format!(
                "{} {}",
                element.english(),
                chart.hidden_element_counts[index]
            )
        })
        .collect();
    let _ = writeln!(facts, "Hidden-stem elements: {}", hidden.join(", "));
    if let Some(luck) = &chart.luck {
        let _ = writeln!(
            facts,
            "Luck direction: {}, first pillar starts near age {:.2}",
            if luck.forward { "forward" } else { "reverse" },
            luck.start_age
        );
    }
    let mut data = Json::object_from([
        ("system", Json::from("bazi")),
        ("birth", Json::from(chart.moment.format_with_offset())),
        (
            "pillars",
            Json::Array(
                chart
                    .pillars
                    .iter()
                    .map(|pillar| Json::from(pillar.to_string()))
                    .collect(),
            ),
        ),
        ("day_master", Json::from(chart.day_master.to_string())),
        (
            "day_master_element",
            Json::from(chart.day_master.element().english()),
        ),
        (
            "element_counts",
            Json::from(
                chart
                    .element_counts
                    .iter()
                    .map(|count| Json::from(*count))
                    .collect::<Vec<_>>(),
            ),
        ),
        (
            "hidden_element_counts",
            Json::from(
                chart
                    .hidden_element_counts
                    .iter()
                    .map(|count| Json::from(*count))
                    .collect::<Vec<_>>(),
            ),
        ),
    ]);
    if let Some(year) = input.get_i64("annual") {
        let annual = chart.annual_pillars(year as i32, 1);
        for item in &annual {
            let _ = writeln!(
                facts,
                "Annual {year}: {} — Ten God: {}",
                item.pillar, item.ten_god
            );
        }
        data.set(
            "annual",
            Json::Array(
                annual
                    .iter()
                    .map(|item| {
                        Json::object_from([
                            ("year", Json::from(item.year)),
                            ("pillar", Json::from(item.pillar.to_string())),
                            ("ten_god", Json::from(item.ten_god.to_string())),
                        ])
                    })
                    .collect(),
            ),
        );
    }
    if let Some(year) = input.get_i64("monthly") {
        let monthly = chart.monthly_pillars(year as i32);
        let labels = [
            "Yin", "Mao", "Chen", "Si", "Wu", "Wei", "Shen", "You", "Xu", "Hai", "Zi", "Chou",
        ];
        let _ = writeln!(
            facts,
            "Monthly pillars {year}: {}",
            monthly
                .iter()
                .zip(labels.iter())
                .map(|(pillar, label)| format!("{label} {pillar}"))
                .collect::<Vec<_>>()
                .join(" | ")
        );
        data.set(
            "monthly",
            Json::Array(
                monthly
                    .iter()
                    .zip(labels.iter())
                    .map(|(pillar, label)| {
                        Json::object_from([
                            ("month", Json::from(*label)),
                            ("pillar", Json::from(pillar.to_string())),
                        ])
                    })
                    .collect(),
            ),
        );
    }
    let interpretation = interpret_text(interpret, interpret_bazi(&chart, Some(now)).render());
    let content = join_facts_and_interpretation(facts, interpretation);
    Ok(Outcome::new(content, data))
}

// ---------------------------------------------------------------------------
// Western
// ---------------------------------------------------------------------------

fn western(
    input: &Json,
    moment: &Moment,
    latitude: f64,
    longitude: f64,
    interpret: bool,
) -> Result<Outcome> {
    let houses = parse_houses(input.get_str("houses"))?;
    let chart = compute_western(*moment, latitude, longitude, houses)
        .map_err(|error| AppError::tool(format!("Western chart calculation failed: {error}")))?;
    let mut facts = String::new();
    let _ = writeln!(facts, "Western Tropical Astrology");
    let _ = writeln!(facts, "Birth: {}", chart.moment.format_with_offset());
    let _ = writeln!(facts, "Houses: {}", chart.house_system);
    let _ = writeln!(
        facts,
        "Ascendant: {} | Midheaven: {}",
        format_zodiac_longitude(chart.ascendant),
        format_zodiac_longitude(chart.midheaven)
    );
    let _ = writeln!(facts, "Moon phase: {}", chart.moon_phase.phase.name());
    let _ = writeln!(facts, "Planets:");
    for planet in &chart.planets {
        let _ = writeln!(
            facts,
            "  {}: {} (house {}{})",
            planet.body.name(),
            format_zodiac_longitude(planet.longitude),
            planet.house,
            if planet.retrograde {
                ", retrograde"
            } else {
                ""
            }
        );
    }
    for point in &chart.points {
        let _ = writeln!(
            facts,
            "  {}: {} (house {})",
            point.body.name(),
            format_zodiac_longitude(point.longitude),
            point.house
        );
    }
    let data = Json::object_from([
        ("system", Json::from("western")),
        ("birth", Json::from(chart.moment.format_with_offset())),
        ("house_system", Json::from(chart.house_system.to_string())),
        (
            "ascendant",
            Json::from(format_zodiac_longitude(chart.ascendant)),
        ),
        (
            "midheaven",
            Json::from(format_zodiac_longitude(chart.midheaven)),
        ),
        ("moon_phase", Json::from(chart.moon_phase.phase.name())),
        (
            "planets",
            Json::Array(
                chart
                    .planets
                    .iter()
                    .map(|planet| {
                        Json::object_from([
                            ("body", Json::from(planet.body.name())),
                            (
                                "longitude",
                                Json::from(format_zodiac_longitude(planet.longitude)),
                            ),
                            ("house", Json::from(planet.house)),
                            ("retrograde", Json::from(planet.retrograde)),
                            (
                                "dignity",
                                Json::from(planet.dignity.map(|dignity| dignity.name())),
                            ),
                        ])
                    })
                    .collect(),
            ),
        ),
    ]);
    let interpretation = interpret_text(interpret, interpret_western(&chart).render());
    let content = join_facts_and_interpretation(facts, interpretation);
    Ok(Outcome::new(content, data))
}

// ---------------------------------------------------------------------------
// Vedic
// ---------------------------------------------------------------------------

fn vedic(
    input: &Json,
    moment: &Moment,
    latitude: f64,
    longitude: f64,
    interpret: bool,
    now: Moment,
) -> Result<Outcome> {
    let ayanamsa = parse_ayanamsa(input.get_str("ayanamsa"))?;
    let chart =
        compute_vedic_with_options(*moment, latitude, longitude, &VedicOptions { ayanamsa })
            .map_err(|error| AppError::tool(format!("Vedic chart calculation failed: {error}")))?;
    let mut facts = String::new();
    let _ = writeln!(facts, "Vedic / Jyotish");
    let _ = writeln!(facts, "Birth: {}", chart.moment.format_with_offset());
    let _ = writeln!(
        facts,
        "Ayanamsa: {} ({:.4}°)",
        chart.ayanamsa_kind.name(),
        chart.ayanamsa
    );
    let _ = writeln!(
        facts,
        "Lagna: {} ({:.2}°) nakshatra #{} pada {}",
        chart.lagna_rashi_name(),
        chart.ascendant % 30.0,
        chart.lagna_nakshatra + 1,
        chart.lagna_pada
    );
    let _ = writeln!(
        facts,
        "Panchang: tithi {} | vaara {} | yoga {} | karana {}",
        chart.tithi.name, chart.vaara, chart.yoga.1, chart.karana.1
    );
    let _ = writeln!(facts, "Grahas:");
    for planet in &chart.planets {
        let _ = writeln!(
            facts,
            "  {}: {} {:.2}° — nakshatra {} pada {} — house {}{}",
            planet.graha,
            planet.rashi_name(),
            planet.degree_in_sign,
            planet.nakshatra_name(),
            planet.pada,
            planet.house,
            if planet.retrograde {
                " (retrograde)"
            } else {
                ""
            }
        );
    }
    let now_jd = now.jd_ut();
    let mut dasha_data = Json::Null;
    if let Some(mahadasha) = chart
        .dasha
        .periods
        .iter()
        .find(|period| now_jd >= period.start_jd && now_jd < period.end_jd)
    {
        if let Some(antardasha) = mahadasha
            .antardashas
            .iter()
            .find(|period| now_jd >= period.start_jd && now_jd < period.end_jd)
        {
            let _ = writeln!(
                facts,
                "Current Vimshottari: {}/{} (mahadasha {:.2} years)",
                mahadasha.lord, antardasha.lord, mahadasha.years
            );
            dasha_data = Json::object_from([
                ("mahadasha", Json::from(mahadasha.lord.to_string())),
                ("antardasha", Json::from(antardasha.lord.to_string())),
            ]);
        }
    }
    let data = Json::object_from([
        ("system", Json::from("vedic")),
        ("birth", Json::from(chart.moment.format_with_offset())),
        ("ayanamsa", Json::from(chart.ayanamsa_kind.key())),
        ("lagna", Json::from(chart.lagna_rashi_name())),
        ("tithi", Json::from(chart.tithi.name.clone())),
        ("vaara", Json::from(chart.vaara)),
        ("yoga", Json::from(chart.yoga.1)),
        ("karana", Json::from(chart.karana.1.clone())),
        ("current_dasha", dasha_data),
        (
            "grahas",
            Json::Array(
                chart
                    .planets
                    .iter()
                    .map(|planet| {
                        Json::object_from([
                            ("graha", Json::from(planet.graha.to_string())),
                            ("rashi", Json::from(planet.rashi_name())),
                            ("degree", Json::from(planet.degree_in_sign)),
                            ("nakshatra", Json::from(planet.nakshatra_name())),
                            ("pada", Json::from(planet.pada as u64)),
                            ("house", Json::from(planet.house)),
                            ("retrograde", Json::from(planet.retrograde)),
                        ])
                    })
                    .collect(),
            ),
        ),
        (
            "rashi_names",
            Json::from(
                RASHI_NAMES
                    .iter()
                    .map(|name| Json::from(*name))
                    .collect::<Vec<_>>(),
            ),
        ),
    ]);
    let interpretation = interpret_text(interpret, interpret_vedic(&chart, Some(now)).render());
    let content = join_facts_and_interpretation(facts, interpretation);
    Ok(Outcome::new(content, data))
}

// ---------------------------------------------------------------------------
// Human Design
// ---------------------------------------------------------------------------

fn human_design(moment: &Moment, interpret: bool, now: Moment) -> Result<Outcome> {
    let chart = compute_human_design(*moment)
        .map_err(|error| AppError::tool(format!("Human Design calculation failed: {error}")))?;
    let mut facts = String::new();
    let _ = writeln!(facts, "Human Design");
    let _ = writeln!(facts, "Birth: {}", chart.moment.format_with_offset());
    let _ = writeln!(
        facts,
        "Design moment: {}",
        chart.design_moment.format_with_offset()
    );
    let _ = writeln!(facts, "Type: {}", chart.hd_type.name());
    let _ = writeln!(facts, "Strategy: {}", chart.strategy());
    let _ = writeln!(facts, "Authority: {}", chart.authority.name());
    let _ = writeln!(facts, "Profile: {}", chart.profile_label());
    let _ = writeln!(facts, "Definition: {}", chart.definition.name());
    let _ = writeln!(facts, "Cross: {}", chart.cross.label());
    let _ = writeln!(
        facts,
        "Defined centers: {}",
        chart
            .defined_centers
            .iter()
            .map(|center| center.name())
            .collect::<Vec<_>>()
            .join(", ")
    );
    let _ = writeln!(
        facts,
        "Channels: {}",
        if chart.channels.is_empty() {
            "none".to_string()
        } else {
            chart
                .channels
                .iter()
                .map(|channel| channel.label())
                .collect::<Vec<_>>()
                .join(", ")
        }
    );
    let data = Json::object_from([
        ("system", Json::from("human_design")),
        ("birth", Json::from(chart.moment.format_with_offset())),
        (
            "design_moment",
            Json::from(chart.design_moment.format_with_offset()),
        ),
        ("type", Json::from(chart.hd_type.name())),
        ("strategy", Json::from(chart.strategy())),
        ("authority", Json::from(chart.authority.name())),
        ("profile", Json::from(chart.profile_label())),
        ("definition", Json::from(chart.definition.name())),
        ("cross", Json::from(chart.cross.label())),
        (
            "defined_centers",
            Json::from(
                chart
                    .defined_centers
                    .iter()
                    .map(|center| Json::from(center.name()))
                    .collect::<Vec<_>>(),
            ),
        ),
        (
            "channels",
            Json::from(
                chart
                    .channels
                    .iter()
                    .map(|channel| Json::from(channel.label()))
                    .collect::<Vec<_>>(),
            ),
        ),
    ]);
    let interpretation = interpret_text(
        interpret,
        interpret_human_design(&chart, Some(now)).render(),
    );
    let content = join_facts_and_interpretation(facts, interpretation);
    Ok(Outcome::new(content, data))
}

// ---------------------------------------------------------------------------
// Full reading
// ---------------------------------------------------------------------------

fn reading(
    input: &Json,
    moment: &Moment,
    latitude: f64,
    longitude: f64,
    gender: Option<Gender>,
    interpret: bool,
    now: Moment,
) -> Result<Outcome> {
    let house_system = parse_houses(input.get_str("houses"))?;
    let ayanamsa = parse_ayanamsa(input.get_str("ayanamsa"))?;
    let bazi_chart = compute_bazi(
        *moment,
        Some(longitude),
        &BaziOptions {
            gender,
            use_true_solar_time: input.get_bool("use_true_solar_time").unwrap_or(false),
            late_zi_next_day: input.get_bool("late_zi_next_day").unwrap_or(false),
        },
    )
    .map_err(|error| AppError::tool(format!("BaZi calculation failed: {error}")))?;
    let western_chart = compute_western(*moment, latitude, longitude, house_system)
        .map_err(|error| AppError::tool(format!("Western chart calculation failed: {error}")))?;
    let vedic_chart =
        compute_vedic_with_options(*moment, latitude, longitude, &VedicOptions { ayanamsa })
            .map_err(|error| AppError::tool(format!("Vedic chart calculation failed: {error}")))?;
    let human_design_chart = compute_human_design(*moment)
        .map_err(|error| AppError::tool(format!("Human Design calculation failed: {error}")))?;

    let mut facts = String::new();
    let _ = writeln!(
        facts,
        "Full Reading — BaZi, Vedic, Western and Human Design"
    );
    let _ = writeln!(facts, "Birth: {}", moment.format_with_offset());
    let _ = writeln!(
        facts,
        "BaZi: {} {} {} {} | Day master {}",
        bazi_chart.pillars[0],
        bazi_chart.pillars[1],
        bazi_chart.pillars[2],
        bazi_chart.pillars[3],
        bazi_chart.day_master
    );
    let sun = western_chart
        .planet(Body::Sun)
        .map(|planet| format_zodiac_longitude(planet.longitude))
        .unwrap_or_default();
    let moon = western_chart
        .planet(Body::Moon)
        .map(|planet| format_zodiac_longitude(planet.longitude))
        .unwrap_or_default();
    let _ = writeln!(
        facts,
        "Western: Asc {} | Sun {} | Moon {}",
        format_zodiac_longitude(western_chart.ascendant),
        sun,
        moon
    );
    let _ = writeln!(
        facts,
        "Vedic: Lagna {} | tithi {}",
        vedic_chart.lagna_rashi_name(),
        vedic_chart.tithi.name
    );
    let _ = writeln!(
        facts,
        "Human Design: {} | Profile {} | Authority {} | {}",
        human_design_chart.hd_type.name(),
        human_design_chart.profile_label(),
        human_design_chart.authority.name(),
        human_design_chart.definition.name()
    );

    let data = Json::object_from([
        ("system", Json::from("reading")),
        ("birth", Json::from(moment.format_with_offset())),
        (
            "bazi",
            Json::Array(
                bazi_chart
                    .pillars
                    .iter()
                    .map(|pillar| Json::from(pillar.to_string()))
                    .collect(),
            ),
        ),
        (
            "western_ascendant",
            Json::from(format_zodiac_longitude(western_chart.ascendant)),
        ),
        ("western_sun", Json::from(sun)),
        ("western_moon", Json::from(moon)),
        ("vedic_lagna", Json::from(vedic_chart.lagna_rashi_name())),
        ("hd_type", Json::from(human_design_chart.hd_type.name())),
        ("hd_profile", Json::from(human_design_chart.profile_label())),
    ]);

    let interpretation = if interpret {
        interpret_reading(
            &bazi_chart,
            &western_chart,
            &vedic_chart,
            &human_design_chart,
            Some(now),
        )
        .render()
    } else {
        String::new()
    };
    let content = join_facts_and_interpretation(facts, interpretation);
    Ok(Outcome::new(content, data))
}

fn join_facts_and_interpretation(mut facts: String, interpretation: String) -> String {
    if !interpretation.trim().is_empty() {
        facts.push_str("\n\n");
        facts.push_str("════════ Rule-based interpretation ════════\n");
        facts.push_str(&interpretation);
    }
    facts
}
