//! `realwor` command-line interface: astrology chart engines and a
//! WolframAlpha-style calculation engine.

use astro::bazi::{
    compute_bazi, AnnualPillar, BaziChart, BaziOptions, Element, Gender, Interaction, Pillar,
};
use astro::ephemeris::Body;
use astro::human_design::{
    compute_composite, compute_human_design, compute_transit_overlay, HdCompositeChart,
    HdTransitChart, HumanDesignChart,
};
use astro::interpret::{
    interpret_bazi, interpret_hd_composite, interpret_hd_transit, interpret_human_design,
    interpret_reading, interpret_synastry, interpret_transits, interpret_vedic, interpret_western,
    Reading,
};
use astro::places::{all_places, find_place, Place};
use astro::time::{format_offset_minutes, parse_offset, CivilDateTime, Moment, WEEKDAY_NAMES};
use astro::transit::{compute_synastry, compute_transits, Synastry, TransitChart};
use astro::vedic::{
    compute_vedic_with_options, Ayanamsa, Graha, Varga, VedicChart, VedicOptions, NAKSHATRA_NAMES,
    RASHI_NAMES,
};
use astro::western::{
    compute_western, format_sign_degree, format_zodiac_longitude, HouseSystem, WesternChart,
};
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as FmtWrite;
use std::io::{self, BufRead, IsTerminal, Write as IoWrite};
use std::path::{Path, PathBuf};

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error}");
        std::process::exit(2);
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = args.first() else {
        print!("{HELP}");
        return Ok(());
    };
    if looks_like_date(command) {
        return command_quick(&args);
    }
    match command.as_str() {
        "help" | "--help" | "-h" => {
            print!("{HELP}");
            Ok(())
        }
        "version" | "--version" | "-V" => {
            println!("realwor {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "calc" => command_calc(&args[1..]),
        "bazi" => command_bazi(&args[1..]),
        "western" => command_western(&args[1..]),
        "vedic" | "jyotish" => command_vedic(&args[1..]),
        "humandesign" | "hd" => command_humandesign(&args[1..]),
        "reading" | "read" => command_reading(&args[1..]),
        "quick" | "report" | "doc" => command_quick(&args[1..]),
        "places" | "cities" => command_places(&args[1..]),
        "knowledge" | "kb" => command_knowledge(&args[1..]),
        "transits" => command_transits(&args[1..]),
        "synastry" => command_synastry(&args[1..]),
        "hdcomposite" | "hd-composite" => command_hdcomposite(&args[1..]),
        "hdtransit" | "hd-transit" => command_hdtransit(&args[1..]),
        other => Err(format!(
            "unknown command '{other}'. Run 'realwor help' for the list of commands."
        )),
    }
}

// ---------------------------------------------------------------------------
// calc command and REPL

fn command_calc(args: &[String]) -> Result<(), String> {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print!("{CALC_HELP}");
        return Ok(());
    }
    if args.is_empty() {
        return repl();
    }
    let query = args.join(" ");
    let result = calc::calculate(&query).map_err(|e| e.to_string())?;
    print!("{}", result.render());
    Ok(())
}

fn repl() -> Result<(), String> {
    let stdin = io::stdin();
    let interactive = stdin.is_terminal();
    let mut stdout = io::stdout();
    let mut locked = stdin.lock();
    if interactive {
        println!("Realwor calc — WolframAlpha-style calculator");
        println!("Type 'help' for examples; 'exit' or Ctrl-D to quit.");
        println!();
    }
    let mut line = String::new();
    loop {
        if interactive {
            print!("calc> ");
            let _ = stdout.flush();
        }
        line.clear();
        let read = locked.read_line(&mut line).map_err(|e| e.to_string())?;
        if read == 0 {
            if interactive {
                println!();
            }
            break;
        }
        let query = line.trim();
        if query.is_empty() {
            continue;
        }
        if matches!(query, "exit" | "quit" | ":q" | ":quit" | "q") {
            break;
        }
        if query == "help" {
            print!("{CALC_HELP}");
            continue;
        }
        if query == "clear" {
            if interactive {
                print!("\x1b[2J\x1b[H");
                let _ = stdout.flush();
            }
            continue;
        }
        match calc::calculate(query) {
            Ok(result) => {
                print!("{}", result.render());
                if interactive {
                    println!();
                }
            }
            Err(error) => println!("error: {error}"),
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Shared chart option parsing

#[derive(Default)]
struct ChartArgs {
    at: Option<String>,
    tz: Option<String>,
    lat: Option<String>,
    lon: Option<String>,
    gender: Option<String>,
    houses: Option<String>,
    ayanamsa: Option<String>,
    annual: Option<String>,
    monthly: Option<String>,
    now: Option<String>,
    true_solar_time: bool,
    zi_next_day: bool,
    vargas: bool,
    antar: bool,
    interpret: bool,
    help: bool,
}

fn option_value(
    args: &[String],
    index: &mut usize,
    inline: Option<String>,
    flag: &str,
) -> Result<String, String> {
    if let Some(value) = inline {
        if value.is_empty() {
            return Err(format!("option {flag} needs a value"));
        }
        return Ok(value);
    }
    *index += 1;
    args.get(*index)
        .cloned()
        .ok_or_else(|| format!("option {flag} needs a value"))
}

fn parse_chart_args(args: &[String]) -> Result<ChartArgs, String> {
    let mut out = ChartArgs::default();
    let mut i = 0usize;
    while i < args.len() {
        let arg = &args[i];
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) if name.starts_with('-') => (name, Some(value.to_string())),
            _ => (arg.as_str(), None),
        };
        match name {
            "--at" => out.at = Some(option_value(args, &mut i, inline, "--at")?),
            "--tz" => out.tz = Some(option_value(args, &mut i, inline, "--tz")?),
            "--lat" => out.lat = Some(option_value(args, &mut i, inline, "--lat")?),
            "--lon" => out.lon = Some(option_value(args, &mut i, inline, "--lon")?),
            "--gender" => out.gender = Some(option_value(args, &mut i, inline, "--gender")?),
            "--houses" => out.houses = Some(option_value(args, &mut i, inline, "--houses")?),
            "--ayanamsa" => out.ayanamsa = Some(option_value(args, &mut i, inline, "--ayanamsa")?),
            "--annual" => out.annual = Some(option_value(args, &mut i, inline, "--annual")?),
            "--monthly" => out.monthly = Some(option_value(args, &mut i, inline, "--monthly")?),
            "--now" => out.now = Some(option_value(args, &mut i, inline, "--now")?),
            "--true-solar-time" | "--true-solar" => {
                if inline.is_some() {
                    return Err(format!("option {name} does not take a value"));
                }
                out.true_solar_time = true;
            }
            "--zi-next-day" | "--late-zi" => {
                if inline.is_some() {
                    return Err(format!("option {name} does not take a value"));
                }
                out.zi_next_day = true;
            }
            "--vargas" => {
                if inline.is_some() {
                    return Err(format!("option {name} does not take a value"));
                }
                out.vargas = true;
            }
            "--antar" | "--antardashas" | "--antar-dashas" => {
                if inline.is_some() {
                    return Err(format!("option {name} does not take a value"));
                }
                out.antar = true;
            }
            "--interpret" | "-i" => {
                if inline.is_some() {
                    return Err(format!("option {name} does not take a value"));
                }
                out.interpret = true;
            }
            "--help" | "-h" => out.help = true,
            _ if name.starts_with('-') => return Err(format!("unknown option '{arg}'")),
            _ => return Err(format!("unexpected argument '{arg}'")),
        }
        i += 1;
    }
    Ok(out)
}

fn moment_from_args(args: &ChartArgs) -> Result<Moment, String> {
    moment_from_parts(args.at.as_deref(), args.tz.as_deref(), "--at")
}

fn moment_from_parts(at: Option<&str>, tz: Option<&str>, flag: &str) -> Result<Moment, String> {
    let at =
        at.ok_or_else(|| format!("{flag} is required, for example {flag} \"1990-05-15 14:30\""))?;
    let default_offset = match tz {
        Some(tz) => parse_offset(tz).map_err(|e| e.to_string())?,
        None => 0,
    };
    Moment::parse(at, default_offset).map_err(|e| e.to_string())
}

/// Moment used for "current" timing in interpretations. An explicit `--now`
/// is parsed with the birth chart's offset unless it carries its own offset;
/// otherwise the system clock is used.
fn interpretation_time(args: &ChartArgs, birth: Moment) -> Result<Moment, String> {
    match &args.now {
        Some(raw) => Moment::parse(raw, birth.offset_minutes()).map_err(|e| e.to_string()),
        None => Ok(Moment::now_utc()),
    }
}

fn require_interpret_for_now(args: &ChartArgs, command: &str) -> Result<(), String> {
    if args.now.is_some() && !args.interpret {
        return Err(format!(
            "--now is used with --interpret (for example: realwor {command} ... --interpret --now \"2026-12-15 12:00\")"
        ));
    }
    Ok(())
}

enum CoordKind {
    Latitude,
    Longitude,
}

fn parse_coordinate(raw: &str, kind: CoordKind) -> Result<f64, String> {
    let s = raw.trim();
    if s.is_empty() {
        return Err("empty coordinate".into());
    }
    let mut numeric = s;
    let mut hemisphere = None;
    if let Some(last) = s.chars().last() {
        if last.is_ascii_alphabetic() {
            hemisphere = Some(last.to_ascii_uppercase());
            numeric = &s[..s.len() - last.len_utf8()];
        }
    }
    let numeric = numeric.trim().trim_end_matches('°').trim();
    let value: f64 = numeric
        .parse()
        .map_err(|_| format!("invalid coordinate '{raw}'"))?;
    if !value.is_finite() {
        return Err(format!("invalid coordinate '{raw}'"));
    }
    let value = if let Some(h) = hemisphere {
        let valid = match kind {
            CoordKind::Latitude => matches!(h, 'N' | 'S'),
            CoordKind::Longitude => matches!(h, 'E' | 'W'),
        };
        if !valid {
            return Err(format!("'{h}' is not a valid hemisphere for {raw}"));
        }
        let sign = if matches!(h, 'S' | 'W') { -1.0 } else { 1.0 };
        value.abs() * sign
    } else {
        value
    };
    let (limit, name) = match kind {
        CoordKind::Latitude => (90.0, "latitude"),
        CoordKind::Longitude => (180.0, "longitude"),
    };
    if value.abs() > limit {
        return Err(format!(
            "{name} {value} is out of range (-{limit}..={limit}); add N/S/E/W for hemisphere notation"
        ));
    }
    Ok(value)
}

fn format_header_time(moment: &Moment) -> String {
    let local = moment.local();
    let weekday = WEEKDAY_NAMES[local.weekday() as usize];
    format!(
        "{} ({}) {}",
        local.format_datetime(),
        weekday,
        format_offset_minutes(moment.offset_minutes())
    )
}

fn format_coordinates(latitude: f64, longitude: f64) -> String {
    format!(
        "{:.4}°{}, {:.4}°{}",
        latitude.abs(),
        if latitude >= 0.0 { 'N' } else { 'S' },
        longitude.abs(),
        if longitude >= 0.0 { 'E' } else { 'W' }
    )
}

fn local_date_from_jd(jd: f64, offset_minutes: i32) -> String {
    let civil = CivilDateTime::from_jd(jd + offset_minutes as f64 / 1440.0);
    format!("{:04}-{:02}-{:02}", civil.year, civil.month, civil.day)
}

const FOOTER: &str =
    "Astronomical positions use self-contained analytic series (typically within a few arcminutes; not for professional ephemeris use).";

// ---------------------------------------------------------------------------
// BaZi

fn command_bazi(args: &[String]) -> Result<(), String> {
    let parsed = parse_chart_args(args)?;
    if parsed.help {
        print!("{BAZI_HELP}");
        return Ok(());
    }
    if parsed.lat.is_some()
        || parsed.houses.is_some()
        || parsed.ayanamsa.is_some()
        || parsed.vargas
        || parsed.antar
    {
        return Err("bazi accepts --at, --tz, --gender, --lon, --true-solar-time, --zi-next-day, --annual, --monthly, --interpret and --now".into());
    }
    require_interpret_for_now(&parsed, "bazi")?;
    let moment = moment_from_args(&parsed)?;
    let longitude = match &parsed.lon {
        Some(raw) => Some(parse_coordinate(raw, CoordKind::Longitude)?),
        None => None,
    };
    if parsed.true_solar_time && longitude.is_none() {
        return Err(
            "--true-solar-time needs --lon (east-positive longitude, e.g. --lon 100.5E)".into(),
        );
    }
    let gender = match parsed.gender.as_deref() {
        Some("male") | Some("m") => Some(Gender::Male),
        Some("female") | Some("f") => Some(Gender::Female),
        Some(other) => return Err(format!("unknown gender '{other}' (use male or female)")),
        None => None,
    };
    let options = BaziOptions {
        use_true_solar_time: parsed.true_solar_time,
        late_zi_next_day: parsed.zi_next_day,
        gender,
    };
    let chart = compute_bazi(moment, longitude, &options).map_err(|e| e.to_string())?;
    let annual: Vec<AnnualPillar> = match &parsed.annual {
        Some(spec) => {
            let mut list = Vec::new();
            for year in parse_year_list(spec)? {
                list.extend(chart.annual_pillars(year, 1));
            }
            list.sort_by_key(|item| item.year);
            list
        }
        None => Vec::new(),
    };
    let monthly: Option<(i32, [Pillar; 12])> = match &parsed.monthly {
        Some(spec) => {
            let year: i32 = spec
                .trim()
                .parse()
                .map_err(|_| format!("invalid Li Chun year '{spec}' for --monthly"))?;
            Some((year, chart.monthly_pillars(year)))
        }
        None => None,
    };
    let mut output = format_bazi(&chart, gender, &annual, monthly.as_ref());
    if parsed.interpret {
        let now = interpretation_time(&parsed, moment)?;
        output.push_str("\n");
        output.push_str(&interpret_bazi(&chart, Some(now)).render());
    }
    print!("{output}");
    Ok(())
}

fn parse_year_list(spec: &str) -> Result<Vec<i32>, String> {
    let mut years = Vec::new();
    for part in spec.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        if let Some((start, end)) = part.split_once('-') {
            let start: i32 = start
                .trim()
                .parse()
                .map_err(|_| format!("invalid year '{part}'"))?;
            let end: i32 = end
                .trim()
                .parse()
                .map_err(|_| format!("invalid year '{part}'"))?;
            if end < start || end - start > 200 {
                return Err(format!("invalid year range '{part}'"));
            }
            years.extend(start..=end);
        } else {
            let year: i32 = part.parse().map_err(|_| format!("invalid year '{part}'"))?;
            years.push(year);
        }
    }
    if years.is_empty() {
        return Err("year list is empty".into());
    }
    years.sort_unstable();
    years.dedup();
    Ok(years)
}

fn interaction_line(interaction: &Interaction, labels: &[&str]) -> String {
    let pillars = interaction
        .pillar_indices
        .iter()
        .map(|&i| labels.get(i).copied().unwrap_or("?"))
        .collect::<Vec<_>>()
        .join(" + ");
    let element = interaction
        .element
        .map(|e| format!(" → {}", e.english()))
        .unwrap_or_default();
    format!(
        "{} ({}) [{}]: {}{}",
        interaction.kind.name(),
        interaction.kind.chinese(),
        pillars,
        interaction.label,
        element
    )
}

