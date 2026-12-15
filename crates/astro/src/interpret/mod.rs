//! Deterministic, rule-based interpretation of computed charts.
//!
//! These texts are generated from fixed lookup tables and conditions inside
//! the crate. They are symbolic/interpretive aids, not predictions, and they
//! do not call any external service or language model.

use crate::bazi::BaziChart;
use crate::human_design::HumanDesignChart;
use crate::time::Moment;
use crate::vedic::VedicChart;
use crate::western::WesternChart;
use std::collections::BTreeMap;
use std::fmt::Write as _;

mod bazi;
mod human_design;
mod vedic;
mod western;

pub use bazi::interpret_bazi;
pub use human_design::{interpret_hd_composite, interpret_hd_transit, interpret_human_design};
pub use vedic::interpret_vedic;
pub use western::{interpret_synastry, interpret_transits, interpret_western};

/// A short, repeatable theme used to combine readings across traditions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Theme {
    Guidance,
    Leadership,
    Teaching,
    Communication,
    Research,
    Transformation,
    Independence,
    Structure,
    Creativity,
    Relationship,
    Community,
    Service,
    Intuition,
    Rest,
    Wealth,
    Pressure,
    Adaptability,
}

impl Theme {
    pub fn thai(self) -> &'static str {
        match self {
            Theme::Guidance => "การแนะแนว/ชี้ทาง",
            Theme::Leadership => "ภาวะผู้นำ",
            Theme::Teaching => "การสอน/ถ่ายทอด",
            Theme::Communication => "การสื่อสาร",
            Theme::Research => "การค้นคว้าเชิงลึก",
            Theme::Transformation => "การเปลี่ยนแปลง/แปรสภาพ",
            Theme::Independence => "อิสระ/ตัวตน",
            Theme::Structure => "โครงสร้าง/วินัย",
            Theme::Creativity => "ความคิดสร้างสรรค์",
            Theme::Relationship => "ความสัมพันธ์",
            Theme::Community => "เครือข่าย/ชุมชน",
            Theme::Service => "การบริการ/แก้ปัญหา",
            Theme::Intuition => "สัญชาตญาณ/โลกภายใน",
            Theme::Rest => "การพักผ่อน/ขอบเขตพลังงาน",
            Theme::Wealth => "การจัดการทรัพยากร",
            Theme::Pressure => "แรงกดดัน/ความท้าทาย",
            Theme::Adaptability => "การปรับตัว",
        }
    }

    /// One practical, non-deterministic suggestion linked to this theme.
    pub fn advice(self) -> &'static str {
        match self {
            Theme::Guidance => {
                "ใช้ความสามารถในการแนะแนวเมื่อมีคนขอคำปรึกษา และหลีกเลี่ยงการชี้แนะโดยไม่ได้รับเชิญ"
            }
            Theme::Leadership => "นำผ่านวิสัยทัศน์ การฟัง และการสื่อสารที่ชัดเจน มากกว่าการควบคุม",
            Theme::Teaching => "ถ่ายทอดสิ่งที่เรียนรู้ผ่านการสอน การเขียน หรือการเป็นพี่เลี้ยง",
            Theme::Communication => "เขียนหรือพูดเพื่อทำให้ความคิดชัดขึ้น และยืนยันข้อตกลงสำคัญเป็นลายลักษณ์อักษร",
            Theme::Research => "ลงลึกใน 1–2 หัวข้อที่สำคัญ แล้วสะสมความเชี่ยวชาญระยะยาว",
            Theme::Transformation => "ยอมรับการเปลี่ยนแปลงและทบทวนตนเองเป็นระยะ โดยไม่รีบควบคุมทุกอย่าง",
            Theme::Independence => "รักษาพื้นที่ส่วนตัวและอิสระทางความคิด พร้อมสื่อสารขอบเขตให้ชัด",
            Theme::Structure => "สร้าง routine ระบบการเงิน และกรอบการทำงานที่ยั่งยืน",
            Theme::Creativity => "แสดงออกผ่านงานสร้างสรรค์หรือการสื่อสาร และทำให้ผลงานเป็นรูปธรรม",
            Theme::Relationship => "ลงทุนในความสัมพันธ์ที่ไว้ใจได้ และบอกความต้องการของตัวเองอย่างตรงไปตรงมา",
            Theme::Community => "สร้างเครือข่ายหรือกลุ่มที่ใช้เวลาร่วมกันต่อเนื่อง มากกว่าสะสมคนจำนวนมาก",
            Theme::Service => "ใช้ทักษะเพื่อช่วยเหลือหรือแก้ปัญหา แต่ระวังการแบกภาระเกินขอบเขต",
            Theme::Intuition => "ให้เวลาเงียบหรือทำสมาธิ และแยกความรู้สึกของตนออกจากความรู้สึกของคนรอบข้าง",
            Theme::Rest => "พักเชิงรุก กำหนดขอบเขตพลังงาน และอย่าจัดตารางจนไม่มีเวลาฟื้นฟู",
            Theme::Wealth => "วางระบบการเงินและการออม ใช้ทรัพยากรเป็นเครื่องมือ ไม่ใช่ตัววัดคุณค่า",
            Theme::Pressure => "บริหารแรงกดดันด้วยการจัดลำดับความสำคัญและขอความช่วยเหลืออย่างเหมาะสม",
            Theme::Adaptability => "ปรับแผนได้โดยไม่เสียทิศทาง และระวังการเปลี่ยนมากเกินจนไม่มีอะไรต่อเนื่อง",
        }
    }
}

