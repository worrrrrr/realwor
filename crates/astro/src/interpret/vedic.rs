use super::{sign_keyword, Interpretation, Theme};
use crate::time::{weekday_from_jdn, Moment};
use crate::vedic::{DashaPeriod, Graha, VedicChart};

const RASHI_THAI: [&str; 12] = [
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

const HOUSE_SHORT_THAI: [&str; 12] = [
    "ตัวตน/ร่างกาย",
    "การเงิน/ครอบครัว/คำพูด",
    "การสื่อสาร/การเรียนรู้",
    "บ้าน/ฐานราก/มารดา",
    "ความคิดสร้างสรรค์/บุตร/การศึกษา",
    "การงานประจำ/บริการ/สุขภาพ",
    "คู่ครอง/ความสัมพันธ์",
    "การเปลี่ยนแปลง/ทรัพย์ร่วม/การค้นคว้า",
    "ธรรม/ครู/การศึกษา/การเดินทาง",
    "อาชีพ/ชื่อเสียง",
    "ผลประโยชน์/เครือข่าย",
    "การปล่อยวาง/ต่างประเทศ/โลกภายใน",
];

const NAKSHATRA_KEYWORDS: [&str; 27] = [
    "เริ่มต้น การเดินทาง และการรักษา",
    "การแบกรับ ความรับผิดชอบ และความปรารถนาแรงกล้า",
    "ความคมชัด การชำระล้าง และความเพียร",
    "การเติบโต ความรัก และทรัพย์",
    "การแสวงหา ความอยากรู้ และการเปลี่ยนแปลง",
    "พายุ การวิเคราะห์ และการเปลี่ยนแปลงเข้มข้น",
    "การฟื้นฟู ความหวัง และการสอน",
    "การเลี้ยงดู การปกป้อง และการศึกษา",
    "ยุทธศาสตร์ เรื่องลับ และการป้องกัน",
    "บรรพบุรุษ อำนาจ และเกียรติ",
    "ความคิดสร้างสรรค์ ความสุข และการพักผ่อน",
    "มิตรภาพ พันธะ และการช่วยเหลือ",
    "ฝีมือ การจัดการ และความชำนาญ",
    "ศิลปะ ความงาม และการออกแบบ",
    "อิสระ การค้าขาย และการปรับตัว",
    "จุดมุ่งหมาย ความทะเยอทะยาน และการแข่งขัน",
    "ความภักดี มิตรภาพ และการอุทิศตน",
    "ผู้ใหญ่ การปกป้อง วิกฤต และความรับผิดชอบ",
    "รากเหง้า การค้นหาความจริง และการเปลี่ยนผ่าน",
    "ความเชื่อมั่น การเอาชนะ และการสื่อสาร",
    "ชัยชนะระยะยาว หลักการ และความเพียร",
    "การฟัง การเรียนรู้ และการสอน",
    "ทรัพย์ จังหวะ และศิลปะ/ดนตรี",
    "การรักษา เรื่องลับ และการค้นคว้า",
    "ความเข้มข้น การเปลี่ยนแปลง และจิตวิญญาณ",
    "ความสงบ ความอดทน และการเยียวยา",
    "การเดินทาง การปกป้อง และการส่งต่อ",
];

const TITHI_KEYWORDS: [&str; 15] = [
    "การเริ่มต้นและลงมือ",
    "ความต่อเนื่องและความร่วมมือ",
    "ความกล้าและการสื่อสาร",
    "การเอาชนะอุปสรรคและการปรับตัว",
    "ความคิดสร้างสรรค์และการเรียนรู้",
    "ความรับผิดชอบและการบริการ",
    "ความเพียรและการอุทิศตน",
    "ความเข้มข้นและการเปลี่ยนแปลง",
    "ความกล้าและการต่อสู้",
    "ความสำเร็จและการจัดการ",
    "การฝึกฝน จิตวิญญาณ และการสละ",
    "การสรุป การให้ และการร่วมมือ",
    "ความรัก ความสัมพันธ์ และความสุข",
    "การปล่อยวางและเปลี่ยนผ่าน",
    "จุดสูงสุด/จุดจบของรอบ",
];

const VAARA_THAI: [&str; 7] = [
    "วันอาทิตย์",
    "วันจันทร์",
    "วันอังคาร",
    "วันพุธ",
    "วันพฤหัสบดี",
    "วันศุกร์",
    "วันเสาร์",
];

const VAARA_KEYWORDS: [&str; 7] = [
    "อำนาจ/การมองเห็น และความรับผิดชอบต่อส่วนรวม",
    "จิตใจ/อารมณ์ และการดูแลคนใกล้ชิด",
    "พลัง/ความกล้า และการแข่งขัน",
    "การเรียนรู้/การสื่อสาร และการค้า",
    "ปัญญา/ครู/ธรรม และการขยายโอกาส",
    "ความสัมพันธ์/ศิลปะ และความสุข",
    "วินัย/การบริการ/ความอดทน และการทำงานหนัก",
];

fn graha_thai(graha: Graha) -> &'static str {
    match graha {
        Graha::Sun => "อาทิตย์",
        Graha::Moon => "จันทร์",
        Graha::Mars => "อังคาร",
        Graha::Mercury => "พุธ",
        Graha::Jupiter => "พฤหัสบดี",
        Graha::Venus => "ศุกร์",
        Graha::Saturn => "เสาร์",
        Graha::Rahu => "ราหู",
        Graha::Ketu => "เกตุ",
    }
}