fn format_bazi(
    chart: &BaziChart,
    gender: Option<Gender>,
    annual: &[AnnualPillar],
    monthly: Option<&(i32, [Pillar; 12])>,
) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "BaZi — Four Pillars");
    let _ = writeln!(out, "Time          : {}", format_header_time(&chart.moment));
    if chart.use_true_solar_time && chart.time_used != chart.local_time {
        let _ = writeln!(
            out,
            "True solar    : {} (used for day/hour pillars)",
            chart.time_used.format_datetime()
        );
    }
    let dm = chart.day_master;
    let _ = writeln!(
        out,
        "Day master    : {} {} ({}, {})",
        dm.chinese(),
        dm.english(),
        dm.polarity(),
        dm.element().english()
    );
    let _ = writeln!(out, "Year animal   : {}", chart.year_animal);
    let _ = writeln!(out);
    let _ = writeln!(out, "Pillars");
    let labels = ["Year", "Month", "Day", "Hour"];
    for (index, pillar) in chart.pillars.iter().enumerate() {
        let ten_god = chart.ten_god_of(pillar.stem);
        let hidden = chart
            .hidden_stems(index)
            .iter()
            .map(|stem| format!("{} ({})", stem.chinese(), chart.ten_god_of(*stem).english()))
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(
            out,
            "  {:<5} : {:<14} | stem {:<22} | hidden {}",
            labels[index],
            pillar.to_string(),
            format!("{} ({})", ten_god.chinese(), ten_god.english()),
            hidden
        );
    }
    let _ = writeln!(out);
    let _ = writeln!(out, "Five elements (visible: eight characters)");
    let ratios = chart.element_ratios();
    for element in Element::ALL {
        let count = chart.element_counts[element.index()];
        let bar = "█".repeat(count);
        let _ = writeln!(
            out,
            "  {:<14} {:>2}  {:>5.1}%  {}",
            format!("{} ({})", element.english(), element.thai()),
            count,
            ratios[element.index()] * 100.0,
            bar
        );
    }
    let hidden_counts = Element::ALL
        .iter()
        .map(|element| {
            format!(
                "{} {}",
                element.english(),
                chart.hidden_element_counts[element.index()]
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let _ = writeln!(out);
    let _ = writeln!(out, "Hidden stems (藏干) element counts: {hidden_counts}");

    match &chart.luck {
        Some(luck) => {
            let gender_label = match gender {
                Some(Gender::Male) => "male",
                Some(Gender::Female) => "female",
                None => "unspecified",
            };
            let _ = writeln!(
                out,
                "\nLuck cycles (大运) — {gender_label}, {}, starts at age {:.1}",
                if luck.forward { "forward" } else { "backward" },
                luck.start_age
            );
            for (index, cycle) in luck.pillars.iter().enumerate() {
                let _ = writeln!(
                    out,
                    "  {:>2}. {:<14} age {:>4.1}–{:<4.1}  from ~{}",
                    index + 1,
                    cycle.pillar.to_string(),
                    cycle.start_age,
                    cycle.end_age,
                    local_date_from_jd(cycle.start_jd, chart.moment.offset_minutes())
                );
            }
            for note in &luck.notes {
                let _ = writeln!(out, "     · {note}");
            }
        }
        None => {
            let _ = writeln!(
                out,
                "\nLuck cycles: add --gender male|female to compute the 大运 sequence."
            );
        }
    }

    let natal_labels = ["Year", "Month", "Day", "Hour"];
    let interactions = chart.interactions();
    let _ = writeln!(out, "\nStem & branch interactions (合冲害破会)");
    if interactions.is_empty() {
        let _ = writeln!(out, "  (none among the four natal pillars)");
    } else {
        for interaction in &interactions {
            let _ = writeln!(out, "  · {}", interaction_line(interaction, &natal_labels));
        }
    }

    if !annual.is_empty() {
        let _ = writeln!(
            out,
            "\nAnnual pillars (流年) — Li Chun years, with interactions against the natal pillars"
        );
        let labels = ["Year", "Month", "Day", "Hour", "Annual"];
        for item in annual {
            let interactions = if item.interactions.is_empty() {
                "none with natal".to_string()
            } else {
                item.interactions
                    .iter()
                    .map(|i| interaction_line(i, &labels))
                    .collect::<Vec<_>>()
                    .join(" ; ")
            };
            let _ = writeln!(
                out,
                "  {}  {} | stem {} | {}",
                item.year, item.pillar, item.ten_god, interactions
            );
        }
    }

    if let Some((year, months)) = monthly {
        let _ = writeln!(
            out,
            "\nMonthly pillars for Li Chun year {year} (Yin month → Chou month)"
        );
        let branch_labels = [
            "Yin", "Mao", "Chen", "Si", "Wu", "Wei", "Shen", "You", "Xu", "Hai", "Zi", "Chou",
        ];
        for (index, month) in months.iter().enumerate() {
            let _ = writeln!(
                out,
                "  {:>2}. {:<4}: {}",
                index + 1,
                branch_labels[index],
                month
            );
        }
    }

    if !chart.notes.is_empty() {
        let _ = writeln!(out, "\nNotes");
        for note in &chart.notes {
            let _ = writeln!(out, "  · {note}");
        }
    }
    let _ = writeln!(out, "\n{FOOTER}");
    out
}

// ---------------------------------------------------------------------------
// Western astrology

fn command_western(args: &[String]) -> Result<(), String> {
    let parsed = parse_chart_args(args)?;
    if parsed.help {
        print!("{WESTERN_HELP}");
        return Ok(());
    }
    if parsed.gender.is_some()
        || parsed.true_solar_time
        || parsed.zi_next_day
        || parsed.ayanamsa.is_some()
        || parsed.annual.is_some()
        || parsed.monthly.is_some()
        || parsed.vargas
        || parsed.antar
        || parsed.now.is_some()
    {
        return Err("western accepts --at, --tz, --lat, --lon, --houses and --interpret (--now is only used by timed interpretations)".into());
    }
    let moment = moment_from_args(&parsed)?;
    let lat_raw = parsed
        .lat
        .as_deref()
        .ok_or_else(|| "--lat is required for a Western chart (e.g. --lat 13.75N)".to_string())?;
    let lon_raw = parsed
        .lon
        .as_deref()
        .ok_or_else(|| "--lon is required for a Western chart (e.g. --lon 100.5E)".to_string())?;
    let latitude = parse_coordinate(lat_raw, CoordKind::Latitude)?;
    let longitude = parse_coordinate(lon_raw, CoordKind::Longitude)?;
    let house_system = match &parsed.houses {
        Some(raw) => raw.parse::<HouseSystem>().map_err(|e| e.to_string())?,
        None => HouseSystem::Placidus,
    };
    let chart =
        compute_western(moment, latitude, longitude, house_system).map_err(|e| e.to_string())?;
    let mut output = format_western(&chart);
    if parsed.interpret {
        output.push('\n');
        output.push_str(&interpret_western(&chart).render());
    }
    print!("{output}");
    Ok(())
}

fn format_western(chart: &WesternChart) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Western Tropical Chart");
    let _ = writeln!(out, "Time       : {}", format_header_time(&chart.moment));
    let _ = writeln!(
        out,
        "Place      : {}",
        format_coordinates(chart.latitude, chart.longitude_east)
    );
    let _ = writeln!(out, "Houses     : {}", chart.house_system);
    let _ = writeln!(
        out,
        "Moon phase : {} (elongation {:.1}°, illumination {:.1}%)",
        chart.moon_phase.phase.name(),
        chart.moon_phase.elongation,
        chart.moon_phase.illumination * 100.0
    );
    let _ = writeln!(
        out,
        "Angles     : Ascendant {}, Midheaven {}",
        format_zodiac_longitude(chart.ascendant),
        format_zodiac_longitude(chart.midheaven)
    );

    let _ = writeln!(out, "\nHouses");
    for (index, cusp) in chart.cusps.iter().enumerate() {
        let _ = writeln!(
            out,
            "  {:>2}  {:>5}  {}",
            index + 1,
            format!("H{}", index + 1),
            format_zodiac_longitude(*cusp)
        );
    }

    let _ = writeln!(out, "\nPlanets");
    let _ = writeln!(
        out,
        "  {:<11} {:<24} {:>5}  {:<16} Motion",
        "Body", "Position", "House", "Essential dignity"
    );
    for planet in &chart.planets {
        let motion = if planet.retrograde {
            "retrograde"
        } else {
            "direct"
        };
        let dignity = planet
            .dignity
            .map(|d| format!("{} ({:+})", d.name(), d.score()))
            .unwrap_or_else(|| "-".to_string());
        let _ = writeln!(
            out,
            "  {:<11} {:<24} {:>5}  {:<16} {} ({:+.3}°/day)",
            planet.body.name(),
            format_zodiac_longitude(planet.longitude),
            planet.house,
            dignity,
            motion,
            planet.speed
        );
    }
    if !chart.points.is_empty() {
        let _ = writeln!(out, "\nPoints");
        for point in &chart.points {
            let motion = if point.retrograde {
                "retrograde"
            } else {
                "direct"
            };
            let _ = writeln!(
                out,
                "  {:<11} {:<24} {:>5}  {} ({:+.3}°/day)",
                point.body.name(),
                format_zodiac_longitude(point.longitude),
                point.house,
                motion,
                point.speed
            );
        }
    }

    let _ = writeln!(out, "\nAspects");
    if chart.aspects.is_empty() {
        let _ = writeln!(out, "  (no aspects within orb)");
    } else {
        let mut aspects = chart.aspects.clone();
        aspects.sort_by(|a, b| {
            a.orb
                .partial_cmp(&b.orb)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for aspect in &aspects {
            let _ = writeln!(
                out,
                "  {:<11} {} {:<11} {:<11} orb {:>4.2}°",
                aspect.a.name(),
                aspect.kind.symbol(),
                aspect.b.name(),
                aspect.kind.name(),
                aspect.orb
            );
        }
    }
    let element_names = ["Fire", "Earth", "Air", "Water"];
    let element_parts = chart
        .element_counts
        .iter()
        .enumerate()
        .map(|(i, count)| format!("{} {}", element_names[i], count))
        .collect::<Vec<_>>()
        .join(" | ");
    let modality_parts = chart
        .modality_counts
        .iter()
        .enumerate()
        .map(|(i, count)| format!("{} {}", ["Cardinal", "Fixed", "Mutable"][i], count))
        .collect::<Vec<_>>()
        .join(" | ");
    let _ = writeln!(out, "\nBalance (10 planets)");
    let _ = writeln!(out, "  Elements  : {element_parts}");
    let _ = writeln!(out, "  Modalities: {modality_parts}");
    let _ = writeln!(out, "\n{FOOTER}");
    out
}

// ---------------------------------------------------------------------------
// Vedic astrology

fn command_vedic(args: &[String]) -> Result<(), String> {
    let parsed = parse_chart_args(args)?;
    if parsed.help {
        print!("{VEDIC_HELP}");
        return Ok(());
    }
    if parsed.gender.is_some()
        || parsed.houses.is_some()
        || parsed.true_solar_time
        || parsed.zi_next_day
        || parsed.annual.is_some()
        || parsed.monthly.is_some()
    {
        return Err(
            "vedic accepts --at, --tz, --lat, --lon, --ayanamsa, --vargas, --antar, --interpret and --now".into(),
        );
    }
    require_interpret_for_now(&parsed, "vedic")?;
    let moment = moment_from_args(&parsed)?;
    let lat_raw = parsed
        .lat
        .as_deref()
        .ok_or_else(|| "--lat is required for a Vedic chart (e.g. --lat 13.75N)".to_string())?;
    let lon_raw = parsed
        .lon
        .as_deref()
        .ok_or_else(|| "--lon is required for a Vedic chart (e.g. --lon 100.5E)".to_string())?;
    let latitude = parse_coordinate(lat_raw, CoordKind::Latitude)?;
    let longitude = parse_coordinate(lon_raw, CoordKind::Longitude)?;
    let ayanamsa = match &parsed.ayanamsa {
        Some(raw) => raw.parse::<Ayanamsa>().map_err(|e| e.to_string())?,
        None => Ayanamsa::Lahiri,
    };
    let options = VedicOptions { ayanamsa };
    let chart = compute_vedic_with_options(moment, latitude, longitude, &options)
        .map_err(|e| e.to_string())?;
    let mut output = format_vedic(&chart, parsed.vargas, parsed.antar);
    if parsed.interpret {
        let now = interpretation_time(&parsed, moment)?;
        output.push('\n');
        output.push_str(&interpret_vedic(&chart, Some(now)).render());
    }
    print!("{output}");
    Ok(())
}

fn rashi_short(index: usize) -> &'static str {
    const SHORT: [&str; 12] = [
        "Mes", "Vrb", "Mit", "Kar", "Sim", "Kan", "Tul", "Vsc", "Dha", "Mak", "Kum", "Mee",
    ];
    SHORT[index % 12]
}

fn format_vedic(chart: &VedicChart, vargas: bool, antar: bool) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "Vedic Chart (Jyotish) — {}",
        chart.ayanamsa_kind.name()
    );
    let _ = writeln!(out, "Time       : {}", format_header_time(&chart.moment));
    let _ = writeln!(
        out,
        "Place      : {}",
        format_coordinates(chart.latitude, chart.longitude_east)
    );
    let _ = writeln!(
        out,
        "Ayanamsa   : {:.6}° — {}",
        chart.ayanamsa,
        chart.ayanamsa_kind.name()
    );
    let _ = writeln!(
        out,
        "Lagna      : {} ({}) | Nakshatra {} pada {} | Navamsa {}",
        format_zodiac_longitude(chart.ascendant),
        RASHI_NAMES[chart.lagna_rashi],
        NAKSHATRA_NAMES[chart.lagna_nakshatra],
        chart.lagna_pada,
        RASHI_NAMES[chart.lagna_navamsa]
    );
    let _ = writeln!(out, "\nPanchang");
    let _ = writeln!(
        out,
        "  Tithi  : {} (#{})",
        chart.tithi.name, chart.tithi.number
    );
    let _ = writeln!(out, "  Vaara  : {}", chart.vaara);
    let _ = writeln!(out, "  Yoga   : {} (#{})", chart.yoga.1, chart.yoga.0);
    let _ = writeln!(out, "  Karana : {} (#{})", chart.karana.1, chart.karana.0);

    let _ = writeln!(out, "\nGrahas");
    let _ = writeln!(
        out,
        "  {:<8} {:<24} {:>5}  {:<24} {:<10} Motion",
        "Graha", "Rashi (D1)", "House", "Nakshatra (pada)", "Navamsa"
    );
    for planet in &chart.planets {
        let _ = writeln!(
            out,
            "  {:<8} {:<24} {:>5}  {:<24} {:<10} {}",
            planet.graha.name(),
            format!(
                "{} {}",
                planet.rashi_name(),
                format_sign_degree(planet.longitude)
            ),
            planet.house,
            format!("{} ({})", planet.nakshatra_name(), planet.pada),
            RASHI_NAMES[planet.navamsa],
            if planet.retrograde {
                "retrograde"
            } else {
                "direct"
            }
        );
    }

    let _ = writeln!(out, "\nGraha Drishti (Vedic aspects)");
    for graha in Graha::ALL {
        let mut grouped: BTreeMap<usize, Vec<&'static str>> = BTreeMap::new();
        for aspect in chart.aspects_from(graha) {
            grouped
                .entry(aspect.offset)
                .or_default()
                .push(aspect.to.name());
        }
        if grouped.is_empty() {
            continue;
        }
        let parts = grouped
            .iter()
            .map(|(offset, targets)| format!("{offset}th: {}", targets.join(", ")))
            .collect::<Vec<_>>()
            .join("; ");
        let _ = writeln!(out, "  {:<8} {}", graha.name(), parts);
    }

    let _ = writeln!(out, "\nVimshottari Dasha");
    let _ = writeln!(
        out,
        "  Birth lord: {} | balance at birth: {:.2} years",
        chart.dasha.birth_lord.name(),
        chart.dasha.balance_years
    );
    for (index, period) in chart.dasha.periods.iter().enumerate() {
        let _ = writeln!(
            out,
            "  {:>2}. {:<8} age {:>5.2}–{:<5.2}  {} → {}",
            index + 1,
            period.lord.name(),
            period.start_age_years,
            period.start_age_years + period.years,
            local_date_from_jd(period.start_jd, chart.moment.offset_minutes()),
            local_date_from_jd(period.end_jd, chart.moment.offset_minutes())
        );
        if antar {
            for (sub_index, sub) in period.antardashas.iter().enumerate() {
                let _ = writeln!(
                    out,
                    "       {:>2}. {:<8} age {:>6.2}–{:<6.2}  {} → {}",
                    sub_index + 1,
                    sub.lord.name(),
                    sub.start_age_years,
                    sub.start_age_years + sub.years,
                    local_date_from_jd(sub.start_jd, chart.moment.offset_minutes()),
                    local_date_from_jd(sub.end_jd, chart.moment.offset_minutes())
                );
            }
        }
    }
    if !antar {
        let _ = writeln!(
            out,
            "  (use --antar to list all nine antardashas inside each mahadasha)"
        );
    }

    if vargas {
        let _ = writeln!(out, "\nShodashavarga (D1–D60 divisional charts)");
        let _ = writeln!(
            out,
            "  {:<5} {:<5} {:<5} {:<5} {:<5} {:<5} {:<5} {:<5} {:<5} {:<5} {:<5}",
            "Varga", "Lagna", "Sun", "Moon", "Mars", "Merc", "Jup", "Ven", "Sat", "Rahu", "Ketu"
        );
        for varga in Varga::ALL {
            let mut cells = Vec::with_capacity(10);
            cells.push(format!("{:<5}", rashi_short(chart.varga_lagna(varga))));
            for graha in Graha::ALL {
                let sign = chart
                    .varga_sign(graha, varga)
                    .expect("all nine grahas are present");
                cells.push(format!("{:<5}", rashi_short(sign)));
            }
            let _ = writeln!(out, "  {:<5} {}", varga.code(), cells.join(" "));
        }
        let _ = writeln!(
            out,
            "  Signs: Mes=Mesha Vrb=Vrishabha Mit=Mithuna Kar=Karka Sim=Simha Kan=Kanya Tul=Tula Vsc=Vrishchika Dha=Dhanu Mak=Makara Kum=Kumbha Mee=Meena"
        );
    }
    if !chart.notes.is_empty() {
        let _ = writeln!(out, "\nNotes");
        for note in &chart.notes {
            let _ = writeln!(out, "  · {note}");
        }
        for note in &chart.dasha.notes {
            let _ = writeln!(out, "  · {note}");
        }
    }
    let _ = writeln!(out, "\n{FOOTER}");
    out
}