/// A theme attached to a system with the observation that supports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeSignal {
    pub theme: Theme,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterpretationSection {
    pub heading: String,
    pub lines: Vec<String>,
}

/// A rule-based interpretation for one chart or overlay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interpretation {
    pub system: String,
    pub sections: Vec<InterpretationSection>,
    pub themes: Vec<ThemeSignal>,
}

impl Interpretation {
    pub fn new(system: impl Into<String>) -> Self {
        Self {
            system: system.into(),
            sections: Vec::new(),
            themes: Vec::new(),
        }
    }

    pub fn section(&mut self, heading: impl Into<String>, lines: Vec<String>) {
        self.sections.push(InterpretationSection {
            heading: heading.into(),
            lines,
        });
    }

    /// Add a theme, keeping only the first note for that theme in this system.
    pub fn theme(&mut self, theme: Theme, note: impl Into<String>) {
        if self.themes.iter().any(|signal| signal.theme == theme) {
            return;
        }
        self.themes.push(ThemeSignal {
            theme,
            note: note.into(),
        });
    }

    /// Render the sections as plain text suitable for a terminal.
    pub fn render(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "{} — การตีความจากกฎในโปรแกรม", self.system);
        for section in &self.sections {
            let _ = writeln!(out, "\n[{}]", section.heading);
            for line in &section.lines {
                let _ = writeln!(out, "  • {line}");
            }
        }
        out
    }
}

/// Interpretations for the four natal systems plus a cross-system synthesis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    pub bazi: Interpretation,
    pub vedic: Interpretation,
    pub western: Interpretation,
    pub human_design: Interpretation,
    pub synthesis: Interpretation,
}

impl Reading {
    pub fn render(&self) -> String {
        let mut out = String::new();
        for (index, interpretation) in [
            &self.synthesis,
            &self.bazi,
            &self.vedic,
            &self.western,
            &self.human_design,
        ]
        .into_iter()
        .enumerate()
        {
            if index > 0 {
                let _ = writeln!(out, "\n{}", "─".repeat(72));
            }
            let _ = write!(out, "{}", interpretation.render());
        }
        out
    }
}