fn graha_role(graha: Graha) -> &'static str {
    match graha {
        Graha::Sun => "ตัวตน พ่อ/ผู้มีอำนาจ และทิศทางชีวิต",
        Graha::Moon => "จิตใจ อารมณ์ มารดา และความปลอดภัยภายใน",
        Graha::Mars => "พลังกล้า การแข่งขัน และการลงมือ",
        Graha::Mercury => "สติปัญญา การสื่อสาร และการเรียน/การค้า",
        Graha::Jupiter => "ปัญญา ครู ธรรม และโชค",
        Graha::Venus => "ความรัก ศิลปะ ความสุข และค่านิยม",
        Graha::Saturn => "วินัย ความรับผิดชอบ เวลา และการงานหนัก",
        Graha::Rahu => "ความทะเยอทะยาน เรื่องแปลกใหม่/ต่างประเทศ และการเปลี่ยนแปลง",
        Graha::Ketu => "การปล่อยวาง จิตวิญญาณ และการแยกตัว",
    }
}

fn sign_ruler(sign_index: usize) -> Graha {
    match sign_index % 12 {
        0 | 7 => Graha::Mars,
        1 | 6 => Graha::Venus,
        2 | 5 => Graha::Mercury,
        3 => Graha::Moon,
        4 => Graha::Sun,
        8 | 11 => Graha::Jupiter,
        9 | 10 => Graha::Saturn,
        _ => Graha::Sun,
    }
}

fn house_from_sign(reference: usize, target: usize) -> usize {
    ((target + 12 - reference) % 12) + 1
}

fn house_lord(chart: &VedicChart, house: usize) -> Graha {
    let sign = (chart.lagna_rashi + house - 1) % 12;
    sign_ruler(sign)
}

fn house_of(chart: &VedicChart, graha: Graha) -> Option<usize> {
    chart.planet(graha).map(|planet| planet.house)
}

fn date_from_jd(jd: f64, offset_minutes: i32) -> String {
    let date = crate::time::CivilDateTime::from_jd(jd + offset_minutes as f64 / 1440.0);
    format!("{:04}-{:02}-{:02}", date.year, date.month, date.day)
}

fn lagna_themes(sign_index: usize) -> (Theme, Theme) {
    match sign_index % 12 {
        0 => (Theme::Leadership, Theme::Independence),
        1 => (Theme::Structure, Theme::Wealth),
        2 => (Theme::Communication, Theme::Adaptability),
        3 => (Theme::Relationship, Theme::Intuition),
        4 => (Theme::Leadership, Theme::Creativity),
        5 => (Theme::Service, Theme::Structure),
        6 => (Theme::Relationship, Theme::Communication),
        7 => (Theme::Research, Theme::Transformation),
        8 => (Theme::Teaching, Theme::Independence),
        9 => (Theme::Structure, Theme::Leadership),
        10 => (Theme::Community, Theme::Independence),
        11 => (Theme::Intuition, Theme::Creativity),
        _ => (Theme::Adaptability, Theme::Intuition),
    }
}