// ---------------------------------------------------------------------------
// Human Design

fn command_humandesign(args: &[String]) -> Result<(), String> {
    let parsed = parse_chart_args(args)?;
    if parsed.help {
        print!("{HD_HELP}");
        return Ok(());
    }
    if parsed.lat.is_some()
        || parsed.lon.is_some()
        || parsed.gender.is_some()
        || parsed.houses.is_some()
        || parsed.true_solar_time
        || parsed.zi_next_day
        || parsed.ayanamsa.is_some()
        || parsed.annual.is_some()
        || parsed.monthly.is_some()
        || parsed.vargas
        || parsed.antar
    {
        return Err(
            "humandesign accepts only --at and --tz, plus --interpret/--now (location is not used)"
                .into(),
        );
    }
    require_interpret_for_now(&parsed, "humandesign")?;
    let moment = moment_from_args(&parsed)?;
    let chart = compute_human_design(moment).map_err(|e| e.to_string())?;
    let mut output = format_humandesign(&chart);
    if parsed.interpret {
        let now = interpretation_time(&parsed, moment)?;
        output.push('\n');
        output.push_str(&interpret_human_design(&chart, Some(now)).render());
    }
    print!("{output}");
    Ok(())
}

fn format_humandesign(chart: &HumanDesignChart) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Human Design Chart");
    let _ = writeln!(out, "Birth      : {}", format_header_time(&chart.moment));
    let _ = writeln!(
        out,
        "Design     : {} (Sun 88° of solar arc before birth)",
        format_header_time(&chart.design_moment)
    );
    let _ = writeln!(out, "Type       : {}", chart.hd_type.name());
    let _ = writeln!(out, "Strategy   : {}", chart.strategy());
    let _ = writeln!(
        out,
        "Authority  : {} — {}",
        chart.authority.name(),
        chart.authority.description()
    );
    let _ = writeln!(out, "Profile    : {}", chart.profile_label());
    let _ = writeln!(out, "Definition : {}", chart.definition.name());
    let _ = writeln!(
        out,
        "Signature  : {} | Not-self theme: {}",
        chart.signature(),
        chart.not_self_theme()
    );
    let _ = writeln!(out, "Cross      : {}", chart.cross.label());

    let defined = if chart.defined_centers.is_empty() {
        "none".to_string()
    } else {
        chart
            .defined_centers
            .iter()
            .map(|c| c.name())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let open = if chart.open_centers.is_empty() {
        "none".to_string()
    } else {
        chart
            .open_centers
            .iter()
            .map(|c| c.name())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let _ = writeln!(
        out,
        "\nCenters ({} defined, {} open)",
        chart.defined_centers.len(),
        chart.open_centers.len()
    );
    let _ = writeln!(out, "  Defined: {defined}");
    let _ = writeln!(out, "  Open   : {open}");

    let _ = writeln!(out, "\nChannels");
    if chart.channels.is_empty() {
        let _ = writeln!(out, "  (none)");
    } else {
        for channel in &chart.channels {
            let _ = writeln!(out, "  {channel}");
        }
    }

    let _ = writeln!(out, "\nActivations (gate.line [color tone base])");
    let _ = writeln!(
        out,
        "  {:<12} {:<24} {:<24}",
        "Body", "Personality (conscious)", "Design (unconscious)"
    );
    for (p, d) in chart.personality.iter().zip(chart.design.iter()) {
        let cell = |a: &astro::human_design::Activation| {
            format!(
                "{}.{} [C{} T{} B{}]",
                a.position.gate,
                a.position.line,
                a.position.color,
                a.position.tone,
                a.position.base
            )
        };
        let _ = writeln!(
            out,
            "  {:<12} {:<24} {:<24}",
            p.body.name(),
            cell(p),
            cell(d)
        );
    }
    let gates = chart
        .active_gates
        .iter()
        .map(|g| g.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let _ = writeln!(
        out,
        "\nActive gates ({}): {gates}",
        chart.active_gates.len()
    );

    if !chart.notes.is_empty() {
        let _ = writeln!(out, "\nNotes");
        for note in &chart.notes {
            let _ = writeln!(out, "  · {note}");
        }
    }
    let _ = writeln!(out, "\n{FOOTER}");
    out
}

// ---------------------------------------------------------------------------
// Rule-based interpretation of all four systems

fn command_reading(args: &[String]) -> Result<(), String> {
    let parsed = parse_chart_args(args)?;
    if parsed.help {
        print!("{READING_HELP}");
        return Ok(());
    }
    if parsed.vargas || parsed.antar || parsed.annual.is_some() || parsed.monthly.is_some() {
        return Err("reading produces interpretations, not raw tables; --vargas/--antar/--annual/--monthly are not used here".into());
    }
    let moment = moment_from_args(&parsed)?;
    let lat_raw = parsed
        .lat
        .as_deref()
        .ok_or_else(|| "--lat is required for a full reading (e.g. --lat 13.75N)".to_string())?;
    let lon_raw = parsed
        .lon
        .as_deref()
        .ok_or_else(|| "--lon is required for a full reading (e.g. --lon 100.5E)".to_string())?;
    let latitude = parse_coordinate(lat_raw, CoordKind::Latitude)?;
    let longitude = parse_coordinate(lon_raw, CoordKind::Longitude)?;
    let gender = match parsed.gender.as_deref() {
        Some("male") | Some("m") => Some(Gender::Male),
        Some("female") | Some("f") => Some(Gender::Female),
        Some(other) => return Err(format!("unknown gender '{other}' (use male or female)")),
        None => None,
    };
    let house_system = match &parsed.houses {
        Some(raw) => raw.parse::<HouseSystem>().map_err(|e| e.to_string())?,
        None => HouseSystem::Placidus,
    };
    let ayanamsa = match &parsed.ayanamsa {
        Some(raw) => raw.parse::<Ayanamsa>().map_err(|e| e.to_string())?,
        None => Ayanamsa::Lahiri,
    };
    let bazi = compute_bazi(
        moment,
        Some(longitude),
        &BaziOptions {
            use_true_solar_time: parsed.true_solar_time,
            late_zi_next_day: parsed.zi_next_day,
            gender,
        },
    )
    .map_err(|e| e.to_string())?;
    let western =
        compute_western(moment, latitude, longitude, house_system).map_err(|e| e.to_string())?;
    let vedic = compute_vedic_with_options(moment, latitude, longitude, &VedicOptions { ayanamsa })
        .map_err(|e| e.to_string())?;
    let hd = compute_human_design(moment).map_err(|e| e.to_string())?;
    let now = interpretation_time(&parsed, moment)?;
    let reading = interpret_reading(&bazi, &western, &vedic, &hd, Some(now));
    let now_display = Moment::from_jd(now.jd_ut(), moment.offset_minutes());

    let mut out = String::new();
    let _ = writeln!(out, "Reading — rule-based interpretation of four systems");
    let _ = writeln!(out, "Birth    : {}", format_header_time(&moment));
    let _ = writeln!(
        out,
        "Place    : {}",
        format_coordinates(latitude, longitude)
    );
    let _ = writeln!(
        out,
        "Settings : Western {} houses | Vedic {} | Timing reference {}",
        house_system,
        ayanamsa.name(),
        format_header_time(&now_display)
    );
    let _ = writeln!(out);
    out.push_str(&reading.render());
    print!("{out}");
    Ok(())
}

// ---------------------------------------------------------------------------
// One-line quick report

const THAI_WEEKDAYS: [&str; 7] = [
    "วันอาทิตย์",
    "วันจันทร์",
    "วันอังคาร",
    "วันพุธ",
    "วันพฤหัสบดี",
    "วันศุกร์",
    "วันเสาร์",
];
const THAI_MONTHS: [&str; 12] = [
    "มกราคม",
    "กุมภาพันธ์",
    "มีนาคม",
    "เมษายน",
    "พฤษภาคม",
    "มิถุนายน",
    "กรกฎาคม",
    "สิงหาคม",
    "กันยายน",
    "ตุลาคม",
    "พฤศจิกายน",
    "ธันวาคม",
];

fn looks_like_date(raw: &str) -> bool {
    let raw = raw.trim();
    let parts: Vec<&str> = raw
        .split(|character| character == '/' || character == '-' || character == '.')
        .collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
}

fn parse_quick_date(raw: &str) -> Result<(i32, u32, u32), String> {
    let parts: Vec<&str> = raw
        .split(|character| character == '/' || character == '-' || character == '.')
        .collect();
    if parts.len() != 3 {
        return Err(format!(
            "อ่านวันที่ไม่ได้: '{raw}' (ตัวอย่าง: 08/08/1992 หรือ 1992-08-08)"
        ));
    }
    let (day_text, month_text, year_text) = if parts[0].len() == 4 {
        (parts[2], parts[1], parts[0])
    } else {
        (parts[0], parts[1], parts[2])
    };
    if year_text.len() != 4 {
        return Err(format!("ปี '{year_text}' ต้องมี 4 หลัก (ค.ศ. หรือ พ.ศ.)"));
    }
    let mut year: i32 = year_text
        .parse()
        .map_err(|_| format!("ปี '{year_text}' ไม่ถูกต้อง"))?;
    if year > 2400 {
        // Buddhist Era (พ.ศ.) → Gregorian year.
        year -= 543;
    }
    if !(1800..=2100).contains(&year) {
        return Err(format!("ปี {year} อยู่นอกช่วงที่รองรับ (1800–2100 ค.ศ.)"));
    }
    let month: u32 = month_text
        .parse()
        .map_err(|_| format!("เดือน '{month_text}' ไม่ถูกต้อง"))?;
    let day: u32 = day_text
        .parse()
        .map_err(|_| format!("วัน '{day_text}' ไม่ถูกต้อง"))?;
    CivilDateTime::new(year, month, day, 0, 0, 0.0).map_err(|_| format!("วันที่ไม่ถูกต้อง: '{raw}'"))?;
    Ok((year, month, day))
}

fn parse_quick_time(raw: &str) -> Result<(u32, u32, f64), String> {
    let mut cleaned = String::with_capacity(raw.len());
    for character in raw.chars() {
        if character.is_ascii_digit() {
            cleaned.push(character);
        } else if character == '.' || character == ':' {
            cleaned.push(' ');
        } else {
            cleaned.push(' ');
        }
    }
    let mut tokens: Vec<&str> = cleaned.split_whitespace().collect();
    if tokens.is_empty() {
        return Err(format!("อ่านเวลาไม่ได้: '{raw}' (ตัวอย่าง: 16.49 หรือ 16:49)"));
    }
    let (hour_text, minute_text, second_text): (String, String, String) = if tokens.len() == 1 {
        let token = tokens[0];
        if token.len() <= 2 {
            (token.to_string(), "0".to_string(), "0".to_string())
        } else if token.len() <= 4 {
            let split = token.len() - 2;
            (
                token[..split].to_string(),
                token[split..].to_string(),
                "0".to_string(),
            )
        } else {
            return Err(format!("อ่านเวลาไม่ได้: '{raw}' (ตัวอย่าง: 16.49 หรือ 16:49)"));
        }
    } else if tokens.len() == 2 {
        (
            tokens.remove(0).to_string(),
            tokens.remove(0).to_string(),
            "0".to_string(),
        )
    } else if tokens.len() == 3 {
        (
            tokens.remove(0).to_string(),
            tokens.remove(0).to_string(),
            tokens.remove(0).to_string(),
        )
    } else {
        return Err(format!("อ่านเวลาไม่ได้: '{raw}' (ตัวอย่าง: 16.49 หรือ 16:49)"));
    };
    let hour: u32 = hour_text
        .parse()
        .map_err(|_| format!("ชั่วโมง '{hour_text}' ไม่ถูกต้อง"))?;
    let minute: u32 = minute_text
        .parse()
        .map_err(|_| format!("นาที '{minute_text}' ไม่ถูกต้อง"))?;
    let second: f64 = second_text
        .parse()
        .map_err(|_| format!("วินาที '{second_text}' ไม่ถูกต้อง"))?;
    if hour > 23 {
        return Err(format!("ชั่วโมง {hour} ต้องอยู่ใน 0–23"));
    }
    if minute > 59 {
        return Err(format!("นาที {minute} ต้องอยู่ใน 0–59"));
    }
    if !(0.0..60.0).contains(&second) {
        return Err(format!("วินาที {second} ต้องอยู่ใน 0–59"));
    }
    Ok((hour, minute, second))
}

fn parse_quick_gender(token: &str) -> Option<Option<Gender>> {
    let token = token.trim().to_lowercase();
    match token.as_str() {
        "male" | "m" | "man" | "ชาย" | "ผู้ชาย" => Some(Some(Gender::Male)),
        "female" | "f" | "woman" | "หญิง" | "ผู้หญิง" => {
            Some(Some(Gender::Female))
        }
        "unspecified" | "unknown" | "ไม่ระบุ" | "-" => Some(None),
        _ => None,
    }
}

struct QuickInput {
    local: CivilDateTime,
    place: Place,
    gender: Option<Gender>,
}

fn parse_quick_input(args: &[String]) -> Result<QuickInput, String> {
    if args.len() < 3 {
        return Err("รูปแบบที่ใช้ได้: realwor 08/08/1992 16.49 Yala ชาย".to_string());
    }
    let (year, month, day) = parse_quick_date(&args[0])?;
    let (hour, minute, second) = parse_quick_time(&args[1])?;
    let local = CivilDateTime::new(year, month, day, hour, minute, second)
        .map_err(|error| error.to_string())?;

    let mut rest: Vec<&str> = args[2..]
        .iter()
        .flat_map(|argument| argument.split_whitespace())
        .collect();
    let mut gender = None;
    let mut gender_consumed = false;
    if let Some(last) = rest.last().copied() {
        if let Some(parsed) = parse_quick_gender(last) {
            gender = parsed;
            rest.pop();
            gender_consumed = true;
        }
    }
    if !gender_consumed {
        if let Some(first) = rest.first().copied() {
            if let Some(parsed) = parse_quick_gender(first) {
                gender = parsed;
                rest.remove(0);
            }
        }
    }
    if rest.is_empty() {
        return Err("ต้องระบุสถานที่ เช่น: realwor 08/08/1992 16.49 Yala ชาย".to_string());
    }
    let query = rest.join(" ");
    let place = find_place(&query).ok_or_else(|| {
        format!(
            "ไม่พบสถานที่ '{query}' ในฐานข้อมูล — ดูรายการด้วย 'realwor places' หรือใช้คำสั่งเต็มพร้อม --lat/--lon/--tz"
        )
    })?;
    Ok(QuickInput {
        local,
        place,
        gender,
    })
}

fn format_thai_datetime(moment: &Moment) -> String {
    let local = moment.local();
    let weekday = THAI_WEEKDAYS[local.weekday() as usize % 7];
    let month = THAI_MONTHS[local.month.saturating_sub(1) as usize % 12];
    let second = local.second.round() as u32;
    let seconds = if local.second.fract().abs() > 1e-6 || second > 0 {
        format!(":{second:02}")
    } else {
        String::new()
    };
    format!(
        "{weekday} {} {month} {} (ค.ศ. {}) เวลา {:02}:{:02}{seconds} น. ({})",
        local.day,
        local.year + 543,
        local.year,
        local.hour,
        local.minute,
        format_offset_minutes(moment.offset_minutes())
    )
}

fn strip_engine_footer(text: &str) -> String {
    let mut out = text.trim_end().to_string();
    if let Some(index) = out.rfind(FOOTER) {
        out.truncate(index);
        out = out.trim_end().to_string();
    }
    out.push('\n');
    out
}

fn quick_glossary() -> Vec<&'static str> {
    vec![
        "ภาคที่ 1 คือคำตีความภาษาไทย (สรุปก่อน แล้วจึงแยกตามศาสตร์); ภาคที่ 2 คือผลคำนวณเต็มจากเอนจิน",
        "BaZi (โหราศาสตร์จีน): Day Master = ธาตุตัวตน; Ten Gods = บทบาทของธาตุ; Luck cycle = จังหวะชีวิต 10 ปี",
        "Vedic (โหราศาสตร์อินเดีย): Lagna = ลัคนา; Graha = ดาว 9 ดวง; Dasha = ช่วงเวลา; Varga = ดวงย่อย",
        "Western: House = เรือนชีวิต 1–12; Aspect = มุมระหว่างดาว; Dignity = กำลังของดาวตามราศี",
        "Human Design: Type = วิธีใช้พลังงาน; Authority = วิธีตัดสินใจ; Profile = แบบแผนชีวิต",
        "Center = ศูนย์พลังงาน; Channel = ช่องทางพลังงาน; Incarnation Cross = แกนทิศทางชีวิต (ดูคำอธิบายในหัวข้อ HD)",
        "รหัสอย่าง 7/13 | 2/1 คือ 'ประตู' (Gate) 1–64 ไม่ใช่ดาวเคราะห์ — แต่ละประตูแทนคุณภาพชีวิต",
    ]
}

fn command_quick(args: &[String]) -> Result<(), String> {
    if args
        .first()
        .is_some_and(|argument| argument == "--help" || argument == "-h")
    {
        print!("{QUICK_HELP}");
        return Ok(());
    }
    let quick = parse_quick_input(args)?;
    let birth = Moment::from_local(quick.local, quick.place.utc_offset_minutes);
    let options = BaziOptions {
        gender: quick.gender,
        ..Default::default()
    };
    let bazi = compute_bazi(birth, Some(quick.place.longitude), &options)
        .map_err(|error| error.to_string())?;
    let western = compute_western(
        birth,
        quick.place.latitude,
        quick.place.longitude,
        HouseSystem::Placidus,
    )
    .map_err(|error| error.to_string())?;
    let vedic = compute_vedic_with_options(
        birth,
        quick.place.latitude,
        quick.place.longitude,
        &VedicOptions {
            ayanamsa: Ayanamsa::Lahiri,
        },
    )
    .map_err(|error| error.to_string())?;
    let hd = compute_human_design(birth).map_err(|error| error.to_string())?;
    let now = Moment::now_utc();
    let reading = interpret_reading(&bazi, &western, &vedic, &hd, Some(now));
    print!(
        "{}",
        format_quick_report(&quick, birth, &bazi, &western, &vedic, &hd, &reading, now)
    );
    Ok(())
}

fn command_places(args: &[String]) -> Result<(), String> {
    if args
        .first()
        .is_some_and(|argument| argument == "--help" || argument == "-h")
    {
        print!("{PLACES_HELP}");
        return Ok(());
    }
    let places = all_places();
    let mut out = String::new();
    let _ = writeln!(out, "Built-in places ({}):", places.len());
    let _ = writeln!(
        out,
        "  {:<26} {:<20} {:<22} {:<20} UTC",
        "Name", "Thai", "Country", "Lat/Lon"
    );
    for place in &places {
        let _ = writeln!(
            out,
            "  {:<26} {:<20} {:<22} {:<20} {}",
            place.name,
            place.thai_name,
            place.country,
            format!("{:.4},{:.4}", place.latitude, place.longitude),
            format_offset_minutes(place.utc_offset_minutes)
        );
    }
    let _ = writeln!(
        out,
        "\nพิกัดเป็นค่าประมาณสำหรับการอ่านด่วน; ไม่ปรับ DST — ใช้คำสั่งเต็มพร้อม --tz สำหรับประเทศที่มี DST"
    );
    print!("{out}");
    Ok(())
}

fn take_knowledge_data_dir(args: &[String]) -> Result<(Option<PathBuf>, Vec<String>), String> {
    let mut data_dir = None;
    let mut rest = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--data-dir" {
            let value = args
                .get(i + 1)
                .ok_or_else(|| "--data-dir needs a directory".to_string())?;
            data_dir = Some(PathBuf::from(value));
            i += 2;
        } else {
            rest.push(args[i].clone());
            i += 1;
        }
    }
    Ok((data_dir, rest))
}