/// Combine the themes of several systems. Only themes found in at least two
/// systems are presented as convergent; the rest remain visible inside each
/// individual interpretation.
pub fn synthesize(parts: &[&Interpretation]) -> Interpretation {
    let mut grouped: BTreeMap<Theme, Vec<(String, String)>> = BTreeMap::new();
    for part in parts {
        for signal in &part.themes {
            let entry = grouped.entry(signal.theme).or_default();
            if !entry.iter().any(|(system, _)| system == &part.system) {
                entry.push((part.system.clone(), signal.note.clone()));
            }
        }
    }
    let mut ranked: Vec<(Theme, Vec<(String, String)>)> = grouped.into_iter().collect();
    ranked.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(&b.0)));
    let convergent: Vec<_> = ranked
        .iter()
        .filter(|(_, evidence)| evidence.len() >= 2)
        .take(6)
        .cloned()
        .collect();

    let mut out = Interpretation::new("สรุปรวมทุกศาสตร์");
    if convergent.is_empty() {
        out.section(
            "ภาพรวม",
            vec![
                "ยังไม่พบธีมที่ศาสตร์ตั้งแต่สองศาสตร์ขึ้นไปชี้ตรงกันอย่างชัดเจนในชุดกฎนี้ — ควรอ่านแต่ละศาสตร์ประกอบกันและให้ความสำคัญกับบริบทชีวิตจริง".to_string(),
            ],
        );
    } else {
        let mut lines = Vec::new();
        for (theme, evidence) in &convergent {
            let details = evidence
                .iter()
                .map(|(system, note)| format!("{system}: {note}"))
                .collect::<Vec<_>>()
                .join("; ");
            lines.push(format!(
                "{} ({} ศาสตร์) — {details}",
                theme.thai(),
                evidence.len()
            ));
        }
        out.section("ธีมที่ศาสตร์ตั้งแต่สองศาสตร์ขึ้นไปชี้ตรงกัน", lines);
        let advice = convergent
            .iter()
            .map(|(theme, _)| format!("{}: {}", theme.thai(), theme.advice()))
            .collect();
        out.section("ข้อเสนอแนะรวม", advice);
        for (theme, _) in &convergent {
            out.theme(
                *theme,
                format!("ปรากฏใน {} ศาสตร์", grouped_count(parts, *theme)),
            );
        }
    }
    out.section(
        "ข้อควรระวัง",
        vec![
            "ข้อความทั้งหมดสร้างจากตารางและเงื่อนไขคงที่ในโค้ด (rule-based) ไม่ใช่คำทำนายที่แน่นอน และไม่ใช่คำแนะนำทางการแพทย์ การเงิน หรือกฎหมาย".to_string(),
            "ความแม่นยำของดวงขึ้นกับเวลาเกิดและพิกัด ถ้าเวลาเกิดคลาดเคลื่อนหลายนาที ลัคนา เรือน และ Human Design บางส่วนอาจเปลี่ยน".to_string(),
        ],
    );
    out
}

fn grouped_count(parts: &[&Interpretation], theme: Theme) -> usize {
    parts
        .iter()
        .filter(|part| part.themes.iter().any(|signal| signal.theme == theme))
        .count()
}

/// Build interpretation for all four natal charts plus the synthesis.
pub fn interpret_reading(
    bazi: &BaziChart,
    western: &WesternChart,
    vedic: &VedicChart,
    human_design: &HumanDesignChart,
    now: Option<Moment>,
) -> Reading {
    let bazi_reading = interpret_bazi(bazi, now);
    let vedic_reading = interpret_vedic(vedic, now);
    let western_reading = interpret_western(western);
    let human_design_reading = interpret_human_design(human_design, now);
    let synthesis = synthesize(&[
        &bazi_reading,
        &vedic_reading,
        &western_reading,
        &human_design_reading,
    ]);
    Reading {
        bazi: bazi_reading,
        vedic: vedic_reading,
        western: western_reading,
        human_design: human_design_reading,
        synthesis,
    }
}

/// Short Thai keywords for the twelve signs, indexed like `ZodiacSign`.
pub(crate) const SIGN_KEYWORDS_THAI: [&str; 12] = [
    "กล้าเริ่ม ลงมือเร็ว และชอบการแข่งขัน",
    "มั่นคง เน้นสิ่งที่จับต้องได้ ทรัพย์ และความงาม",
    "อยากรู้อยากเห็น ชอบสื่อสาร และปรับตัวเก่ง",
    "ดูแลคนอื่น อ่อนไหว และให้ความสำคัญกับบ้าน/ความปลอดภัย",
    "มั่นใจ ต้องการการยอมรับ และแสดงออกอย่างสร้างสรรค์",
    "วิเคราะห์ละเอียด เน้นการบริการ ระเบียบ และการพัฒนา",
    "ต้องการความสมดุล ความสัมพันธ์ และความยุติธรรม",
    "ลึกซึ้ง เข้มข้น ชอบค้นหาและเปลี่ยนแปลง",
    "มองภาพใหญ่ ชอบอิสระ การเรียนรู้ และการเดินทาง",
    "มีวินัย รับผิดชอบ และสร้างฐานระยะยาว",
    "เป็นตัวของตัวเอง ชอบเครือข่าย และมองอนาคต",
    "อ่อนโยน มีจินตนาการ และเชื่อมโยงกับโลกภายใน",
];