fn nakshatra_keyword(index: usize) -> &'static str {
    NAKSHATRA_KEYWORDS[index % 27]
}

fn tithi_keyword(chart: &VedicChart) -> &'static str {
    let day = if chart.tithi.number <= 15 {
        chart.tithi.number
    } else {
        chart.tithi.number - 15
    };
    if day == 15 {
        if chart.tithi.paksha == "Shukla" {
            "วันเพ็ญ — ความสมบูรณ์ การแบ่งปัน และการขอบคุณ"
        } else {
            "วันดับ — การปล่อยวาง การจบรอบ และการพักฟื้น"
        }
    } else {
        TITHI_KEYWORDS[(day.saturating_sub(1) as usize).min(14)]
    }
}

fn yoga_interpretation(index: usize, name: &str) -> String {
    let group = if matches!(
        index,
        2 | 3 | 4 | 5 | 7 | 8 | 11 | 12 | 14 | 16 | 18 | 20 | 21 | 22 | 23 | 24 | 25 | 26
    ) {
        "กลุ่มที่ตำราเทพย์ถือว่าเอื้อต่อการเริ่มต้น/การเติบโต"
    } else if matches!(index, 1 | 6 | 9 | 10 | 13 | 15 | 17 | 19 | 27) {
        "กลุ่มที่ต้องใช้ความรอบคอบ/ความอดทน; ไม่ได้หมายถึงผลร้าย"
    } else {
        "กลุ่มผสม"
    };
    let note = match index {
        1 => "ช่วงเริ่มต้นอาจสะดุด ควรเตรียมแผนสำรอง",
        6 => "อาจพบความล่าช้าหรือแรงต้าน ควรแบ่งงานเป็นขั้น",
        9 => "มีความขัดแย้งหรือความตึง ต้องใช้ความอดทน",
        10 => "แรงกดดันสูง ควรระวังการตัดสินใจใจร้อน",
        13 => "มีการปะทะ/การเปลี่ยนแปลง ควรเจรจาให้ชัด",
        15 => "พลังแข็งกระแทก ควรลดความรุนแรงในการโต้แย้ง",
        17 => "ความไม่สมดุล ควรตรวจสอบรายละเอียด",
        19 => "อุปสรรค/การกีดขวาง ควรขอความช่วยเหลือ",
        27 => "แรงกดดันและความไม่สมดุล ต้องใช้สติและความรอบคอบ",
        2 => "สนับสนุนความรัก/ความสัมพันธ์และความร่วมมือ",
        3 => "สนับสนุนสุขภาพ/อายุและความมั่นคง",
        4 => "สนับสนุนโชค/ความสัมพันธ์ที่ดี",
        5 => "สนับสนุนความงาม/ความคิดสร้างสรรค์",
        7 => "สนับสนุนการงานที่ดีและความสำเร็จ",
        8 => "สนับสนุนความเพียรและความเชื่อมโยง",
        11 => "สนับสนุนการเติบโต/ความก้าวหน้า",
        12 => "สนับสนุนความมั่นคงและความอดทน",
        14 => "สนับสนุนความสุข/ความรื่นเริง",
        16 => "สนับสนุนความสำเร็จ/การบรรลุเป้าหมาย",
        18 => "สนับสนุนการพักผ่อน/ความพอดี",
        20 => "สนับสนุนสิ่งดีงาม/ความสงบ",
        21 => "สนับสนุนความสำเร็จที่ยั่งยืน",
        22 => "สนับสนุนความสำเร็จและความช่วยเหลือ",
        23 => "สนับสนุนความงาม/ความสุข",
        24 => "สนับสนุนความบริสุทธิ์/การเรียนรู้",
        25 => "สนับสนุนความก้าวหน้า/การสร้างสรรค์",
        26 => "สนับสนุนการปกป้อง/ความสำเร็จ",
        _ => "อ่านประกอบกับกราฟอื่น",
    };
    format!("{name} (#{index}): {group}; {note}")
}

