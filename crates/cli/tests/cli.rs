use std::io::Write;
use std::process::{Command, Output, Stdio};

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_realwor")
}

fn run(args: &[&str]) -> Output {
    Command::new(binary())
        .args(args)
        .output()
        .expect("failed to run realwor")
}

fn success(args: &[&str]) -> String {
    let output = run(args);
    assert!(
        output.status.success(),
        "command failed: {args:?}\nstderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn failure(args: &[&str]) -> String {
    let output = run(args);
    assert!(
        !output.status.success(),
        "command unexpectedly succeeded: {args:?}\nstdout: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn version_and_help() {
    let version = success(&["--version"]);
    assert!(version.starts_with("realwor "));
    let help = success(&["help"]);
    assert!(help.contains("COMMANDS"));
    assert!(help.contains("calculator"));
    assert!(help.contains("humandesign"));
}

#[test]
fn calc_single_query() {
    let out = success(&["calc", "what is 15% of 250?"]);
    assert!(out.contains("= 37.5"), "{out}");
    let out = success(&["calc", "solve x^2 - 5x + 6 = 0"]);
    assert!(out.contains("x = 2"), "{out}");
    assert!(out.contains("x = 3"), "{out}");
    let out = success(&["calc", "integrate x^2 from 0 to 1"]);
    assert!(out.contains("= 1/3"), "{out}");
    assert!(out.contains("≈ 0.333333333333"), "{out}");
    let out = success(&["calc", "convert 10 km to miles"]);
    assert!(out.contains("= 10 km = 6.213711922373 mi"), "{out}");
    let out = success(&["calc", "5!"]);
    assert!(out.contains("= 120"), "{out}");
}

#[test]
fn calc_repl_pipe() {
    let mut child = Command::new(binary())
        .arg("calc")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn repl");
    {
        let stdin = child.stdin.as_mut().expect("stdin");
        writeln!(stdin, "2 + 2").unwrap();
        writeln!(stdin, "derivative of x^3").unwrap();
        writeln!(stdin, "this is not valid (").unwrap();
        writeln!(stdin, "exit").unwrap();
    }
    let output = child.wait_with_output().expect("repl output");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success());
    assert!(stdout.contains("= 4"), "{stdout}");
    assert!(stdout.contains("= 3x^2"), "{stdout}");
    assert!(stdout.contains("error:"), "{stdout}");
}

#[test]
fn bazi_chart() {
    let out = success(&[
        "bazi",
        "--at",
        "2000-01-01 12:00",
        "--tz",
        "+00:00",
        "--gender",
        "male",
    ]);
    assert!(out.contains("BaZi — Four Pillars"), "{out}");
    assert!(out.contains("己卯"), "{out}");
    assert!(out.contains("丙子"), "{out}");
    assert!(out.contains("戊午"), "{out}");
    assert!(out.contains("Day master    : 戊 Wu (Yang, Earth)"), "{out}");
    assert!(out.contains("Luck cycles"), "{out}");
    assert!(out.contains("backward"), "{out}");
    assert!(out.contains("2008-"), "{out}");
}

#[test]
fn bazi_true_solar_time() {
    let out = success(&[
        "bazi",
        "--at",
        "2024-01-01 12:00",
        "--tz",
        "+07:00",
        "--lon",
        "100.5E",
        "--true-solar-time",
        "--gender",
        "female",
    ]);
    assert!(out.contains("True solar"), "{out}");
    assert!(out.contains("Luck cycles"), "{out}");
    // 2024-01-01 is still in the Gui Mao (2023) year: Yin year + female → forward.
    assert!(out.contains("Year  : 癸卯"), "{out}");
    assert!(out.contains("female, forward"), "{out}");
}

#[test]
fn western_chart() {
    let out = success(&[
        "western",
        "--at",
        "1990-05-15 14:30",
        "--tz",
        "+07:00",
        "--lat",
        "13.75N",
        "--lon",
        "100.5E",
        "--houses",
        "whole-sign",
    ]);
    assert!(out.contains("Western Tropical Chart"), "{out}");
    assert!(out.contains("Houses     : whole-sign"), "{out}");
    assert!(out.contains("Ascendant 25°49′ Virgo"), "{out}");
    assert!(out.contains("Moon phase : Waning Gibbous"), "{out}");
    assert!(out.contains("Planets"), "{out}");
    assert!(out.contains("Sun         24°13′ Taurus"), "{out}");
    assert!(out.contains("North Node"), "{out}");
    assert!(out.contains("Aspects"), "{out}");
    assert!(out.contains("Balance (10 planets)"), "{out}");
}

#[test]
fn vedic_chart() {
    let out = success(&[
        "vedic",
        "--at",
        "2024-01-01 12:00",
        "--tz",
        "+05:30",
        "--lat",
        "28.6139N",
        "--lon",
        "77.209E",
    ]);
    assert!(out.contains("Vedic Chart (Jyotish)"), "{out}");
    assert!(out.contains("Ayanamsa   : 24.192344°"), "{out}");
    assert!(out.contains("Lagna      :"), "{out}");
    assert!(out.contains("Panchang"), "{out}");
    assert!(out.contains("Tithi"), "{out}");
    assert!(out.contains("Grahas"), "{out}");
    assert!(out.contains("Sun      Dhanu 16°08′"), "{out}");
    assert!(out.contains("Vimshottari Dasha"), "{out}");
    assert!(out.contains("Birth lord: Venus"), "{out}");
    assert!(out.contains("Rahu"), "{out}");
    assert!(out.contains("Ketu"), "{out}");
}

#[test]
fn human_design_chart() {
    let out = success(&["humandesign", "--at", "1990-05-15 14:30", "--tz", "+07:00"]);
    assert!(out.contains("Human Design Chart"), "{out}");
    assert!(out.contains("Type       : Projector"), "{out}");
    assert!(
        out.contains("Authority  : Emotional (Solar Plexus)"),
        "{out}"
    );
    assert!(out.contains("Profile    : 6/2"), "{out}");
    assert!(out.contains("Definition : Split definition"), "{out}");
    assert!(
        out.contains("Left Angle Cross (gates 23/43 | 30/29)"),
        "{out}"
    );
    assert!(out.contains("24-61 (Ajna ↔ Head)"), "{out}");
    assert!(out.contains("23-43 (Throat ↔ Ajna)"), "{out}");
    assert!(
        out.contains("Sun          23.6 [C5 T2 B2]          30.2 [C6 T1 B1]"),
        "{out}"
    );
    assert!(out.contains("Active gates (19): 1, 7, 13"), "{out}");
}

#[test]
fn option_errors_are_reported_cleanly() {
    let err = failure(&["bazi"]);
    assert!(err.contains("--at is required"), "{err}");
    let err = failure(&[
        "bazi",
        "--at",
        "1990-05-15 14:30",
        "--tz",
        "+07:00",
        "--true-solar-time",
    ]);
    assert!(err.contains("--true-solar-time needs --lon"), "{err}");
    let err = failure(&[
        "western",
        "--at",
        "1990-05-15 14:30",
        "--tz",
        "+07:00",
        "--lat",
        "13.75N",
        "--lon",
        "100.5E",
        "--houses",
        "foo",
    ]);
    assert!(err.contains("unknown house system"), "{err}");
    let err = failure(&[
        "humandesign",
        "--at",
        "1990-05-15 14:30",
        "--tz",
        "+07:00",
        "--lat",
        "13.75N",
    ]);
    assert!(err.contains("only --at and --tz"), "{err}");
    let err = failure(&["frobnicate"]);
    assert!(err.contains("unknown command"), "{err}");
    let err = failure(&[
        "western",
        "--at",
        "1990-05-15 14:30",
        "--tz",
        "+07:00",
        "--lat",
        "95N",
        "--lon",
        "100.5E",
    ]);
    assert!(err.contains("out of range"), "{err}");
}

#[test]
fn bazi_annual_monthly_and_interactions() {
    let out = success(&[
        "bazi",
        "--at",
        "2000-01-01 12:00",
        "--tz",
        "+00:00",
        "--gender",
        "male",
        "--annual",
        "2024-2026",
        "--monthly",
        "2024",
    ]);
    assert!(
        out.contains("Stem & branch interactions (合冲害破会)"),
        "{out}"
    );
    assert!(out.contains("branch clash (六冲)"), "{out}");
    assert!(out.contains("destruction (六破)"), "{out}");
    // Wu earth does not form a stem clash with Ren water.
    assert!(!out.contains("壬–戊"), "{out}");
    assert!(out.contains("Annual pillars (流年)"), "{out}");
    assert!(out.contains("2024  甲辰 (Jia Chen)"), "{out}");
    assert!(out.contains("2026  丙午 (Bing Wu)"), "{out}");
    assert!(
        out.contains("Monthly pillars for Li Chun year 2024"),
        "{out}"
    );
    assert!(out.contains("Yin : 丙寅 (Bing Yin)"), "{out}");
    assert!(out.contains("Chou: 丁丑 (Ding Chou)"), "{out}");

    let out = success(&[
        "bazi",
        "--at",
        "1992-08-08 16:49",
        "--tz",
        "+07:00",
        "--lon",
        "101.2804E",
        "--gender",
        "male",
        "--annual",
        "2026",
    ]);
    assert!(
        out.contains("stem clash (天干相冲) [Year + Day]: 壬–丙"),
        "{out}"
    );
    assert!(!out.contains("壬–戊"), "{out}");
    assert!(
        out.contains("2026  丙午 (Bing Wu) | stem 比肩 (Friend)"),
        "{out}"
    );
}

#[test]
fn vedic_ayanamsa_vargas_and_antardashas() {
    let out = success(&[
        "vedic",
        "--at",
        "2024-01-01 12:00",
        "--tz",
        "+05:30",
        "--lat",
        "28.6139N",
        "--lon",
        "77.209E",
        "--ayanamsa",
        "kp",
        "--vargas",
        "--antar",
    ]);
    assert!(
        out.contains("Vedic Chart (Jyotish) — Krishnamurti (KP)"),
        "{out}"
    );
    assert!(out.contains("Graha Drishti (Vedic aspects)"), "{out}");
    assert!(
        out.contains("Shodashavarga (D1–D60 divisional charts)"),
        "{out}"
    );
    assert!(out.contains("D11"), "{out}");
    assert!(out.contains("D60"), "{out}");
    assert!(out.contains("Purva Phalguni"), "{out}");
    assert!(!out.contains("use --antar"), "{out}");
    // The first mahadasha (Venus) lists its antardashas, starting Venus–Venus.
    assert!(out.contains("1. Venus"), "{out}");
    assert!(out.contains("2. Sun"), "{out}");
    assert!(out.contains("0.66–1.66"), "{out}");
}

#[test]
fn western_porphyry_and_dignities() {
    let out = success(&[
        "western",
        "--at",
        "1992-08-08 16:49",
        "--tz",
        "+07:00",
        "--lat",
        "6.5411N",
        "--lon",
        "101.2804E",
        "--houses",
        "porphyry",
    ]);
    assert!(out.contains("Houses     : porphyry"), "{out}");
    assert!(out.contains("Essential dignity"), "{out}");
    assert!(out.contains("domicile (+5)"), "{out}");
    assert!(out.contains("fall (-4)"), "{out}");
    assert!(out.contains("detriment (-5)"), "{out}");
    assert!(out.contains("Ascendant 21°20′ Capricorn"), "{out}");
}

#[test]
fn transits_command() {
    let out = success(&[
        "transits",
        "--at",
        "2026-12-15 12:00",
        "--tz",
        "+07:00",
        "--natal-at",
        "1992-08-08 16:49",
        "--natal-tz",
        "+07:00",
        "--lat",
        "6.5411N",
        "--lon",
        "101.2804E",
    ]);
    assert!(
        out.contains("Transit Chart (geocentric, aspects to natal)"),
        "{out}"
    );
    assert!(out.contains("Transiting positions"), "{out}");
    assert!(out.contains("Aspects to natal"), "{out}");
    assert!(out.contains("Sun ☌ Moon (Conjunction)"), "{out}");
    assert!(out.contains("Saturn △ Mercury (Trine)"), "{out}");
    assert!(
        out.contains("separating") || out.contains("applying"),
        "{out}"
    );
    assert!(out.contains("Transit orbs"), "{out}");
}

#[test]
fn synastry_command() {
    let out = success(&[
        "synastry",
        "--at",
        "1992-08-08 16:49",
        "--tz",
        "+07:00",
        "--lat",
        "6.5411N",
        "--lon",
        "101.2804E",
        "--other-at",
        "1990-05-15 14:30",
        "--other-tz",
        "+07:00",
        "--other-lat",
        "13.75N",
        "--other-lon",
        "100.5E",
    ]);
    assert!(
        out.contains("Synastry (Western tropical cross-aspects)"),
        "{out}"
    );
    assert!(out.contains("Chart A :"), "{out}");
    assert!(out.contains("Chart B :"), "{out}");
    assert!(
        out.contains("Cross-aspects (A's planet → B's planet)"),
        "{out}"
    );
    assert!(out.contains("Sun □ Pluto (Square)"), "{out}");
    assert!(out.contains("same aspect orbs as the natal chart"), "{out}");
}

#[test]
fn human_design_composite_and_transit_commands() {
    let composite = success(&[
        "hdcomposite",
        "--at",
        "1992-08-08 16:49",
        "--tz",
        "+07:00",
        "--other-at",
        "1990-05-15 14:30",
        "--other-tz",
        "+07:00",
    ]);
    assert!(
        composite.contains("Human Design Composite Chart (structural)"),
        "{composite}"
    );
    assert!(
        composite.contains("Combined type       : Manifestor"),
        "{composite}"
    );
    assert!(composite.contains("Combined channels"), "{composite}");
    assert!(
        composite.contains("7-31 (G / Self ↔ Throat)"),
        "{composite}"
    );

    let transit = success(&[
        "hdtransit",
        "--at",
        "1992-08-08 16:49",
        "--tz",
        "+07:00",
        "--transit-at",
        "2026-12-15 12:00",
        "--transit-tz",
        "+07:00",
    ]);
    assert!(
        transit.contains("Human Design Transit Overlay"),
        "{transit}"
    );
    assert!(
        transit.contains("Transiting activations (gate.line.color.tone.base)"),
        "{transit}"
    );
    assert!(
        transit.contains("New channels completed by the transit (3)"),
        "{transit}"
    );
    assert!(transit.contains("10-20 (G / Self ↔ Throat)"), "{transit}");
    assert!(
        transit.contains("Combined type       : Manifesting Generator"),
        "{transit}"
    );
    assert!(
        transit.contains("Combined authority  : Sacral"),
        "{transit}"
    );
}

#[test]
fn new_commands_require_their_arguments() {
    let err = failure(&["transits", "--at", "2026-12-15 12:00", "--tz", "+07:00"]);
    assert!(err.contains("--natal-at is required"), "{err}");
    let err = failure(&[
        "synastry",
        "--at",
        "1992-08-08 16:49",
        "--tz",
        "+07:00",
        "--lat",
        "6.5N",
        "--lon",
        "101.2E",
    ]);
    assert!(err.contains("--other-at is required"), "{err}");
    let err = failure(&["hdcomposite", "--at", "1992-08-08 16:49", "--tz", "+07:00"]);
    assert!(err.contains("--other-at is required"), "{err}");
    let err = failure(&["hdtransit", "--at", "1992-08-08 16:49", "--tz", "+07:00"]);
    assert!(err.contains("--transit-at is required"), "{err}");
}

#[test]
fn chart_commands_append_interpretations() {
    let bazi = success(&[
        "bazi",
        "--at",
        "1992-08-08 16:49",
        "--tz",
        "+07:00",
        "--lon",
        "101.2804E",
        "--gender",
        "male",
        "--interpret",
        "--now",
        "2026-12-15 12:00 +07:00",
    ]);
    assert!(
        bazi.contains("BaZi (八字) — การตีความจากกฎในโปรแกรม"),
        "{bazi}"
    );
    assert!(bazi.contains("ธาตุที่ควรเสริม"), "{bazi}");
    assert!(bazi.contains("รอบปัจจุบัน"), "{bazi}");

    let western = success(&[
        "western",
        "--at",
        "1992-08-08 16:49",
        "--tz",
        "+07:00",
        "--lat",
        "6.5411N",
        "--lon",
        "101.2804E",
        "--interpret",
    ]);
    assert!(
        western.contains("Western Tropical Astrology — การตีความจากกฎในโปรแกรม"),
        "{western}"
    );
    assert!(western.contains("แกนสามเสา"), "{western}");
    assert!(western.contains("แรงส่งและแรงตึง"), "{western}");

    let vedic = success(&[
        "vedic",
        "--at",
        "1992-08-08 16:49",
        "--tz",
        "+07:00",
        "--lat",
        "6.5411N",
        "--lon",
        "101.2804E",
        "--interpret",
        "--now",
        "2026-12-15 12:00 +07:00",
    ]);
    assert!(
        vedic.contains("Vedic / Jyotish — การตีความจากกฎในโปรแกรม"),
        "{vedic}"
    );
    assert!(vedic.contains("ลัคนาราศีธนู"), "{vedic}");
    assert!(vedic.contains("Vipareeta Raja Yoga (Sarala)"), "{vedic}");
    assert!(vedic.contains("มหาทศาปัจจุบัน: Sun"), "{vedic}");
    assert!(vedic.contains("อันตรทศาปัจจุบัน: Saturn"), "{vedic}");

    let hd = success(&[
        "humandesign",
        "--at",
        "1992-08-08 16:49",
        "--tz",
        "+07:00",
        "--interpret",
        "--now",
        "2026-12-15 12:00 +07:00",
    ]);
    assert!(hd.contains("Human Design — การตีความจากกฎในโปรแกรม"), "{hd}");
    assert!(hd.contains("Projector"), "{hd}");
    assert!(hd.contains("The Alpha"), "{hd}");
    assert!(hd.contains("Sacral เปิด"), "{hd}");
}

#[test]
fn reading_command_covers_all_systems() {
    let out = success(&[
        "reading",
        "--at",
        "1992-08-08 16:49",
        "--tz",
        "+07:00",
        "--lat",
        "6.5411N",
        "--lon",
        "101.2804E",
        "--gender",
        "male",
        "--now",
        "2026-12-15 12:00 +07:00",
    ]);
    assert!(
        out.contains("Reading — rule-based interpretation of four systems"),
        "{out}"
    );
    assert!(out.contains("BaZi (八字) — การตีความ"), "{out}");
    assert!(out.contains("Vedic / Jyotish — การตีความ"), "{out}");
    assert!(
        out.contains("Western Tropical Astrology — การตีความ"),
        "{out}"
    );
    assert!(out.contains("Human Design — การตีความ"), "{out}");
    assert!(out.contains("สรุปรวมทุกศาสตร์ — การตีความ"), "{out}");
    assert!(out.contains("ข้อเสนอแนะรวม"), "{out}");
}

#[test]
fn relation_commands_append_interpretations() {
    let transits = success(&[
        "transits",
        "--at",
        "2026-12-15 12:00",
        "--tz",
        "+07:00",
        "--natal-at",
        "1992-08-08 16:49",
        "--natal-tz",
        "+07:00",
        "--lat",
        "6.5411N",
        "--lon",
        "101.2804E",
        "--interpret",
    ]);
    assert!(
        transits.contains("Western Transits — การตีความจากกฎในโปรแกรม"),
        "{transits}"
    );
    assert!(transits.contains("Transit aspects ที่สำคัญ"), "{transits}");

    let synastry = success(&[
        "synastry",
        "--at",
        "1992-08-08 16:49",
        "--tz",
        "+07:00",
        "--lat",
        "6.5411N",
        "--lon",
        "101.2804E",
        "--other-at",
        "1990-05-15 14:30",
        "--other-tz",
        "+07:00",
        "--other-lat",
        "13.75N",
        "--other-lon",
        "100.5E",
        "--interpret",
    ]);
    assert!(
        synastry.contains("Western Synastry — การตีความจากกฎในโปรแกรม"),
        "{synastry}"
    );
    assert!(synastry.contains("Cross-aspects ที่สำคัญ"), "{synastry}");

    let composite = success(&[
        "hdcomposite",
        "--at",
        "1992-08-08 16:49",
        "--tz",
        "+07:00",
        "--other-at",
        "1990-05-15 14:30",
        "--other-tz",
        "+07:00",
        "--interpret",
    ]);
    assert!(
        composite.contains("Human Design Composite — การตีความจากกฎในโปรแกรม"),
        "{composite}"
    );
    assert!(composite.contains("Combined type"), "{composite}");

    let hdtransit = success(&[
        "hdtransit",
        "--at",
        "1992-08-08 16:49",
        "--tz",
        "+07:00",
        "--transit-at",
        "2026-12-15 12:00",
        "--transit-tz",
        "+07:00",
        "--interpret",
    ]);
    assert!(
        hdtransit.contains("Human Design Transit Overlay — การตีความจากกฎในโปรแกรม"),
        "{hdtransit}"
    );
    assert!(hdtransit.contains("Transit overlay"), "{hdtransit}");
    assert!(hdtransit.contains("ช่องทางชั่วคราวจาก transit"), "{hdtransit}");
}

#[test]
fn now_requires_interpret_on_chart_commands() {
    let err = failure(&[
        "bazi",
        "--at",
        "1992-08-08 16:49",
        "--tz",
        "+07:00",
        "--now",
        "2026-12-15 12:00",
    ]);
    assert!(err.contains("--now is used with --interpret"), "{err}");

    let err = failure(&[
        "western",
        "--at",
        "1992-08-08 16:49",
        "--tz",
        "+07:00",
        "--lat",
        "6.5N",
        "--lon",
        "101.2E",
        "--interpret",
        "--now",
        "2026-12-15 12:00",
    ]);
    assert!(
        err.contains("--now is only used by timed interpretations"),
        "{err}"
    );
}

#[test]
fn quick_report_one_line_command() {
    let out = success(&["08/08/1992", "16.49", "Yala", "ชาย"]);
    assert!(
        out.contains(" REALWOR — รายงานดวงชะตาครบ 4 ศาสตร์ (คำนวณเต็ม + ตีความ)"),
        "{out}"
    );
    assert!(
        out.contains("เกิด        : วันเสาร์ 8 สิงหาคม 2535 (ค.ศ. 1992) เวลา 16:49 น. (+07:00)"),
        "{out}"
    );
    assert!(out.contains("สถานที่     : Yala / ยะลา (Thailand)"), "{out}");
    assert!(out.contains("ภาคที่ 1 — คำตีความ (อ่านง่าย)"), "{out}");
    assert!(out.contains("ภาคที่ 2 — ผลคำนวณเต็ม (ดิบจากเอนจิน)"), "{out}");
    assert!(out.contains("──── BaZi — ผลคำนวณ ────"), "{out}");
    assert!(
        out.contains("รวม Shodashavarga และ Antardasha ทั้งหมด"),
        "{out}"
    );
    assert!(out.contains("──── Western — ผลคำนวณ ────"), "{out}");
    assert!(out.contains("──── Human Design — ผลคำนวณ ────"), "{out}");
    assert!(out.contains("Incarnation Cross (แกนทิศทางชีวิต)"), "{out}");
    assert!(out.contains("รหัส Cross: 7/13 | 2/1"), "{out}");
    assert!(out.contains("Personality Sun = ประตู 7"), "{out}");
    assert!(out.contains("Personality Earth = ประตู 13"), "{out}");
    assert!(out.contains("Design Sun = ประตู 2"), "{out}");
    assert!(out.contains("Design Earth = ประตู 1"), "{out}");
    assert!(out.contains("— จบรายงาน —"), "{out}");
}

#[test]
fn quick_help_and_places_list() {
    let help = success(&["quick", "--help"]);
    assert!(help.contains("one-line full birth report"), "{help}");
    assert!(help.contains("Buddhist years"), "{help}");

    let places = success(&["places"]);
    assert!(places.contains("Built-in places"), "{places}");
    assert!(places.contains("Yala"), "{places}");
    assert!(places.contains("ยะลา"), "{places}");
    assert!(places.contains("Thailand"), "{places}");
    assert!(places.contains("Chiang Mai"), "{places}");
}

#[test]
fn quick_report_errors_are_explained() {
    let err = failure(&["08/08/1992", "16.49", "Atlantis", "ชาย"]);
    assert!(err.contains("ไม่พบสถานที่ 'Atlantis'"), "{err}");
    assert!(err.contains("realwor places"), "{err}");

    let err = failure(&["31/02/1992", "16.49", "Yala", "ชาย"]);
    assert!(err.contains("วันที่ไม่ถูกต้อง"), "{err}");

    let err = failure(&["08/08/1992", "25.00", "Yala", "ชาย"]);
    assert!(err.contains("ชั่วโมง 25"), "{err}");
}

#[test]
fn knowledge_command_searches_and_lists() {
    let out = success(&["knowledge", "newton", "physics"]);
    assert!(out.contains("empirical-science-research"), "{out}");

    let out = success(&["knowledge", "--category", "computing", "transformer"]);
    assert!(out.contains("computing-research"), "{out}");

    let out = success(&["knowledge", "--id", "empirical-science-research"]);
    assert!(
        out.contains("Research Synthesis: Empirical Science"),
        "{out}"
    );
    assert!(out.contains("Quantum Mechanics"), "{out}");

    let out = success(&["knowledge", "--categories"]);
    assert!(out.contains("empirical-science"), "{out}");
    assert!(out.contains("computing"), "{out}");
    assert!(out.contains("cognitive-learning"), "{out}");

    let out = success(&["knowledge", "--list", "--category", "empirical-science"]);
    assert!(
        out.contains("Knowledge entries in category 'empirical-science'"),
        "{out}"
    );
    assert!(out.contains("empirical-science-research"), "{out}");

    let err = failure(&["knowledge", "--id", "not-a-real-entry"]);
    assert!(err.contains("not found"), "{err}");
    let err = failure(&["knowledge", "zzzznotarealtopic"]);
    assert!(err.contains("no knowledge entries match"), "{err}");

    let help = success(&["knowledge", "--help"]);
    assert!(help.contains("knowledge base"), "{help}");
    let help = success(&["help"]);
    assert!(help.contains("knowledge"), "{help}");
}