/// Short Thai keywords for the twelve houses, indexed by `house - 1`.
pub(crate) const HOUSE_KEYWORDS_THAI: [&str; 12] = [
    "ตัวตน ร่างกาย และภาพลักษณ์",
    "การเงิน ค่านิยม และความมั่นคงทางวัตถุ",
    "การสื่อสาร การเรียน และคนรอบข้าง",
    "บ้าน ครอบครัว และฐานรากชีวิต",
    "ความคิดสร้างสรรค์ ความรัก และสิ่งที่สร้างความสุข",
    "การงานประจำ การบริการ และสุขภาพ/วินัย",
    "ความสัมพันธ์ คู่ครอง และพันธะ",
    "การเปลี่ยนแปลง ทรัพยากรร่วม และเรื่องลึก",
    "การศึกษา หลักการ ครู และการเดินทาง",
    "อาชีพ ชื่อเสียง และบทบาทสาธารณะ",
    "เครือข่าย ผลประโยชน์ และความหวังระยะยาว",
    "โลกภายใน การพักผ่อน ต่างประเทศ และการปล่อยวาง",
];

pub(crate) fn house_keyword(house: usize) -> &'static str {
    HOUSE_KEYWORDS_THAI[(house.saturating_sub(1)) % 12]
}

pub(crate) fn sign_keyword(index: usize) -> &'static str {
    SIGN_KEYWORDS_THAI[index % 12]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bazi::{compute_bazi, BaziOptions, Gender};
    use crate::human_design::compute_human_design;
    use crate::time::Moment;
    use crate::vedic::{compute_vedic_with_options, Ayanamsa, VedicOptions};
    use crate::western::{compute_western, HouseSystem};

    #[test]
    fn full_reading_contains_all_systems_and_synthesis() {
        let moment = Moment::parse("1992-08-08 16:49 +07:00", 0).unwrap();
        let bazi = compute_bazi(
            moment,
            Some(101.2804),
            &BaziOptions {
                gender: Some(Gender::Male),
                ..Default::default()
            },
        )
        .unwrap();
        let western = compute_western(moment, 6.5411, 101.2804, HouseSystem::Placidus).unwrap();
        let vedic = compute_vedic_with_options(
            moment,
            6.5411,
            101.2804,
            &VedicOptions {
                ayanamsa: Ayanamsa::Lahiri,
            },
        )
        .unwrap();
        let human_design = compute_human_design(moment).unwrap();
        let now = Moment::parse("2026-12-15 12:00 +07:00", 0).unwrap();
        let reading = interpret_reading(&bazi, &western, &vedic, &human_design, Some(now));
        assert!(!reading.bazi.sections.is_empty());
        assert!(!reading.western.sections.is_empty());
        assert!(!reading.vedic.sections.is_empty());
        assert!(!reading.human_design.sections.is_empty());
        assert!(!reading.synthesis.sections.is_empty());
        let text = reading.render();
        for expected in [
            "BaZi (八字)",
            "Vedic / Jyotish",
            "Western Tropical Astrology",
            "Human Design",
            "สรุปรวมทุกศาสตร์",
            "ข้อเสนอแนะรวม",
        ] {
            assert!(text.contains(expected), "missing {expected}");
        }
        // At least one theme is shared by two or more systems.
        let shared = reading.bazi.themes.iter().any(|signal| {
            reading
                .vedic
                .themes
                .iter()
                .chain(reading.western.themes.iter())
                .chain(reading.human_design.themes.iter())
                .any(|other| other.theme == signal.theme)
        });
        assert!(shared, "expected at least one shared theme");
    }
}