#[derive(Clone)]
enum KnowledgeMode {
    Legacy {
        data_dir: PathBuf,
    },
    Vault {
        root: PathBuf,
        vault_dir: PathBuf,
        data_dir: PathBuf,
    },
}

fn knowledge_mode_for_root(path: &Path) -> KnowledgeMode {
    let root = path.to_path_buf();
    if root.join("vault").is_dir() {
        KnowledgeMode::Vault {
            vault_dir: root.join("vault"),
            data_dir: root.join("data"),
            root,
        }
    } else if root.join("entries.tsv").exists() || root.join("events.jsonl").exists() {
        KnowledgeMode::Legacy { data_dir: root }
    } else {
        KnowledgeMode::Vault {
            vault_dir: root.join("vault"),
            data_dir: root.join("data"),
            root,
        }
    }
}

fn knowledge_mode(data_dir: Option<&Path>) -> KnowledgeMode {
    if let Some(path) = data_dir {
        return knowledge_mode_for_root(path);
    }
    if let Ok(env_dir) = std::env::var("REALWOR_KNOWLEDGE_DIR") {
        if !env_dir.trim().is_empty() {
            return knowledge_mode_for_root(Path::new(&env_dir));
        }
    }
    let data = knowledge::default_data_dir();
    let root = data
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| data.clone());
    if root.join("vault").is_dir() {
        KnowledgeMode::Vault {
            root: root.clone(),
            vault_dir: root.join("vault"),
            data_dir: data,
        }
    } else {
        KnowledgeMode::Legacy { data_dir: data }
    }
}

fn print_kb_warnings(kb: &knowledge::KnowledgeBase) {
    for warning in kb.warnings() {
        eprintln!("warning: {warning}");
    }
}

fn load_legacy_kb_for_cli(data_dir: &Path) -> Result<knowledge::KnowledgeBase, String> {
    let mut kb = knowledge::KnowledgeBase::open_dir(data_dir).map_err(|error| error.to_string())?;
    kb.set_actor("cli");
    print_kb_warnings(&kb);
    Ok(kb)
}

struct VaultContext {
    _root: PathBuf,
    vault_dir: PathBuf,
    data_dir: PathBuf,
    index_path: PathBuf,
    vault: knowledge::Vault,
    kb: knowledge::KnowledgeBase,
}

fn load_vault_context(
    root: &Path,
    vault_dir: &Path,
    data_dir: &Path,
) -> Result<VaultContext, String> {
    let vault = knowledge::load_vault(vault_dir).map_err(|error| error.to_string())?;
    for warning in &vault.warnings {
        eprintln!("warning: {warning}");
    }
    let kb = knowledge::KnowledgeBase::from_entries(vault.entries.clone());
    Ok(VaultContext {
        _root: root.to_path_buf(),
        vault_dir: vault_dir.to_path_buf(),
        data_dir: data_dir.to_path_buf(),
        index_path: data_dir.join("index.sqlite"),
        vault,
        kb,
    })
}

fn write_generated_tsv(text: &str, data_dir: &Path) -> Result<bool, String> {
    std::fs::create_dir_all(data_dir)
        .map_err(|error| format!("could not create '{}': {error}", data_dir.display()))?;
    let path = data_dir.join("entries.tsv");
    let changed = std::fs::read_to_string(&path)
        .map(|current| current != text)
        .unwrap_or(true);
    if changed {
        std::fs::write(&path, text)
            .map_err(|error| format!("could not write '{}': {error}", path.display()))?;
    }
    Ok(changed)
}

fn ensure_vault_artifacts(ctx: &VaultContext) -> Result<(), String> {
    knowledge::ensure_index(&ctx.index_path, &ctx.vault.entries)
        .map_err(|error| error.to_string())?;
    write_generated_tsv(&ctx.kb.export_tsv(), &ctx.data_dir)?;
    Ok(())
}

fn vault_event_kb(ctx: &VaultContext) -> Result<knowledge::KnowledgeBase, String> {
    let mut kb =
        knowledge::KnowledgeBase::open_dir(&ctx.data_dir).map_err(|error| error.to_string())?;
    kb.set_actor("cli");
    print_kb_warnings(&kb);
    Ok(kb)
}

fn load_read_store(
    mode: &KnowledgeMode,
) -> Result<(knowledge::KnowledgeBase, Option<VaultContext>), String> {
    match mode {
        KnowledgeMode::Legacy { data_dir } => Ok((load_legacy_kb_for_cli(data_dir)?, None)),
        KnowledgeMode::Vault {
            root,
            vault_dir,
            data_dir,
        } => {
            let ctx = load_vault_context(root, vault_dir, data_dir)?;
            ensure_vault_artifacts(&ctx)?;
            let kb = ctx.kb.clone();
            Ok((kb, Some(ctx)))
        }
    }
}

fn knowledge_epistemic(value: &str) -> Result<knowledge::Epistemic, String> {
    knowledge::Epistemic::parse(value)
        .ok_or_else(|| format!("invalid epistemic '{value}' (use empirical, formal or symbolic)"))
}

fn command_knowledge(args: &[String]) -> Result<(), String> {
    if args.is_empty()
        || args
            .first()
            .is_some_and(|argument| argument == "--help" || argument == "-h")
    {
        print!("{KNOWLEDGE_HELP}");
        return Ok(());
    }

    let (data_dir, args) = take_knowledge_data_dir(args)?;
    if args.is_empty() {
        print!("{KNOWLEDGE_HELP}");
        return Ok(());
    }
    let mode = knowledge_mode(data_dir.as_deref());

    match args[0].as_str() {
        "history" => return command_knowledge_history(&mode, &args[1..]),
        "lint" => {
            if args.len() > 1 && args[1].starts_with("--") {
                return Err(format!(
                    "unexpected argument '{}' for knowledge lint",
                    args[1]
                ));
            }
            return command_knowledge_lint(&mode);
        }
        "reconcile" => {
            if args.len() > 1 && args[1].starts_with("--") {
                return Err(format!(
                    "unexpected argument '{}' for knowledge reconcile",
                    args[1]
                ));
            }
            return command_knowledge_reconcile(&mode);
        }
        "export" => return command_knowledge_export(&mode, &args[1..]),
        "import" => return command_knowledge_import(&mode, &args[1..]),
        "build" => return command_knowledge_build(&mode, &args[1..]),
        "open" => return command_knowledge_open(&mode, &args[1..]),
        "--help" | "-h" => {
            print!("{KNOWLEDGE_HELP}");
            return Ok(());
        }
        _ => {}
    }

    let (kb, vault_ctx) = load_read_store(&mode)?;

    let mut list = false;
    let mut show_categories = false;
    let mut category: Option<String> = None;
    let mut domain: Option<String> = None;
    let mut entry_type: Option<String> = None;
    let mut epistemic: Option<knowledge::Epistemic> = None;
    let mut id: Option<String> = None;
    let mut limit = 10usize;
    let mut min_score = 0.0f64;
    let mut semantic = false;
    let mut query_parts: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--list" | "-l" => list = true,
            "--categories" => show_categories = true,
            "--semantic" => semantic = true,
            "--id" => {
                let value = args
                    .get(i + 1)
                    .ok_or_else(|| "--id needs a knowledge entry id".to_string())?;
                id = Some(value.clone());
                i += 1;
            }
            "--category" | "--domain" if args[i] == "--category" || args[i] == "--domain" => {
                let value = args
                    .get(i + 1)
                    .ok_or_else(|| "--category/--domain needs a value".to_string())?;
                if args[i] == "--category" {
                    category = Some(value.trim().to_lowercase());
                } else {
                    domain = Some(value.trim().to_lowercase());
                }
                i += 1;
            }
            "--entry-type" | "--entry_type" => {
                let value = args
                    .get(i + 1)
                    .ok_or_else(|| "--entry-type needs a value".to_string())?;
                entry_type = Some(value.trim().to_lowercase());
                i += 1;
            }
            "--epistemic" => {
                let value = args
                    .get(i + 1)
                    .ok_or_else(|| "--epistemic needs empirical, formal or symbolic".to_string())?;
                epistemic = Some(knowledge_epistemic(value)?);
                i += 1;
            }
            "--limit" => {
                let value = args
                    .get(i + 1)
                    .ok_or_else(|| "--limit needs a positive number".to_string())?;
                limit = value
                    .parse::<usize>()
                    .map_err(|_| format!("invalid --limit value '{value}'"))?;
                if limit == 0 {
                    return Err("--limit must be at least 1".to_string());
                }
                i += 1;
            }
            "--min-score" => {
                let value = args
                    .get(i + 1)
                    .ok_or_else(|| "--min-score needs a number".to_string())?;
                min_score = value
                    .parse::<f64>()
                    .map_err(|_| format!("invalid --min-score value '{value}'"))?;
                if !min_score.is_finite() {
                    return Err("--min-score must be a finite number".to_string());
                }
                i += 1;
            }
            other if other.starts_with("--") => {
                return Err(format!("unexpected argument '{other}'"));
            }
            other => query_parts.push(other.to_string()),
        }
        i += 1;
    }

    let query = query_parts.join(" ");

    if semantic {
        match kb.search_semantic(&query, limit) {
            Ok(_) => {}
            Err(knowledge::KnowledgeError::NotImplemented) => {
                eprintln!("warning: semantic search is not implemented yet; falling back to BM25");
            }
            Err(error) => return Err(error.to_string()),
        }
    }

    if show_categories {
        let counts = kb.category_counts();
        let mut out = String::new();
        let _ = writeln!(out, "Knowledge categories ({}):", counts.len());
        for (name, count) in counts {
            let _ = writeln!(out, "  {name:<16} {count:>4} entries");
        }
        print!("{out}");
        return Ok(());
    }

    if let Some(id) = id {
        if !query.is_empty() {
            return Err("--id cannot be combined with a search query".to_string());
        }
        let entry = kb.get(&id).ok_or_else(|| {
            format!(
                "knowledge entry '{id}' not found. Use 'realwor knowledge --categories' or --list to browse."
            )
        })?;
        print!("{}", format_knowledge_entry(entry));
        return Ok(());
    }

    let has_filters =
        category.is_some() || domain.is_some() || entry_type.is_some() || epistemic.is_some();
    if list || (query.is_empty() && has_filters) {
        if !query.is_empty() {
            return Err("--list cannot be combined with a search query".to_string());
        }
        let entries: Vec<&knowledge::Entry> = kb
            .entries()
            .iter()
            .filter(|entry| {
                category
                    .as_deref()
                    .is_none_or(|name| entry.in_category(name))
                    && domain
                        .as_deref()
                        .is_none_or(|value| entry.domain.eq_ignore_ascii_case(value))
                    && entry_type
                        .as_deref()
                        .is_none_or(|value| entry.entry_type.eq_ignore_ascii_case(value))
                    && epistemic.is_none_or(|layer| entry.epistemic == layer)
            })
            .collect();
        if entries.is_empty() {
            return Err(match category.as_deref() {
                Some(name) => format!(
                    "no knowledge entries in category '{name}'. Use 'realwor knowledge --categories' to see available categories."
                ),
                None => "no knowledge entries match the filters".to_string(),
            });
        }
        let mut out = String::new();
        match (
            category.as_deref(),
            domain.as_deref(),
            entry_type.as_deref(),
            epistemic,
        ) {
            (Some(name), None, None, Some(layer)) => {
                let _ = writeln!(
                    out,
                    "Knowledge entries in category '{name}' and epistemic '{layer}' ({}):",
                    entries.len()
                );
            }
            (Some(name), None, None, None) => {
                let _ = writeln!(
                    out,
                    "Knowledge entries in category '{name}' ({}):",
                    entries.len()
                );
            }
            (None, None, None, Some(layer)) => {
                let _ = writeln!(
                    out,
                    "Knowledge entries with epistemic '{layer}' ({}):",
                    entries.len()
                );
            }
            (None, None, None, None) => {
                let _ = writeln!(out, "Knowledge entries ({}):", entries.len());
            }
            _ => {
                let mut header = "Knowledge entries".to_string();
                if let Some(name) = category.as_deref() {
                    let _ = write!(header, " in category '{name}'");
                }
                if let Some(value) = domain.as_deref() {
                    let _ = write!(header, " in domain '{value}'");
                }
                if let Some(value) = entry_type.as_deref() {
                    let _ = write!(header, " of type '{value}'");
                }
                if let Some(layer) = epistemic {
                    let _ = write!(header, " (epistemic: {layer})");
                }
                let _ = writeln!(out, "{header} ({}):", entries.len());
            }
        }
        for entry in entries {
            let _ = writeln!(
                out,
                "  {:<28} {:<18} {:<10} {} / {}",
                entry.id,
                entry.category,
                entry.epistemic.as_str(),
                entry.title_th,
                entry.title_en
            );
        }
        print!("{out}");
        return Ok(());
    }

    if query.is_empty() {
        print!("{KNOWLEDGE_HELP}");
        return Ok(());
    }

    let allowed: Option<HashSet<String>> = match &vault_ctx {
        Some(ctx) => {
            let ids = knowledge::query_candidates(&ctx.index_path, &query)
                .map_err(|error| error.to_string())?;
            if ids.is_empty() {
                None
            } else {
                Some(ids.into_iter().collect())
            }
        }
        None => None,
    };
    let mut ranked = kb.search_ranked_full(
        &query,
        category.as_deref(),
        domain.as_deref(),
        entry_type.as_deref(),
        epistemic,
        allowed.as_ref(),
    );
    ranked.retain(|hit| hit.score >= min_score);
    let total = ranked.len();
    if total == 0 {
        return Err(match category.as_deref() {
            Some(name) => format!("no knowledge entries match '{query}' in category '{name}'"),
            None => format!("no knowledge entries match '{query}'"),
        });
    }
    let mut out = String::new();
    let mut header = format!("Knowledge — {total} match(es) for '{query}'");
    if let Some(name) = category.as_deref() {
        let _ = write!(header, " in category '{name}'");
    }
    if let Some(value) = domain.as_deref() {
        let _ = write!(header, " in domain '{value}'");
    }
    if let Some(value) = entry_type.as_deref() {
        let _ = write!(header, " of type '{value}'");
    }
    if let Some(layer) = epistemic {
        let _ = write!(header, " (epistemic: {layer})");
    }
    if min_score > 0.0 {
        let _ = write!(header, " with score >= {min_score}");
    }
    let _ = writeln!(out, "{header}");
    for (index, hit) in ranked.iter().take(limit).enumerate() {
        let entry = hit.entry;
        let _ = writeln!(
            out,
            "\n{}. {}  [{} · {}]  {} / {}",
            index + 1,
            entry.id,
            entry.category,
            entry.epistemic.as_str(),
            entry.title_th,
            entry.title_en
        );
        let _ = writeln!(out, "   {}", entry.summary_th);
        let _ = writeln!(out, "   {}", entry.summary_en);
    }
    if total > limit {
        let _ = writeln!(
            out,
            "\n(showing {limit} of {total}; use --limit N to see more, or --id <entry-id> for full details)"
        );
    } else {
        let _ = writeln!(out, "\nUse --id <entry-id> for the full entry.");
    }
    print!("{out}");
    Ok(())
}