fn karana_keyword(name: &str) -> &'static str {
    match name {
        "Bava" => "การเริ่มต้นและสร้างสรรค์",
        "Balava" => "พลังและความแข็งแรง",
        "Kaulava" => "มิตรภาพและความร่วมมือ",
        "Taitila" => "การค้า/การเงิน",
        "Gara" => "ความมั่นคง/การเกษตร",
        "Vanija" => "การค้า/การเจรจา",
        "Vishti" => "แรงเสียดทาน/ต้องระวัง",
        "Shakuni" => "การวางแผน/ความเสี่ยง",
        "Chatushpada" => "ความมั่นคง/ทรัพย์",
        "Naga" => "การป้องกัน/อันตราย",
        "Kimstughna" => "จุดเริ่มต้น/การพักผ่อน",
        _ => "อ่านประกอบกับบริบท",
    }
}

fn find_current_period<'a>(
    chart: &'a VedicChart,
    now: Moment,
) -> Option<(&'a DashaPeriod, &'a crate::vedic::Antardasha)> {
    let jd = now.jd_ut();
    chart.dasha.periods.iter().find_map(|period| {
        if jd < period.start_jd || jd >= period.end_jd {
            return None;
        }
        let antardasha = period
            .antardashas
            .iter()
            .find(|antardasha| jd >= antardasha.start_jd && jd < antardasha.end_jd)?;
        Some((period, antardasha))
    })
}

fn yoga_lines(chart: &VedicChart) -> Vec<String> {
    let mut lines = Vec::new();
    let mut add_if = |condition: bool, line: String| {
        if condition {
            lines.push(line);
        }
    };

    // Vipareeta Raja Yoga: lords of 6, 8 and 12 in dusthanas.
    for (house, label, meaning) in [
        (
            6usize,
            "Harsha",
            "เอาชนะอุปสรรค/คู่แข่ง และแข็งแกร่งขึ้นหลังความท้าทาย",
        ),
        (
            8,
            "Sarala",
            "ผ่านวิกฤต/การเปลี่ยนแปลงได้ดี; ประโยชน์จากเรื่องลึกหรือต่างประเทศ",
        ),
        (12, "Vimala", "อิสระ/รู้จักประหยัด และจัดการทรัพยากรได้ดี"),
    ] {
        let lord = house_lord(chart, house);
        if let Some(lord_planet) = chart.planet(lord) {
            if matches!(lord_planet.house, 6 | 8 | 12) {
                add_if(
                    true,
                    format!(
                        "Vipareeta Raja Yoga ({label}): เจ้าเรือน {house} ({}) อยู่เรือน {} — {meaning}",
                        lord.name(),
                        lord_planet.house
                    ),
                );
            }
        }
    }

    // Gajakesari: Jupiter in a kendra from the Moon.
    if let (Some(moon), Some(jupiter)) = (chart.planet(Graha::Moon), chart.planet(Graha::Jupiter)) {
        let house = house_from_sign(moon.rashi, jupiter.rashi);
        if matches!(house, 1 | 4 | 7 | 10) {
            add_if(
                true,
                format!(
                    "Gajakesari Yoga: Jupiter อยู่เรือน {house} จาก Moon — ปัญญา/การสนับสนุนจากครูและผู้ใหญ่; ใช้ความรู้ให้เกิดประโยชน์ส่วนรวม"
                ),
            );
        }
    }

    // Dharma-Karmadhipati: 9th and 10th lords in the same house.
    let ninth_lord = house_lord(chart, 9);
    let tenth_lord = house_lord(chart, 10);
    if let (Some(ninth), Some(tenth)) = (house_of(chart, ninth_lord), house_of(chart, tenth_lord)) {
        if ninth == tenth {
            add_if(
                true,
                format!(
                    "Dharma-Karmadhipati (แนว): เจ้าเรือน 9 ({}) และเจ้าเรือน 10 ({}) อยู่เรือน {ninth} — ธรรม/การศึกษาเชื่อมกับอาชีพ; ความสำเร็จมักผ่านการเปลี่ยนแปลงหรือการทำงานเบื้องหลัง",
                    ninth_lord.name(),
                    tenth_lord.name()
                ),
            );
        }
    }

    // A planet in its own sign.
    for graha in [
        Graha::Sun,
        Graha::Moon,
        Graha::Mars,
        Graha::Mercury,
        Graha::Jupiter,
        Graha::Venus,
        Graha::Saturn,
    ] {
        if let Some(planet) = chart.planet(graha) {
            if sign_ruler(planet.rashi) == graha {
                add_if(
                    true,
                    format!(
                        "{} อยู่ในราศีของตัวเอง ({}) เรือน {} — ดาวดวงนี้มีกำลัง/เสถียรภาพมากขึ้น",
                        graha.name(),
                        RASHI_THAI[planet.rashi],
                        planet.house
                    ),
                );
            }
        }
    }

    // Benefics in the 9th house.
    let mut benefics = Vec::new();
    for graha in [Graha::Jupiter, Graha::Venus] {
        if chart.planet(graha).is_some_and(|planet| planet.house == 9) {
            benefics.push(graha.name());
        }
    }
    add_if(
        !benefics.is_empty(),
        format!(
            "{} อยู่ในเรือน 9 (trikona) — ครู ธรรม การเรียนสูง ศิลปะ และการเดินทางเป็นแหล่งสนับสนุนสำคัญ",
            benefics.join(" + ")
        ),
    );

    // Moon in the 12th house.
    add_if(
        chart
            .planet(Graha::Moon)
            .is_some_and(|planet| planet.house == 12),
        "Moon อยู่ในเรือน 12 — จิตใจต้องการเวลาเงียบและโลกภายใน; ควรมีขอบเขตกับพลังงานของผู้อื่น".to_string(),
    );

    if lines.is_empty() {
        lines.push(
            "ไม่พบรูปแบบโยคะในชุดกฎที่ตรวจ (ยังมีโยคะอื่นที่ไม่ได้ตรวจในเวอร์ชันนี้); ควรอ่านตำแหน่งดาวและเจ้าเรือนประกอบ".to_string(),
        );
    } else {
        lines.push("หมายเหตุ: ชุดกฎนี้ตรวจเฉพาะบางโยคะ; ยังมีโยคะอื่นที่ไม่ได้ตรวจ".to_string());
    }
    lines
}