fn command_knowledge_history(mode: &KnowledgeMode, args: &[String]) -> Result<(), String> {
    let Some(id) = args.first() else {
        return Err("usage: realwor knowledge history <entry-id>".to_string());
    };
    if id == "--help" || id == "-h" {
        print!("{KNOWLEDGE_HELP}");
        return Ok(());
    }
    let kb = match mode {
        KnowledgeMode::Legacy { data_dir } => load_legacy_kb_for_cli(data_dir)?,
        KnowledgeMode::Vault {
            root,
            vault_dir,
            data_dir,
        } => {
            let ctx = load_vault_context(root, vault_dir, data_dir)?;
            ensure_vault_artifacts(&ctx)?;
            vault_event_kb(&ctx)?
        }
    };
    let events = kb.history(id);
    let has_specific_event = events.iter().any(|event| event.id == *id);
    if kb.get(id).is_none() && !has_specific_event {
        return Err(format!(
            "knowledge entry '{id}' not found and has no history"
        ));
    }
    if events.is_empty() {
        println!("No events recorded for '{id}'.");
        return Ok(());
    }
    println!("History for '{id}' ({} events):", events.len());
    for event in events {
        println!(
            "  {}  {:<9} actor={} id={}",
            event.ts, event.op, event.actor, event.id
        );
        println!("    reason: {}", event.reason);
        println!(
            "    before_hash: {}  after_hash: {}  source: {}",
            event.before_hash, event.after_hash, event.source
        );
    }
    Ok(())
}

fn print_knowledge_lint(report: &knowledge::LintReport, entry_count: usize) {
    let asymmetric = report
        .contradictions
        .iter()
        .filter(|pair| !pair.symmetric)
        .count();
    let mut out = String::new();
    let _ = writeln!(out, "Knowledge lint — {entry_count} entries");
    let _ = writeln!(out, "duplicate candidates: {}", report.duplicates.len());
    for candidate in &report.duplicates {
        let _ = writeln!(
            out,
            "  - {} ~ {} ({:.2}): {}",
            candidate.first_id, candidate.second_id, candidate.similarity, candidate.reason
        );
    }
    let _ = writeln!(
        out,
        "contradiction pairs: {} (asymmetric: {})",
        report.contradictions.len(),
        asymmetric
    );
    for pair in &report.contradictions {
        let _ = writeln!(
            out,
            "  - {} <-> {} [{}]",
            pair.first_id,
            pair.second_id,
            if pair.symmetric {
                "symmetric"
            } else {
                "asymmetric"
            }
        );
    }
    let _ = writeln!(
        out,
        "stale entries (>180 days, empirical/formal): {}",
        report.stale_entries.len()
    );
    for id in &report.stale_entries {
        let _ = writeln!(out, "  - {id}");
    }
    let _ = writeln!(
        out,
        "symbolic high-confidence entries without a primary source: {}",
        report.symbolic_high_confidence.len()
    );
    for id in &report.symbolic_high_confidence {
        let _ = writeln!(out, "  - {id}");
    }
    let _ = writeln!(out, "invalid domains: {}", report.invalid_domains.len());
    for id in &report.invalid_domains {
        let _ = writeln!(out, "  - {id}");
    }
    let _ = writeln!(
        out,
        "invalid entry types: {}",
        report.invalid_entry_types.len()
    );
    for id in &report.invalid_entry_types {
        let _ = writeln!(out, "  - {id}");
    }
    let _ = writeln!(
        out,
        "symbolic entries lacking a not-empirical note: {}",
        report.symbolic_missing_note.len()
    );
    for id in &report.symbolic_missing_note {
        let _ = writeln!(out, "  - {id}");
    }
    let _ = writeln!(
        out,
        "status: {}",
        if report.is_clean() { "clean" } else { "issues" }
    );
    print!("{out}");
}

fn command_knowledge_lint(mode: &KnowledgeMode) -> Result<(), String> {
    match mode {
        KnowledgeMode::Legacy { data_dir } => {
            let kb = load_legacy_kb_for_cli(data_dir)?;
            let report = kb.lint();
            print_knowledge_lint(&report, kb.len());
        }
        KnowledgeMode::Vault {
            root,
            vault_dir,
            data_dir,
        } => {
            let ctx = load_vault_context(root, vault_dir, data_dir)?;
            ensure_vault_artifacts(&ctx)?;
            let report = ctx.kb.lint();
            print_knowledge_lint(&report, ctx.kb.len());
        }
    }
    Ok(())
}

fn command_knowledge_reconcile(mode: &KnowledgeMode) -> Result<(), String> {
    let mut kb = match mode {
        KnowledgeMode::Legacy { data_dir } => load_legacy_kb_for_cli(data_dir)?,
        KnowledgeMode::Vault {
            root,
            vault_dir,
            data_dir,
        } => {
            let ctx = load_vault_context(root, vault_dir, data_dir)?;
            ensure_vault_artifacts(&ctx)?;
            vault_event_kb(&ctx)?
        }
    };
    let event = kb.reconcile().map_err(|error| error.to_string())?;
    println!(
        "Reconciled events.jsonl from current entries.tsv ({} entries, 1 reconcile event)",
        kb.len()
    );
    println!("  ts: {}", event.ts);
    println!("  after_hash: {}", event.after_hash);
    Ok(())
}

fn command_knowledge_export(mode: &KnowledgeMode, args: &[String]) -> Result<(), String> {
    let mut format = "json".to_string();
    let mut out_path: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--format" => {
                let value = args
                    .get(i + 1)
                    .ok_or_else(|| "--format needs json or tsv".to_string())?;
                if value != "json" && value != "tsv" {
                    return Err(format!("unknown export format '{value}' (use json or tsv)"));
                }
                format = value.clone();
                i += 1;
            }
            "--out" => {
                let value = args
                    .get(i + 1)
                    .ok_or_else(|| "--out needs a file path".to_string())?;
                out_path = Some(value.clone());
                i += 1;
            }
            other => {
                return Err(format!(
                    "unexpected argument '{other}' for knowledge export"
                ))
            }
        }
        i += 1;
    }
    let out_path = out_path.ok_or_else(|| "--out is required for knowledge export".to_string())?;
    let (kb, _) = load_read_store(mode)?;
    let text = if format == "json" {
        kb.export_json()
    } else {
        kb.export_tsv()
    };
    std::fs::write(&out_path, text)
        .map_err(|error| format!("could not write '{out_path}': {error}"))?;
    println!("Exported {} entries to '{}' ({format})", kb.len(), out_path);
    Ok(())
}

fn command_knowledge_import(mode: &KnowledgeMode, args: &[String]) -> Result<(), String> {
    let mut format = "json".to_string();
    let mut input: Option<String> = None;
    let mut import_mode = knowledge::ImportMode::Merge;
    let mut force = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--format" => {
                let value = args
                    .get(i + 1)
                    .ok_or_else(|| "--format needs json or tsv".to_string())?;
                if value != "json" && value != "tsv" {
                    return Err(format!("unknown import format '{value}' (use json or tsv)"));
                }
                format = value.clone();
                i += 1;
            }
            "--in" | "-i" => {
                let value = args
                    .get(i + 1)
                    .ok_or_else(|| "--in needs a file path".to_string())?;
                input = Some(value.clone());
                i += 1;
            }
            "--mode" => {
                let value = args
                    .get(i + 1)
                    .ok_or_else(|| "--mode needs merge or replace".to_string())?;
                import_mode = knowledge::ImportMode::parse(value).ok_or_else(|| {
                    format!("unknown import mode '{value}' (use merge or replace)")
                })?;
                i += 1;
            }
            "--force" => force = true,
            other => {
                return Err(format!(
                    "unexpected argument '{other}' for knowledge import"
                ))
            }
        }
        i += 1;
    }
    let input = input.ok_or_else(|| "--in is required for knowledge import".to_string())?;
    let text = std::fs::read_to_string(&input)
        .map_err(|error| format!("could not read '{input}': {error}"))?;
    let entries = if format == "json" {
        knowledge::parse_entries_json(&text).map_err(|error| error.to_string())?
    } else {
        let (entries, warnings) =
            knowledge::parse_tsv_with_warnings(&text).map_err(|error| error.to_string())?;
        for warning in warnings {
            eprintln!("warning: {warning}");
        }
        entries
    };
    let summary = match mode {
        KnowledgeMode::Legacy { data_dir } => {
            let mut kb = load_legacy_kb_for_cli(data_dir)?;
            kb.import_entries(entries, import_mode, force)
                .map_err(|error| error.to_string())?
        }
        KnowledgeMode::Vault {
            root,
            vault_dir,
            data_dir,
        } => {
            let ctx = load_vault_context(root, vault_dir, data_dir)?;
            ensure_vault_artifacts(&ctx)?;
            let mut kb = vault_event_kb(&ctx)?;
            let summary = kb
                .import_entries(entries, import_mode, force)
                .map_err(|error| error.to_string())?;
            knowledge::sync_vault(&ctx.vault_dir, kb.entries())
                .map_err(|error| error.to_string())?;
            std::fs::write(ctx.data_dir.join("entries.tsv"), kb.export_tsv())
                .map_err(|error| format!("could not write generated entries.tsv: {error}"))?;
            knowledge::build_index(&ctx.index_path, kb.entries())
                .map_err(|error| error.to_string())?;
            summary
        }
    };
    println!(
        "Imported {} entries (mode={}, added={}, updated={}, skipped={}, removed={})",
        summary.added + summary.updated + summary.skipped,
        if import_mode == knowledge::ImportMode::Replace {
            "replace"
        } else {
            "merge"
        },
        summary.added,
        summary.updated,
        summary.skipped,
        summary.removed
    );
    Ok(())
}

fn command_knowledge_build(mode: &KnowledgeMode, args: &[String]) -> Result<(), String> {
    if args
        .iter()
        .any(|argument| argument == "--help" || argument == "-h")
    {
        print!("{KNOWLEDGE_HELP}");
        return Ok(());
    }
    if !args.is_empty() {
        return Err(format!(
            "unexpected argument '{}' for knowledge build",
            args[0]
        ));
    }
    let KnowledgeMode::Vault {
        vault_dir,
        data_dir,
        ..
    } = mode
    else {
        return Err("knowledge build requires a vault-backed store".to_string());
    };
    let vault = knowledge::load_vault(vault_dir).map_err(|error| error.to_string())?;
    for warning in &vault.warnings {
        eprintln!("warning: {warning}");
    }
    let kb = knowledge::KnowledgeBase::from_entries(vault.entries.clone());
    std::fs::create_dir_all(data_dir)
        .map_err(|error| format!("could not create '{}': {error}", data_dir.display()))?;
    let index_path = data_dir.join("index.sqlite");
    knowledge::build_index(&index_path, &vault.entries).map_err(|error| error.to_string())?;
    std::fs::write(data_dir.join("entries.tsv"), kb.export_tsv()).map_err(|error| {
        format!(
            "could not write '{}': {error}",
            data_dir.join("entries.tsv").display()
        )
    })?;
    println!(
        "Built data/index.sqlite (FTS5) for {} entries",
        vault.entries.len()
    );
    println!("Wrote data/entries.tsv (generated export)");
    Ok(())
}

fn command_knowledge_open(mode: &KnowledgeMode, args: &[String]) -> Result<(), String> {
    let Some(id) = args.first() else {
        return Err("usage: realwor knowledge open <entry-id>".to_string());
    };
    if id == "--help" || id == "-h" {
        print!("{KNOWLEDGE_HELP}");
        return Ok(());
    }
    let KnowledgeMode::Vault { vault_dir, .. } = mode else {
        return Err("knowledge open requires a vault-backed store".to_string());
    };
    let vault = knowledge::load_vault(vault_dir).map_err(|error| error.to_string())?;
    let entry = vault
        .get(id)
        .ok_or_else(|| format!("knowledge entry '{id}' not found"))?;
    let path = vault.entry_path(entry);
    println!("{}", path.display().to_string().replace('\\', "/"));
    Ok(())
}

fn format_knowledge_entry(entry: &knowledge::Entry) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{} / {}", entry.title_th, entry.title_en);
    let _ = writeln!(out, "id         : {}", entry.id);
    let _ = writeln!(out, "category   : {}", entry.category);
    let _ = writeln!(out, "domain     : {}", entry.domain);
    let _ = writeln!(out, "entry_type : {}", entry.entry_type);
    let _ = writeln!(out, "epistemic  : {}", entry.epistemic);
    let _ = writeln!(out, "confidence : {}", entry.confidence);
    let _ = writeln!(out, "reviewed   : {}", entry.last_reviewed);
    let _ = writeln!(out, "version    : {}", entry.version);
    if !entry.aliases.is_empty() {
        let _ = writeln!(out, "aliases    : {}", entry.aliases.join(", "));
    }
    if !entry.tags.is_empty() {
        let _ = writeln!(out, "tags       : {}", entry.tags.join(", "));
    }
    if !entry.related_ids.is_empty() {
        let _ = writeln!(out, "related    : {}", entry.related_ids.join(", "));
    }
    if !entry.contradicts.is_empty() {
        let _ = writeln!(out, "contradicts: {}", entry.contradicts.join(", "));
    }
    let _ = writeln!(out, "summary    : {}", entry.summary_th);
    let _ = writeln!(out, "             {}", entry.summary_en);
    let _ = writeln!(out, "body       : {}", entry.body_th);
    let _ = writeln!(out, "             {}", entry.body_en);
    let _ = writeln!(out, "source     : {}", entry.source);
    out
}

fn format_quick_report(
    input: &QuickInput,
    birth: Moment,
    bazi: &BaziChart,
    western: &WesternChart,
    vedic: &VedicChart,
    hd: &HumanDesignChart,
    reading: &Reading,
    now: Moment,
) -> String {
    let line = "═".repeat(78);
    let now_local = Moment::from_jd(now.jd_ut(), input.place.utc_offset_minutes);
    let gender = match input.gender {
        Some(Gender::Male) => "ชาย",
        Some(Gender::Female) => "หญิง",
        None => "ไม่ได้ระบุ (BaZi luck cycle อาจไม่ถูกคำนวณ)",
    };
    let mut out = String::new();
    let _ = writeln!(out, "{line}");
    let _ = writeln!(
        out,
        " REALWOR — รายงานดวงชะตาครบ 4 ศาสตร์ (คำนวณเต็ม + ตีความ)"
    );
    let _ = writeln!(out, "{line}");
    let _ = writeln!(out, "เกิด        : {}", format_thai_datetime(&birth));
    let _ = writeln!(out, "สถานที่     : {}", input.place.label());
    let _ = writeln!(
        out,
        "พิกัด       : {} (จากฐานข้อมูลสถานที่ โดยประมาณ)",
        format_coordinates(input.place.latitude, input.place.longitude)
    );
    let _ = writeln!(out, "เพศ        : {gender}");
    let _ = writeln!(
        out,
        "ระบบ       : BaZi (solar terms) · Vedic Lahiri (whole-sign) · Western Placidus · Human Design"
    );
    let _ = writeln!(
        out,
        "เวลาอ้างอิง : {} (ใช้กับรอบ BaZi/Vedic/HD ปัจจุบัน)",
        format_thai_datetime(&now_local)
    );
    let _ = writeln!(
        out,
        "หมายเหตุ    : ไม่ได้ปรับ DST; เวลาเกิดต้องแม่นยำ (ลัคนา/เรือน/HD เปลี่ยนได้ถ้าเวลาคลาด)"
    );

    let _ = writeln!(out, "\n[วิธีอ่านรายงานนี้]");
    for line in quick_glossary() {
        let _ = writeln!(out, "  • {line}");
    }

    let _ = writeln!(out, "\n{line}");
    let _ = writeln!(out, "ภาคที่ 1 — คำตีความ (อ่านง่าย)");
    let _ = writeln!(out, "{line}");
    out.push_str(&reading.render());

    let _ = writeln!(out, "\n{line}");
    let _ = writeln!(out, "ภาคที่ 2 — ผลคำนวณเต็ม (ดิบจากเอนจิน)");
    let _ = writeln!(out, "{line}");

    let _ = writeln!(out, "\n──── BaZi — ผลคำนวณ ────");
    out.push_str(&strip_engine_footer(&format_bazi(
        bazi,
        input.gender,
        &[],
        None,
    )));
    let _ = writeln!(
        out,
        "\n──── Vedic — ผลคำนวณ (รวม Shodashavarga และ Antardasha ทั้งหมด) ────"
    );
    out.push_str(&strip_engine_footer(&format_vedic(vedic, true, true)));
    let _ = writeln!(out, "\n──── Western — ผลคำนวณ ────");
    out.push_str(&strip_engine_footer(&format_western(western)));
    let _ = writeln!(out, "\n──── Human Design — ผลคำนวณ ────");
    out.push_str(&strip_engine_footer(&format_humandesign(hd)));
    let _ = writeln!(out, "\n— จบรายงาน —");
    out
}

// ---------------------------------------------------------------------------
// Western transits

#[derive(Default)]
struct TransitCmdArgs {
    at: Option<String>,
    tz: Option<String>,
    natal_at: Option<String>,
    natal_tz: Option<String>,
    lat: Option<String>,
    lon: Option<String>,
    houses: Option<String>,
    interpret: bool,
    help: bool,
}

fn parse_transit_cmd_args(args: &[String]) -> Result<TransitCmdArgs, String> {
    let mut out = TransitCmdArgs::default();
    let mut i = 0usize;
    while i < args.len() {
        let arg = &args[i];
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) if name.starts_with('-') => (name, Some(value.to_string())),
            _ => (arg.as_str(), None),
        };
        match name {
            "--at" => out.at = Some(option_value(args, &mut i, inline, "--at")?),
            "--tz" => out.tz = Some(option_value(args, &mut i, inline, "--tz")?),
            "--natal-at" => out.natal_at = Some(option_value(args, &mut i, inline, "--natal-at")?),
            "--natal-tz" => out.natal_tz = Some(option_value(args, &mut i, inline, "--natal-tz")?),
            "--lat" => out.lat = Some(option_value(args, &mut i, inline, "--lat")?),
            "--lon" => out.lon = Some(option_value(args, &mut i, inline, "--lon")?),
            "--houses" => out.houses = Some(option_value(args, &mut i, inline, "--houses")?),
            "--interpret" | "-i" => {
                if inline.is_some() {
                    return Err(format!("option {name} does not take a value"));
                }
                out.interpret = true;
            }
            "--help" | "-h" => out.help = true,
            _ if name.starts_with('-') => return Err(format!("unknown option '{arg}'")),
            _ => return Err(format!("unexpected argument '{arg}'")),
        }
        i += 1;
    }
    Ok(out)
}

fn command_transits(args: &[String]) -> Result<(), String> {
    let parsed = parse_transit_cmd_args(args)?;
    if parsed.help {
        print!("{TRANSITS_HELP}");
        return Ok(());
    }
    let transit_moment = moment_from_parts(parsed.at.as_deref(), parsed.tz.as_deref(), "--at")?;
    let natal_moment = moment_from_parts(
        parsed.natal_at.as_deref(),
        parsed.natal_tz.as_deref(),
        "--natal-at",
    )?;
    let lat_raw = parsed
        .lat
        .as_deref()
        .ok_or_else(|| "--lat is required for the natal chart".to_string())?;
    let lon_raw = parsed
        .lon
        .as_deref()
        .ok_or_else(|| "--lon is required for the natal chart".to_string())?;
    let latitude = parse_coordinate(lat_raw, CoordKind::Latitude)?;
    let longitude = parse_coordinate(lon_raw, CoordKind::Longitude)?;
    let house_system = match &parsed.houses {
        Some(raw) => raw.parse::<HouseSystem>().map_err(|e| e.to_string())?,
        None => HouseSystem::Placidus,
    };
    let natal = compute_western(natal_moment, latitude, longitude, house_system)
        .map_err(|e| e.to_string())?;
    let transit = compute_transits(&natal, transit_moment).map_err(|e| e.to_string())?;
    let mut output = format_transits(&natal, &transit);
    if parsed.interpret {
        output.push('\n');
        output.push_str(&interpret_transits(&natal, &transit).render());
    }
    print!("{output}");
    Ok(())
}

fn format_transits(natal: &WesternChart, transit: &TransitChart) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Transit Chart (geocentric, aspects to natal)");
    let _ = writeln!(out, "Natal time   : {}", format_header_time(&natal.moment));
    let _ = writeln!(
        out,
        "Natal place  : {}",
        format_coordinates(natal.latitude, natal.longitude_east)
    );
    let _ = writeln!(out, "Natal houses : {}", natal.house_system);
    let _ = writeln!(
        out,
        "Transit time : {}",
        format_header_time(&transit.moment)
    );
    let _ = writeln!(out, "\nTransiting positions");
    let _ = writeln!(out, "  {:<11} {:<24} {}", "Body", "Position", "Motion");
    for position in &transit.positions {
        let _ = writeln!(
            out,
            "  {:<11} {:<24} {} ({:+.3}°/day)",
            position.body.name(),
            format_zodiac_longitude(position.longitude),
            if position.retrograde {
                "retrograde"
            } else {
                "direct"
            },
            position.speed
        );
    }
    let _ = writeln!(out, "\nAspects to natal (sorted by orb)");
    if transit.aspects.is_empty() {
        let _ = writeln!(out, "  (none within transit orb)");
    } else {
        for aspect in &transit.aspects {
            let _ = writeln!(out, "  {}", aspect.describe());
        }
    }
    if !transit.notes.is_empty() {
        let _ = writeln!(out, "\nNotes");
        for note in &transit.notes {
            let _ = writeln!(out, "  · {note}");
        }
    }
    let _ = writeln!(out, "\n{FOOTER}");
    out
}

// ---------------------------------------------------------------------------
// Western synastry

#[derive(Default)]
struct SynastryCmdArgs {
    at: Option<String>,
    tz: Option<String>,
    lat: Option<String>,
    lon: Option<String>,
    other_at: Option<String>,
    other_tz: Option<String>,
    other_lat: Option<String>,
    other_lon: Option<String>,
    houses: Option<String>,
    interpret: bool,
    help: bool,
}

fn parse_synastry_cmd_args(args: &[String]) -> Result<SynastryCmdArgs, String> {
    let mut out = SynastryCmdArgs::default();
    let mut i = 0usize;
    while i < args.len() {
        let arg = &args[i];
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) if name.starts_with('-') => (name, Some(value.to_string())),
            _ => (arg.as_str(), None),
        };
        match name {
            "--at" => out.at = Some(option_value(args, &mut i, inline, "--at")?),
            "--tz" => out.tz = Some(option_value(args, &mut i, inline, "--tz")?),
            "--lat" => out.lat = Some(option_value(args, &mut i, inline, "--lat")?),
            "--lon" => out.lon = Some(option_value(args, &mut i, inline, "--lon")?),
            "--other-at" => out.other_at = Some(option_value(args, &mut i, inline, "--other-at")?),
            "--other-tz" => out.other_tz = Some(option_value(args, &mut i, inline, "--other-tz")?),
            "--other-lat" => {
                out.other_lat = Some(option_value(args, &mut i, inline, "--other-lat")?)
            }
            "--other-lon" => {
                out.other_lon = Some(option_value(args, &mut i, inline, "--other-lon")?)
            }
            "--houses" => out.houses = Some(option_value(args, &mut i, inline, "--houses")?),
            "--interpret" | "-i" => {
                if inline.is_some() {
                    return Err(format!("option {name} does not take a value"));
                }
                out.interpret = true;
            }
            "--help" | "-h" => out.help = true,
            _ if name.starts_with('-') => return Err(format!("unknown option '{arg}'")),
            _ => return Err(format!("unexpected argument '{arg}'")),
        }
        i += 1;
    }
    Ok(out)
}

fn command_synastry(args: &[String]) -> Result<(), String> {
    let parsed = parse_synastry_cmd_args(args)?;
    if parsed.help {
        print!("{SYNASTRY_HELP}");
        return Ok(());
    }
    let moment_a = moment_from_parts(parsed.at.as_deref(), parsed.tz.as_deref(), "--at")?;
    let moment_b = moment_from_parts(
        parsed.other_at.as_deref(),
        parsed.other_tz.as_deref(),
        "--other-at",
    )?;
    let lat_a = parsed
        .lat
        .as_deref()
        .ok_or_else(|| "--lat is required for chart A".to_string())?;
    let lon_a = parsed
        .lon
        .as_deref()
        .ok_or_else(|| "--lon is required for chart A".to_string())?;
    let lat_b = parsed
        .other_lat
        .as_deref()
        .ok_or_else(|| "--other-lat is required for chart B".to_string())?;
    let lon_b = parsed
        .other_lon
        .as_deref()
        .ok_or_else(|| "--other-lon is required for chart B".to_string())?;
    let latitude_a = parse_coordinate(lat_a, CoordKind::Latitude)?;
    let longitude_a = parse_coordinate(lon_a, CoordKind::Longitude)?;
    let latitude_b = parse_coordinate(lat_b, CoordKind::Latitude)?;
    let longitude_b = parse_coordinate(lon_b, CoordKind::Longitude)?;
    let house_system = match &parsed.houses {
        Some(raw) => raw.parse::<HouseSystem>().map_err(|e| e.to_string())?,
        None => HouseSystem::Placidus,
    };
    let chart_a = compute_western(moment_a, latitude_a, longitude_a, house_system)
        .map_err(|e| e.to_string())?;
    let chart_b = compute_western(moment_b, latitude_b, longitude_b, house_system)
        .map_err(|e| e.to_string())?;
    let synastry = compute_synastry(&chart_a, &chart_b);
    let mut output = format_synastry(&chart_a, &chart_b, &synastry);
    if parsed.interpret {
        output.push('\n');
        output.push_str(&interpret_synastry(&chart_a, &chart_b, &synastry).render());
    }
    print!("{output}");
    Ok(())
}

fn big_three_line(chart: &WesternChart) -> String {
    let sun = chart
        .planet(Body::Sun)
        .map(|p| format_zodiac_longitude(p.longitude))
        .unwrap_or_else(|| "-".into());
    let moon = chart
        .planet(Body::Moon)
        .map(|p| format_zodiac_longitude(p.longitude))
        .unwrap_or_else(|| "-".into());
    format!(
        "Sun {}, Moon {}, Ascendant {}",
        sun,
        moon,
        format_zodiac_longitude(chart.ascendant)
    )
}

fn format_synastry(a: &WesternChart, b: &WesternChart, synastry: &Synastry) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Synastry (Western tropical cross-aspects)");
    let _ = writeln!(
        out,
        "Chart A : {} | {} | {}",
        format_header_time(&a.moment),
        format_coordinates(a.latitude, a.longitude_east),
        a.house_system
    );
    let _ = writeln!(out, "          {}", big_three_line(a));
    let _ = writeln!(
        out,
        "Chart B : {} | {} | {}",
        format_header_time(&b.moment),
        format_coordinates(b.latitude, b.longitude_east),
        b.house_system
    );
    let _ = writeln!(out, "          {}", big_three_line(b));
    let _ = writeln!(
        out,
        "\nCross-aspects (A's planet → B's planet), sorted by orb"
    );
    if synastry.aspects.is_empty() {
        let _ = writeln!(out, "  (none within orb)");
    } else {
        for aspect in &synastry.aspects {
            let _ = writeln!(out, "  {}", aspect.describe());
        }
    }
    if !synastry.notes.is_empty() {
        let _ = writeln!(out, "\nNotes");
        for note in &synastry.notes {
            let _ = writeln!(out, "  · {note}");
        }
    }
    let _ = writeln!(out, "\n{FOOTER}");
    out
}