/// Interpret a Vedic/Jyotish chart. `now` locates the current mahadasha and
/// antardasha; without it the timing section only notes that it was not set.
pub fn interpret_vedic(chart: &VedicChart, now: Option<Moment>) -> Interpretation {
    let mut out = Interpretation::new("Vedic / Jyotish");

    let lagna = chart.lagna_rashi;
    let mut core = Vec::new();
    core.push(format!(
        "ลัคนาราศี{} ({}) — {}; นักษัตร {} บท {}; นวางศ์{}",
        RASHI_THAI[lagna],
        chart.lagna_rashi_name(),
        sign_keyword(lagna),
        crate::vedic::NAKSHATRA_NAMES[chart.lagna_nakshatra],
        chart.lagna_pada,
        RASHI_THAI[chart.lagna_navamsa]
    ));
    let lagna_lord = house_lord(chart, 1);
    if let Some(planet) = chart.planet(lagna_lord) {
        core.push(format!(
            "เจ้าเรือนลัคน์ (Lagna lord) {} อยู่ราศี{} เรือน {} ({}) — ตัวตน/ทิศทางชีวิตเชื่อมกับเรือนนี้",
            lagna_lord.name(),
            RASHI_THAI[planet.rashi],
            planet.house,
            HOUSE_SHORT_THAI[planet.house - 1]
        ));
    }
    if let Some(moon) = chart.planet(Graha::Moon) {
        core.push(format!(
            "Moon (จันทร์) ราศี{} นักษัตร {} บท {} — จิตใจ/อารมณ์: {}; อยู่ในเรือน {} ({})",
            RASHI_THAI[moon.rashi],
            moon.nakshatra_name(),
            moon.pada,
            nakshatra_keyword(moon.nakshatra),
            moon.house,
            HOUSE_SHORT_THAI[moon.house - 1]
        ));
    }
    out.section("ลัคนาและนักษัตรหลัก", core);

    let mut grahas = Vec::new();
    for planet in &chart.planets {
        let retro = if planet.retrograde {
            " (retrograde — แสดงผลภายใน/ทบทวน)"
        } else {
            ""
        };
        grahas.push(format!(
            "{} ({}, {}): ราศี{} เรือน {}{} — {}; {}; นักษัตร {} บท {} ({})",
            planet.graha.name(),
            planet.graha.sanskrit(),
            graha_thai(planet.graha),
            RASHI_THAI[planet.rashi],
            planet.house,
            retro,
            graha_role(planet.graha),
            HOUSE_SHORT_THAI[planet.house - 1],
            planet.nakshatra_name(),
            planet.pada,
            nakshatra_keyword(planet.nakshatra)
        ));
    }
    out.section("ตำแหน่งเกราะห์รายดวง", grahas);

    let mut lords = Vec::new();
    for house in 1..=12 {
        let sign = (lagna + house - 1) % 12;
        let lord = sign_ruler(sign);
        if let Some(lord_house) = house_of(chart, lord) {
            if lord_house == house {
                lords.push(format!(
                    "เจ้าเรือน {house:>2} ({}) → {} อยู่เรือน {lord_house} (own house) — เรื่อง{}มีเสถียรภาพ/ความเข้มแข็ง",
                    RASHI_THAI[sign],
                    lord.name(),
                    HOUSE_SHORT_THAI[house - 1]
                ));
            } else {
                lords.push(format!(
                    "เจ้าเรือน {house:>2} ({}) → {} อยู่เรือน {lord_house}: {} ↔ {}",
                    RASHI_THAI[sign],
                    lord.name(),
                    HOUSE_SHORT_THAI[house - 1],
                    HOUSE_SHORT_THAI[lord_house - 1]
                ));
            }
        }
    }
    out.section("เจ้าเรือนและตำแหน่ง (12 เรือน)", lords);

    let mut panchang = vec![
        format!(
            "Tithi: {} (#{}) — {}",
            chart.tithi.name,
            chart.tithi.number,
            tithi_keyword(chart)
        ),
        format!(
            "Vaara: {} — {}",
            chart.vaara,
            VAARA_KEYWORDS[weekday_from_jdn(chart.moment.local_jdn()) as usize % 7]
        ),
        format!(
            "Nitya Yoga: {}",
            yoga_interpretation(chart.yoga.0, chart.yoga.1)
        ),
        format!(
            "Karana: {} (#{}) — {}",
            chart.karana.1,
            chart.karana.0,
            karana_keyword(&chart.karana.1)
        ),
        format!(
            "วันเกิดตามปฏิทินท้องถิ่น: {} (อ้างอิงวันตามเวลาเกิด ไม่ใช่ระบบอาทิตย์ขึ้น)",
            VAARA_THAI[weekday_from_jdn(chart.moment.local_jdn()) as usize % 7]
        ),
    ];
    panchang.push(format!(
        "Ayanamsa ที่ใช้: {} ({:.6}°)",
        chart.ayanamsa_kind.name(),
        chart.ayanamsa
    ));
    out.section("ปัจจัยวันเกิด (Panchang)", panchang);

    out.section("โยคะและจุดแข็งที่ตรวจพบ", yoga_lines(chart));

    let mut timing = Vec::new();
    match now {
        Some(now) => {
            if now.jd_ut() < chart.moment.jd_ut() {
                timing.push("เวลาที่ใช้ตรวจทศาอยู่ก่อนเวลาเกิด".to_string());
            } else if let Some((period, antardasha)) = find_current_period(chart, now) {
                timing.push(format!(
                    "มหาทศาปัจจุบัน: {} ({} → {})",
                    period.lord.name(),
                    date_from_jd(period.start_jd, chart.moment.offset_minutes()),
                    date_from_jd(period.end_jd, chart.moment.offset_minutes())
                ));
                if let Some(period_planet) = chart.planet(period.lord) {
                    timing.push(format!(
                        "มหาทศาของ {} — {}; ตั้งอยู่ในเรือน {} ({})",
                        period.lord.name(),
                        graha_role(period.lord),
                        period_planet.house,
                        HOUSE_SHORT_THAI[period_planet.house - 1]
                    ));
                }
                timing.push(format!(
                    "อันตรทศาปัจจุบัน: {} ({} → {})",
                    antardasha.lord.name(),
                    date_from_jd(antardasha.start_jd, chart.moment.offset_minutes()),
                    date_from_jd(antardasha.end_jd, chart.moment.offset_minutes())
                ));
                timing.push(format!(
                    "ความหมายของอันตรทศา: {} — {}",
                    antardasha.lord.name(),
                    graha_role(antardasha.lord)
                ));
                if let Some(next) = chart
                    .dasha
                    .periods
                    .iter()
                    .find(|candidate| candidate.start_jd > period.start_jd)
                {
                    timing.push(format!(
                        "มหาทศาถัดไป: {} เริ่ม ~{}",
                        next.lord.name(),
                        date_from_jd(next.start_jd, chart.moment.offset_minutes())
                    ));
                }
            } else {
                timing
                    .push("ไม่พบช่วงมหาทศาที่ครอบคลุมเวลาที่ระบุ (อาจอยู่นอกช่วง 9 ทศาที่คำนวณไว้)".to_string());
            }
        }
        None => timing
            .push("ไม่ได้ระบุเวลา --now จึงไม่ระบุมหาทศา/อันตรทศาปัจจุบัน (ยังคงอ่านโครงดวงเกิดได้)".to_string()),
    }
    out.section("ทศาปัจจุบัน", timing);

    let mut advice = Vec::new();
    if chart.planet(Graha::Jupiter).is_some_and(|p| p.house == 9)
        || chart.planet(Graha::Venus).is_some_and(|p| p.house == 9)
    {
        advice.push("ใช้เรือน 9 (ครู ธรรม การเรียนสูง การเดินทาง) เป็นแหล่งเรียนรู้และโอกาสในชีวิต".to_string());
    }
    if chart.planet(Graha::Sun).is_some_and(|p| p.house == 8)
        || chart.planet(Graha::Mercury).is_some_and(|p| p.house == 8)
    {
        advice.push(
            "นำความลึกของเรือน 8 มาทำงานวิจัย วิเคราะห์ หรือจัดการการเปลี่ยนแปลง/ทรัพยากรร่วมอย่างมีจริยธรรม"
                .to_string(),
        );
    }
    if chart
        .planet(Graha::Saturn)
        .is_some_and(|p| p.house == 2 && sign_ruler(p.rashi) == Graha::Saturn)
    {
        advice.push(
            "Saturn ในเรือน 2 ราศีของตัวเอง: วางวินัยการเงิน/การพูดและสร้างความมั่นคงระยะยาว".to_string(),
        );
    }
    if chart.planet(Graha::Moon).is_some_and(|p| p.house == 12) {
        advice.push("Moon ในเรือน 12: ให้เวลาอยู่คนเดียว/สมาธิ และตั้งขอบเขตกับอารมณ์ของผู้อื่น".to_string());
    }
    if chart.planet(Graha::Rahu).is_some_and(|p| p.house == 1)
        || chart.planet(Graha::Ketu).is_some_and(|p| p.house == 7)
    {
        advice.push(
            "แกน Rahu–Ketu บนแกน 1–7: รักษาความเป็นตัวเองไปพร้อมกับเรียนรู้การอยู่ร่วมโดยไม่สูญเสียพื้นที่ส่วนตัว"
                .to_string(),
        );
    }
    if let Some(now) = now {
        if let Some((period, antardasha)) = find_current_period(chart, now) {
            advice.push(format!(
                "ทศาปัจจุบัน {}-{}: ใช้จังหวะนี้กับเรื่อง{} และ {}",
                period.lord.name(),
                antardasha.lord.name(),
                graha_role(period.lord),
                graha_role(antardasha.lord)
            ));
        }
    }
    if advice.is_empty() {
        advice.push("เรียนรู้ตำแหน่งเจ้าเรือนและดาวเด่นในดวงเพื่อเลือกจังหวะชีวิตที่เหมาะกับตัวเอง".to_string());
    }
    out.section("ข้อเสนอแนะจาก Vedic", advice);

    let (one, two) = lagna_themes(lagna);
    out.theme(one, format!("ลัคนาราศี{}", RASHI_THAI[lagna]));
    out.theme(two, format!("ลัคนาราศี{}", RASHI_THAI[lagna]));
    if chart.planet(Graha::Jupiter).is_some_and(|p| p.house == 9)
        || chart.planet(Graha::Venus).is_some_and(|p| p.house == 9)
    {
        out.theme(Theme::Teaching, "Jupiter/Venus ในเรือน 9");
        out.theme(Theme::Guidance, "Jupiter/Venus ในเรือน 9");
    }
    if chart.planet(Graha::Sun).is_some_and(|p| p.house == 8)
        || chart.planet(Graha::Mercury).is_some_and(|p| p.house == 8)
    {
        out.theme(Theme::Research, "Sun/Mercury ในเรือน 8");
        out.theme(Theme::Transformation, "Sun/Mercury ในเรือน 8");
    }
    if chart.planet(Graha::Moon).is_some_and(|p| p.house == 12) {
        out.theme(Theme::Intuition, "Moon ในเรือน 12");
        out.theme(Theme::Rest, "Moon ในเรือน 12");
    }
    if chart
        .planet(Graha::Saturn)
        .is_some_and(|p| p.house == 2 && sign_ruler(p.rashi) == Graha::Saturn)
    {
        out.theme(Theme::Structure, "Saturn ในเรือน 2 ราศีของตัวเอง");
        out.theme(Theme::Wealth, "Saturn ในเรือน 2 ราศีของตัวเอง");
    }
    if chart.planet(Graha::Mars).is_some_and(|p| p.house == 6) {
        out.theme(Theme::Service, "Mars ในเรือน 6");
    }
    if chart.planet(Graha::Rahu).is_some_and(|p| p.house == 1) {
        out.theme(Theme::Independence, "Rahu ในเรือน 1");
    }
    if yoga_lines(chart)
        .iter()
        .any(|line| line.starts_with("Vipareeta"))
    {
        out.theme(Theme::Transformation, "มีแนว Vipareeta Raja Yoga");
    }
    if yoga_lines(chart)
        .iter()
        .any(|line| line.starts_with("Gajakesari"))
    {
        out.theme(Theme::Guidance, "Gajakesari Yoga");
    }
    if yoga_lines(chart)
        .iter()
        .any(|line| line.starts_with("Dharma-Karmadhipati"))
    {
        out.theme(Theme::Leadership, "Dharma-Karmadhipati");
        out.theme(Theme::Teaching, "Dharma-Karmadhipati");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vedic::{compute_vedic_with_options, Ayanamsa, VedicOptions};

    #[test]
    fn interprets_known_vedic_chart() {
        let moment = Moment::parse("1992-08-08 16:49 +07:00", 0).unwrap();
        let chart = compute_vedic_with_options(
            moment,
            6.5411,
            101.2804,
            &VedicOptions {
                ayanamsa: Ayanamsa::Lahiri,
            },
        )
        .unwrap();
        let reading = interpret_vedic(
            &chart,
            Some(Moment::parse("2026-12-15 12:00 +07:00", 0).unwrap()),
        );
        let text = reading.render();
        assert_eq!(reading.system, "Vedic / Jyotish");
        assert!(text.contains("ธนู"), "{text}");
        assert!(text.contains("Jyeshtha"), "{text}");
        assert!(text.contains("Sarala"), "{text}");
        assert!(text.contains("Vimala"), "{text}");
        assert!(text.contains("Gajakesari"), "{text}");
        assert!(text.contains("Dharma-Karmadhipati"), "{text}");
        assert!(text.contains("มหาทศาปัจจุบัน: Sun"), "{text}");
        assert!(text.contains("อันตรทศาปัจจุบัน: Saturn"), "{text}");
        assert!(!reading.sections.is_empty());
        assert!(reading.themes.iter().any(|t| t.theme == Theme::Research));
    }
}