// ---------------------------------------------------------------------------
// Human Design composite and transit overlay

#[derive(Default)]
struct HdCompositeCmdArgs {
    at: Option<String>,
    tz: Option<String>,
    other_at: Option<String>,
    other_tz: Option<String>,
    interpret: bool,
    help: bool,
}

fn parse_hd_composite_args(args: &[String]) -> Result<HdCompositeCmdArgs, String> {
    let mut out = HdCompositeCmdArgs::default();
    let mut i = 0usize;
    while i < args.len() {
        let arg = &args[i];
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) if name.starts_with('-') => (name, Some(value.to_string())),
            _ => (arg.as_str(), None),
        };
        match name {
            "--at" => out.at = Some(option_value(args, &mut i, inline, "--at")?),
            "--tz" => out.tz = Some(option_value(args, &mut i, inline, "--tz")?),
            "--other-at" => out.other_at = Some(option_value(args, &mut i, inline, "--other-at")?),
            "--other-tz" => out.other_tz = Some(option_value(args, &mut i, inline, "--other-tz")?),
            "--interpret" | "-i" => {
                if inline.is_some() {
                    return Err(format!("option {name} does not take a value"));
                }
                out.interpret = true;
            }
            "--help" | "-h" => out.help = true,
            _ if name.starts_with('-') => return Err(format!("unknown option '{arg}'")),
            _ => return Err(format!("unexpected argument '{arg}'")),
        }
        i += 1;
    }
    Ok(out)
}

fn command_hdcomposite(args: &[String]) -> Result<(), String> {
    let parsed = parse_hd_composite_args(args)?;
    if parsed.help {
        print!("{HD_COMPOSITE_HELP}");
        return Ok(());
    }
    let moment_a = moment_from_parts(parsed.at.as_deref(), parsed.tz.as_deref(), "--at")?;
    let moment_b = moment_from_parts(
        parsed.other_at.as_deref(),
        parsed.other_tz.as_deref(),
        "--other-at",
    )?;
    let chart_a = compute_human_design(moment_a).map_err(|e| e.to_string())?;
    let chart_b = compute_human_design(moment_b).map_err(|e| e.to_string())?;
    let composite = compute_composite(&chart_a, &chart_b);
    let mut output = format_hdcomposite(&chart_a, &chart_b, &composite);
    if parsed.interpret {
        output.push('\n');
        output.push_str(&interpret_hd_composite(&chart_a, &chart_b, &composite).render());
    }
    print!("{output}");
    Ok(())
}

fn format_hdcomposite(
    a: &HumanDesignChart,
    b: &HumanDesignChart,
    composite: &HdCompositeChart,
) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Human Design Composite Chart (structural)");
    let _ = writeln!(
        out,
        "Person A            : {}",
        format_header_time(&a.moment)
    );
    let _ = writeln!(
        out,
        "Person B            : {}",
        format_header_time(&b.moment)
    );
    let _ = writeln!(
        out,
        "A natal type/profile: {} {}/{}",
        a.hd_type.name(),
        a.profile.0,
        a.profile.1
    );
    let _ = writeln!(
        out,
        "B natal type/profile: {} {}/{}",
        b.hd_type.name(),
        b.profile.0,
        b.profile.1
    );
    let _ = writeln!(out, "Combined type       : {}", composite.hd_type.name());
    let _ = writeln!(
        out,
        "Combined authority  : {} — {}",
        composite.authority.name(),
        composite.authority.description()
    );
    let _ = writeln!(out, "Combined definition : {}", composite.definition.name());
    let defined = if composite.defined_centers.is_empty() {
        "none".to_string()
    } else {
        composite
            .defined_centers
            .iter()
            .map(|c| c.name())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let open = if composite.open_centers.is_empty() {
        "none".to_string()
    } else {
        composite
            .open_centers
            .iter()
            .map(|c| c.name())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let _ = writeln!(
        out,
        "\nCombined centers ({} defined, {} open)",
        composite.defined_centers.len(),
        composite.open_centers.len()
    );
    let _ = writeln!(out, "  Defined: {defined}");
    let _ = writeln!(out, "  Open   : {open}");
    let _ = writeln!(out, "\nCombined channels");
    if composite.channels.is_empty() {
        let _ = writeln!(out, "  (none)");
    } else {
        for channel in &composite.channels {
            let _ = writeln!(out, "  {channel}");
        }
    }
    let gates = composite
        .active_gates
        .iter()
        .map(|g| g.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let _ = writeln!(
        out,
        "\nActive gates ({}): {gates}",
        composite.active_gates.len()
    );
    if !composite.notes.is_empty() {
        let _ = writeln!(out, "\nNotes");
        for note in &composite.notes {
            let _ = writeln!(out, "  · {note}");
        }
    }
    let _ = writeln!(out, "\n{FOOTER}");
    out
}

#[derive(Default)]
struct HdTransitCmdArgs {
    at: Option<String>,
    tz: Option<String>,
    transit_at: Option<String>,
    transit_tz: Option<String>,
    interpret: bool,
    help: bool,
}

fn parse_hd_transit_args(args: &[String]) -> Result<HdTransitCmdArgs, String> {
    let mut out = HdTransitCmdArgs::default();
    let mut i = 0usize;
    while i < args.len() {
        let arg = &args[i];
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) if name.starts_with('-') => (name, Some(value.to_string())),
            _ => (arg.as_str(), None),
        };
        match name {
            "--at" => out.at = Some(option_value(args, &mut i, inline, "--at")?),
            "--tz" => out.tz = Some(option_value(args, &mut i, inline, "--tz")?),
            "--transit-at" => {
                out.transit_at = Some(option_value(args, &mut i, inline, "--transit-at")?)
            }
            "--transit-tz" => {
                out.transit_tz = Some(option_value(args, &mut i, inline, "--transit-tz")?)
            }
            "--interpret" | "-i" => {
                if inline.is_some() {
                    return Err(format!("option {name} does not take a value"));
                }
                out.interpret = true;
            }
            "--help" | "-h" => out.help = true,
            _ if name.starts_with('-') => return Err(format!("unknown option '{arg}'")),
            _ => return Err(format!("unexpected argument '{arg}'")),
        }
        i += 1;
    }
    Ok(out)
}

fn command_hdtransit(args: &[String]) -> Result<(), String> {
    let parsed = parse_hd_transit_args(args)?;
    if parsed.help {
        print!("{HD_TRANSIT_HELP}");
        return Ok(());
    }
    let natal_moment = moment_from_parts(parsed.at.as_deref(), parsed.tz.as_deref(), "--at")?;
    let transit_moment = moment_from_parts(
        parsed.transit_at.as_deref(),
        parsed.transit_tz.as_deref(),
        "--transit-at",
    )?;
    let natal = compute_human_design(natal_moment).map_err(|e| e.to_string())?;
    let overlay = compute_transit_overlay(&natal, transit_moment);
    let mut output = format_hdtransit(&natal, &overlay);
    if parsed.interpret {
        output.push('\n');
        output.push_str(&interpret_hd_transit(&natal, &overlay).render());
    }
    print!("{output}");
    Ok(())
}

fn format_hdtransit(natal: &HumanDesignChart, overlay: &HdTransitChart) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Human Design Transit Overlay");
    let _ = writeln!(
        out,
        "Natal            : {}",
        format_header_time(&natal.moment)
    );
    let _ = writeln!(
        out,
        "Natal type       : {} | profile {}/{} | {}",
        natal.hd_type.name(),
        natal.profile.0,
        natal.profile.1,
        natal.authority.name()
    );
    let _ = writeln!(
        out,
        "Transit moment   : {}",
        format_header_time(&overlay.moment)
    );
    let _ = writeln!(out, "\nTransiting activations (gate.line.color.tone.base)");
    for activation in &overlay.activations {
        let _ = writeln!(
            out,
            "  {:<12} {} (gate {})",
            activation.body.name(),
            activation.position.full(),
            activation.position.gate
        );
    }
    let _ = writeln!(
        out,
        "\nNew channels completed by the transit ({})",
        overlay.new_channels.len()
    );
    if overlay.new_channels.is_empty() {
        let _ = writeln!(out, "  (none)");
    } else {
        for channel in &overlay.new_channels {
            let _ = writeln!(out, "  {channel}");
        }
    }
    let defined = |centers: &[astro::human_design::Center]| {
        if centers.is_empty() {
            "none".to_string()
        } else {
            centers
                .iter()
                .map(|c| c.name())
                .collect::<Vec<_>>()
                .join(", ")
        }
    };
    let _ = writeln!(out, "\nCombined graph with transit");
    let _ = writeln!(
        out,
        "  Combined defined centers ({}): {}",
        overlay.combined_defined_centers.len(),
        defined(&overlay.combined_defined_centers)
    );
    let _ = writeln!(
        out,
        "  Combined open centers ({}): {}",
        overlay.combined_open_centers.len(),
        defined(&overlay.combined_open_centers)
    );
    let _ = writeln!(
        out,
        "  Combined type       : {}",
        overlay.combined_type.name()
    );
    let _ = writeln!(
        out,
        "  Combined authority  : {} — {}",
        overlay.combined_authority.name(),
        overlay.combined_authority.description()
    );
    let _ = writeln!(
        out,
        "  Combined definition : {}",
        overlay.combined_definition.name()
    );
    let _ = writeln!(
        out,
        "  Centers defined only with transit ({}): {}",
        overlay.transit_defined_centers.len(),
        defined(&overlay.transit_defined_centers)
    );
    if !overlay.notes.is_empty() {
        let _ = writeln!(out, "\nNotes");
        for note in &overlay.notes {
            let _ = writeln!(out, "  · {note}");
        }
    }
    let _ = writeln!(out, "\n{FOOTER}");
    out
}

// ---------------------------------------------------------------------------
// Help texts

const HELP: &str = r#"realwor — astrology charts + a WolframAlpha-style calculator

USAGE
  realwor <command> [options]

COMMANDS
  calc [query...]        Evaluate a query; with no query starts an interactive REPL
  bazi [options]         Chinese Four Pillars (BaZi)
  western [options]      Western tropical astrology
  transits [options]     Transiting planets and aspects to a natal Western chart
  synastry [options]     Cross-aspects between two Western charts
  vedic [options]        Indian sidereal astrology (Jyotish)
  humandesign [options]  Human Design bodygraph (alias: hd)
  hdcomposite [options]  Structural Human Design composite of two charts
  hdtransit [options]    Human Design transit overlay on a natal chart
  reading [options]      Rule-based interpretation across all four systems + synthesis
  quick                  One-line full report: date, time, place, gender (aliases: report, doc)
  places                 List built-in places for the quick report (alias: cities)
  knowledge [options]    Search and manage the offline knowledge base (alias: kb)
  help                   Show this help
  version                Show the version

QUICK REPORT (ONE LINE)
  realwor 08/08/1992 16.49 Yala ชาย
  realwor quick 08/08/1992 16.49 Yala ชาย
  realwor 08/08/1992 16:49 "Chiang Mai" หญิง
  realwor 1992-08-08 16.49 Yala male
  -- Date: DD/MM/YYYY or YYYY-MM-DD (Buddhist year such as 2535 is accepted)
  -- Time: 16.49, 16:49 or 1649 (24-hour clock)
  -- Place: a Thai province or a built-in city; see 'realwor places'
  -- Gender: ชาย/หญิง (or male/female/m/f); optional, but needed for BaZi luck cycles
  -- Output: Thai-readable interpretation + synthesis + full calculation appendix

COMMON CHART OPTIONS
  --at <datetime>   Event time, e.g. "1990-05-15 14:30" or "1990-05-15T14:30:00+07:00"
  --tz <offset>     Fixed UTC offset when --at has none: +07:00, -05:30, Z (default: UTC)
  --lat <deg>       Latitude, e.g. 13.75 or 13.75N (south negative or S)
  --lon <deg>       Longitude, east-positive, e.g. 100.5 or 100.5E (west negative or W)

BAZI
  realwor bazi --at "1990-05-15 14:30" --tz +07:00 --gender male
  Options: --gender male|female  --lon <deg>  --true-solar-time  --zi-next-day
           --annual <years> (e.g. 2026 or 2026-2028)  --monthly <Li Chun year>
  --lon is required when --true-solar-time is used.

WESTERN
  realwor western --at "1990-05-15 14:30" --tz +07:00 --lat 13.75N --lon 100.5E --houses placidus
  --houses: placidus (default), porphyry, equal, whole-sign

VEDIC
  realwor vedic --at "1990-05-15 14:30" --tz +07:00 --lat 13.75N --lon 100.5E
  Options: --ayanamsa lahiri|kp|raman  --vargas  --antar

HUMAN DESIGN
  realwor humandesign --at "1990-05-15 14:30" --tz +07:00
  realwor hdcomposite --at "<A>" --tz <offset> --other-at "<B>" --other-tz <offset>
  realwor hdtransit --at "<birth>" --tz <offset> --transit-at "<moment>" --transit-tz <offset>
  realwor reading --at "1990-05-15 14:30" --tz +07:00 --lat 13.75N --lon 100.5E --gender male

INTERPRETATION
  Add --interpret (or -i) to bazi, western, vedic, humandesign, transits, synastry,
  hdcomposite or hdtransit to append the built-in rule-based interpretation.
  bazi, vedic, humandesign and reading accept --now <datetime> for the timing reference
  (default: current system time). --now requires --interpret on chart commands.

WESTERN TRANSITS / SYNASTRY
  realwor transits --at "<transit time>" --tz <offset> --natal-at "<birth>" --natal-tz <offset> --lat 13.75N --lon 100.5E
  realwor synastry --at "<A>" --tz <offset> --lat 13.75N --lon 100.5E --other-at "<B>" --other-tz <offset> --other-lat 13.75N --other-lon 100.5E

CALC EXAMPLES
  realwor calc "1/3 + 1/4"
  realwor calc "solve x^2 - 5x + 6 = 0"
  realwor calc "derivative of x^2 * sin(x)"
  realwor calc "integrate x^2 from 0 to 1"
  realwor calc "convert 10 km to miles"
  realwor calc "what is 15% of 250?"

Use 'realwor <command> --help' for command-specific details.
"#;

const CALC_HELP: &str = r#"realwor calc — WolframAlpha-style calculation engine

USAGE
  realwor calc "<query>"        Answer one query
  realwor calc                 Start an interactive REPL (exit / quit / Ctrl-D to leave)

EXAMPLES
  1/3 + 1/4                         exact fractions
  50%                                percent
  what is 15% of 250?                percentages in words
  increase 200 by 15%                relative change
  sin(pi/2)                          functions (radians)
  log(8, 2), sqrt(16), 5!            logarithms, roots, factorial
  solve x^2 - 5x + 6 = 0             polynomial equations (exact, complex, numeric)
  solve for y: 2y + 3 = 7            linear equations
  expand (x + 1)^3                   expand and collect
  simplify 2x + 3x                   simplify
  factor x^2 - 5x + 6                factor polynomials over the rationals
  factor 360                         prime factorization
  is 97 prime?                       primality, next prime, gcd, lcm, fibonacci
  derivative of x^2 * sin(x)         differentiation (d/dx is also accepted)
  second derivative of x^3           higher derivatives
  integral of x^2 dx                 indefinite integrals for common forms
  integrate x^2 from 0 to 1          definite integrals (symbolic + quadrature)
  convert 10 km to miles              units (or: 10 km to miles, how many km in 10 miles)
  mean of 1, 2, 3, 4                 statistics: mean, median, variance, standard deviation, sum

Notes:
  * Angles are radians unless you convert units (e.g. 180 deg to rad).
  * Equations are solved symbolically when polynomial; higher-degree roots use
    Durand–Kerner numerical root finding (complex roots included).
  * "solve" currently handles one variable; systems of equations are not supported.
"#;

const BAZI_HELP: &str = r#"realwor bazi — Chinese Four Pillars (BaZi)

USAGE
  realwor bazi --at "<datetime>" --tz <offset> [options]

OPTIONS
  --at <datetime>      Local civil time, e.g. "1990-05-15 14:30"
  --tz <offset>        UTC offset when --at has none (default UTC)
  --gender male|female Compute luck cycles (大运)
  --lon <deg>          East-positive longitude for true solar time
  --true-solar-time    Adjust day/hour pillars for longitude + equation of time
  --zi-next-day        Treat 23:00–23:59 as the start of the next day
  --annual <list>      Flow years (Li Chun years), e.g. 2026 or 2026-2028 or 2024,2026
  --monthly <year>     List the twelve monthly pillars of a Li Chun year
  --interpret | -i     Append the built-in rule-based BaZi interpretation
  --now <datetime>     Timing reference for the current luck cycle (default: now;
                       requires --interpret)

Year and month pillars switch at solar-term boundaries (Li Chun at 315° solar
longitude starts the year and the Yin month). Day pillar uses 2000-01-01 = 戊午.
Stem/branch interactions (合冲害破会) are listed for the four natal pillars and
for any requested annual pillar(s).
"#;

const WESTERN_HELP: &str = r#"realwor western — Western tropical astrology

USAGE
  realwor western --at "<datetime>" --tz <offset> --lat <deg> --lon <deg> [--houses <system>]

OPTIONS
  --at, --tz          Event time and UTC offset
  --lat <deg>         Latitude (e.g. 13.75N); south negative
  --lon <deg>         Longitude east-positive (e.g. 100.5E); west negative
  --houses <system>   placidus (default), porphyry, equal, whole-sign
  --interpret | -i    Append the built-in rule-based Western interpretation

Includes the ten planets, Mean North Node, Ascendant, Midheaven, house cusps,
major aspects (conjunction, sextile, square, trine, opposition, quincunx),
essential dignities, element/modality balance and the Moon phase. Placidus houses are undefined at
polar latitudes; use --houses equal or whole-sign there.
"#;

const VEDIC_HELP: &str = r#"realwor vedic — Indian sidereal astrology (Jyotish)

USAGE
  realwor vedic --at "<datetime>" --tz <offset> --lat <deg> --lon <deg>

OPTIONS
  --at, --tz          Event time and UTC offset
  --lat <deg>         Latitude (e.g. 13.75N); south negative
  --lon <deg>         Longitude east-positive (e.g. 100.5E); west negative
  --ayanamsa <name>   lahiri (default), kp (Krishnamurti) or raman
  --vargas            Print the Shodashavarga table (D1, D2, D3, D4, D7, D9, D10,
                      D11, D12, D16, D20, D24, D27, D30, D40, D45, D60)
  --antar             Print all nine antardashas inside every mahadasha
  --interpret | -i    Append the built-in rule-based Vedic interpretation
  --now <datetime>    Timing reference for the current dasha (default: now;
                      requires --interpret)

Uses a selectable ayanamsa, mean lunar nodes for Rahu/Ketu, whole-sign houses
from the Lagna, nakshatras and padas, navamsa (D9) plus the full Shodashavarga,
graha drishti, Panchang (tithi, vaara, nitya yoga, karana) and Vimshottari
mahadashas with antardashas.
"#;

const HD_HELP: &str = r#"realwor humandesign — Human Design bodygraph

USAGE
  realwor humandesign --at "<datetime>" --tz <offset>

OPTIONS
  --at, --tz          Birth time and UTC offset (location is not needed)
  --interpret | -i    Append the built-in rule-based Human Design interpretation
  --now <datetime>    Timing reference for the current profile phase (default: now;
                      requires --interpret)

Computes the Personality chart at birth and the Design chart at the moment the
Sun stood 88° of solar arc earlier, maps tropical longitudes to the Rave Mandala
(Gate 41 begins at 2° Aquarius), and derives centers, channels, type, strategy,
authority, profile, definition, signature/not-self theme and incarnation-cross
gates.
"#;

const TRANSITS_HELP: &str = r#"realwor transits — transiting planets to a natal Western chart

USAGE
  realwor transits --at "<transit time>" --tz <offset> \
    --natal-at "<birth time>" --natal-tz <offset> --lat <born lat> --lon <born lon> [--houses <system>]

OPTIONS
  --at, --tz            Transit moment and UTC offset
  --natal-at, --natal-tz Birth moment and UTC offset
  --lat, --lon          Natal latitude/longitude (used for natal angles and houses)
  --houses <system>     placidus (default), porphyry, equal, whole-sign
  --interpret | -i      Append the built-in rule-based transit interpretation

Lists geocentric transiting positions and their aspects to natal planets, the
Mean Node and the four angles, sorted by orb. Orbs: conjunction/opposition 3°,
square/trine 2.5°, sextile 2°, quincunx 1°. Applying/separating is estimated
from motion over 0.05 day.
"#;

const SYNASTRY_HELP: &str = r#"realwor synastry — cross-aspects between two Western charts

USAGE
  realwor synastry --at "<A>" --tz <offset> --lat <deg> --lon <deg> \
    --other-at "<B>" --other-tz <offset> --other-lat <deg> --other-lon <deg> [--houses <system>]

OPTIONS
  --at, --tz, --lat, --lon               Chart A birth data and place
  --other-at, --other-tz, --other-lat, --other-lon   Chart B birth data and place
  --houses <system>                      placidus (default), porphyry, equal, whole-sign
  --interpret | -i                       Append the built-in cross-aspect interpretation

Lists cross-aspects from A's planets to B's planets (direction preserved),
sorted by orb, using natal aspect orbs.
"#;

const HD_COMPOSITE_HELP: &str = r#"realwor hdcomposite — structural Human Design composite

USAGE
  realwor hdcomposite --at "<A>" --tz <offset> --other-at "<B>" --other-tz <offset>

OPTIONS
  --at, --tz            Chart A birth time and offset
  --other-at, --other-tz Chart B birth time and offset
  --interpret | -i      Append the built-in structural-composite interpretation

Combines the active gates of two birth charts, recomputes channels and centers,
and reports the combined type, authority, definition and active gates. This is a
structural composite; relationship mechanics such as electromagnetic or
companionship channels are not classified.
"#;

const HD_TRANSIT_HELP: &str = r#"realwor hdtransit — Human Design transit overlay

USAGE
  realwor hdtransit --at "<birth>" --tz <offset> --transit-at "<moment>" --transit-tz <offset>

OPTIONS
  --at, --tz            Natal birth time and offset
  --transit-at, --transit-tz  Transit moment and offset
  --interpret | -i      Append the built-in transit-overlay interpretation

Adds the thirteen transiting activations to the natal gate set and reports new
channels, centers defined only by transit, and the combined type/authority/
definition. The natal chart remains the baseline.
"#;

const READING_HELP: &str = r#"realwor reading — rule-based interpretation of all four systems

USAGE
  realwor reading --at "<birth>" --tz <offset> --lat <deg> --lon <deg> [options]

OPTIONS
  --at, --tz, --lat, --lon   Birth data and place (required)
  --gender male|female       Include the BaZi luck-cycle analysis
  --houses <system>          Western houses: placidus (default), porphyry, equal, whole-sign
  --ayanamsa <name>          lahiri (default), kp or raman
  --true-solar-time          Use longitude + equation of time for BaZi day/hour pillars
  --zi-next-day              Treat 23:00–23:59 as the next day
  --now <datetime>           Timing reference for current periods (default: current time)

Outputs BaZi, Vedic, Western and Human Design interpretations plus a cross-system
synthesis. All interpretations come from fixed rule tables in this program; no
external service or language model is called.
"#;

const QUICK_HELP: &str = r#"realwor quick — one-line full birth report

USAGE
  realwor 08/08/1992 16.49 Yala ชาย
  realwor quick 08/08/1992 16.49 Yala ชาย
  realwor 08/08/1992 16:49 "Chiang Mai" หญิง
  realwor 1992-08-08 1649 Yala male

DATE
  DD/MM/YYYY, D/M/YYYY or YYYY-MM-DD. Buddhist years above 2400 are converted
  (for example 08/08/2535 → 8 August 1992).

TIME
  24-hour time: 16.49, 16:49, 16:49:00 or 1649.

PLACE
  A built-in Thai province or selected city (case-insensitive, Thai or English).
  Run 'realwor places' for the complete list. The quick table has approximate
  provincial-capital coordinates and no DST; for other places or exact times use
  the full 'reading' command with --lat/--lon/--tz.

GENDER
  ชาย/ผู้ชาย/male/m/man or หญิง/ผู้หญิง/female/f/woman; optional. It is needed
  for the BaZi luck-cycle section. Gender may be placed before or after the place.

OUTPUT
  A Thai-readable interpretation and synthesis (Part 1) followed by the complete
  raw calculations for BaZi, Vedic (including Shodashavarga and all antardashas),
  Western and Human Design (Part 2).
"#;

const PLACES_HELP: &str = r#"realwor places — list built-in places for the quick report

USAGE
  realwor places

Shows the English name, Thai name, country, coordinates and fixed UTC offset for
all entries. Use these names in the one-line quick syntax:
  realwor 08/08/1992 16.49 Yala ชาย
"#;

const KNOWLEDGE_HELP: &str = r#"realwor knowledge — offline knowledge base and glossary

USAGE
  realwor knowledge <query...>                     BM25/FTS5 search (Thai bigrams + English tokens)
  realwor knowledge --list                         List every entry
  realwor knowledge --category <name>              List entries in one category
  realwor knowledge --domain <name>                Filter by second-brain domain
  realwor knowledge --entry-type <type>            Filter by entry type
  realwor knowledge --epistemic <layer>            List/filter empirical|formal|symbolic
  realwor knowledge --category <name> <query...>
  realwor knowledge --categories                   Show categories and entry counts
  realwor knowledge --id <entry-id>                Show one entry in full
  realwor knowledge build                          Build data/index.sqlite (FTS5) + generated entries.tsv
  realwor knowledge open <entry-id>                Print the vault .md path
  realwor knowledge history <entry-id>             Show the audit history of one entry
  realwor knowledge lint                           Report duplicates/contradictions/staleness/taxonomy
  realwor knowledge reconcile                      Rebuild events.jsonl from generated entries.tsv
  realwor knowledge export --format json|tsv --out <file>
  realwor knowledge import --format json --in <file> [--mode merge|replace] [--force]
  realwor knowledge --semantic <query...>          Falls back to BM25 until embeddings exist

OPTIONS
  --category <name>    vault category / topic folder
  --domain <name>      empirical-science, formal-science, computing, symbolic-systems,
                       cognitive-learning, meta-epistemology, humanities-history,
                       applied-tools, ai-operations
  --entry-type <type>  concept, method, system, history, claim, glossary,
                       reference, domain-overview
  --epistemic <layer>  empirical | formal | symbolic
  --limit <n>          Maximum search results to print (default: 10)
  --min-score <f>      Minimum BM25 score to print (default: 0.0)
  --data-dir <dir>     Vault root (with vault/ and data/) or legacy TSV data dir

Search reads the Markdown vault and the SQLite FTS5 index, then ranks candidates
with BM25F; Thai queries require bigram coverage. The index auto-rebuilds when
missing or stale. vault/ is the source of truth; data/entries.tsv is a generated
export and data/events.jsonl is an audit log only.

EXAMPLES
  realwor knowledge physics
  realwor knowledge "day master"
  realwor knowledge "ฟิสิกส์ควอนตัม"
  realwor knowledge --category ai transformer
  realwor knowledge --domain ai-operations
  realwor knowledge --entry-type domain-overview
  realwor knowledge --epistemic empirical energy
  realwor knowledge --limit 5 --min-score 0.3 time
  realwor knowledge --id physics-quantum-mechanics
  realwor knowledge build
  realwor knowledge open physics-quantum-mechanics
  realwor knowledge history physics-quantum-mechanics
  realwor knowledge lint
  realwor knowledge reconcile
  realwor knowledge export --format json --out kb.json
  realwor knowledge import --format json --in kb.json
"#;

#[cfg(test)]
mod quick_unit_tests {
    use super::*;

    #[test]
    fn quick_date_accepts_common_forms_and_buddhist_year() {
        assert!(looks_like_date("08/08/1992"));
        assert!(looks_like_date("1992-08-08"));
        assert!(!looks_like_date("help"));
        assert!(!looks_like_date("quick"));
        assert_eq!(parse_quick_date("08/08/1992").unwrap(), (1992, 8, 8));
        assert_eq!(parse_quick_date("8/8/1992").unwrap(), (1992, 8, 8));
        assert_eq!(parse_quick_date("1992-08-08").unwrap(), (1992, 8, 8));
        assert_eq!(parse_quick_date("08/08/2535").unwrap(), (1992, 8, 8));
        assert!(parse_quick_date("31/02/1992").is_err());
        assert!(parse_quick_date("08/08/1700").is_err());
    }

    #[test]
    fn quick_time_accepts_dot_colon_compact_and_thai_suffix() {
        assert_eq!(parse_quick_time("16.49").unwrap(), (16, 49, 0.0));
        assert_eq!(parse_quick_time("16:49").unwrap(), (16, 49, 0.0));
        assert_eq!(parse_quick_time("1649").unwrap(), (16, 49, 0.0));
        assert_eq!(parse_quick_time("16.49 น.").unwrap(), (16, 49, 0.0));
        assert_eq!(parse_quick_time("4.49").unwrap(), (4, 49, 0.0));
        assert_eq!(parse_quick_time("16:49:05").unwrap(), (16, 49, 5.0));
        assert!(parse_quick_time("24.00").is_err());
        assert!(parse_quick_time("16.60").is_err());
    }

    #[test]
    fn quick_gender_aliases() {
        assert_eq!(parse_quick_gender("ชาย"), Some(Some(Gender::Male)));
        assert_eq!(parse_quick_gender("male"), Some(Some(Gender::Male)));
        assert_eq!(parse_quick_gender("หญิง"), Some(Some(Gender::Female)));
        assert_eq!(parse_quick_gender("female"), Some(Some(Gender::Female)));
        assert_eq!(parse_quick_gender("unspecified"), Some(None));
        assert_eq!(parse_quick_gender("Yala"), None);
    }

    #[test]
    fn quick_input_matches_the_requested_one_line_form() {
        let args = vec![
            "08/08/1992".to_string(),
            "16.49".to_string(),
            "Yala".to_string(),
            "ชาย".to_string(),
        ];
        let input = parse_quick_input(&args).unwrap();
        assert_eq!(input.local.year, 1992);
        assert_eq!(input.local.month, 8);
        assert_eq!(input.local.day, 8);
        assert_eq!(input.local.hour, 16);
        assert_eq!(input.local.minute, 49);
        assert_eq!(input.place.name, "Yala");
        assert_eq!(input.place.utc_offset_minutes, 420);
        assert_eq!(input.gender, Some(Gender::Male));
    }

    #[test]
    fn quick_input_is_dynamic_for_other_dates_places_and_genders() {
        let args = vec![
            "1990-05-15".to_string(),
            "14:30".to_string(),
            "Chiang Mai หญิง".to_string(),
        ];
        let input = parse_quick_input(&args).unwrap();
        assert_eq!(input.local.year, 1990);
        assert_eq!(input.local.month, 5);
        assert_eq!(input.local.day, 15);
        assert_eq!(input.place.name, "Chiang Mai");
        assert_eq!(input.gender, Some(Gender::Female));

        let args = vec![
            "08/08/1992".to_string(),
            "16.49".to_string(),
            "male".to_string(),
            "Yala".to_string(),
        ];
        let input = parse_quick_input(&args).unwrap();
        assert_eq!(input.place.name, "Yala");
        assert_eq!(input.gender, Some(Gender::Male));
    }
}
