use super::{Interpretation, Theme};
use crate::human_design::{
    Authority, Center, Channel, Definition, HdCompositeChart, HdTransitChart, HdType,
    HumanDesignChart,
};
use crate::time::Moment;

const GATE_KEYWORDS: [&str; 64] = [
    "Self-Expression: การแสดงออก/สร้างสรรค์",
    "Direction of the Self: ทิศทาง/การรู้ทิศ",
    "Ordering: การจัดระเบียบ/การเริ่มต้น",
    "Answers: คำตอบ/การวางสูตร",
    "Fixed Patterns: จังหวะประจำ/การรอ",
    "Friction: ความขัดแย้ง/สันติภาพ",
    "The Role of the Self: บทบาทของตน/การนำทาง",
    "Contribution: การมีส่วนร่วม/สไตล์",
    "Focus: สมาธิ/ความละเอียด",
    "Behavior of the Self: พฤติกรรมของตน/ความรัก",
    "Ideas: ความคิด/แสงสว่าง",
    "Caution: ความระมัดระวัง/การแสดงออก",
    "The Listener: การรับฟัง/ประวัติศาสตร์",
    "Power Skills: ทักษะพลัง/ทรัพย์",
    "Extremes: ความสุดขั้ว/การไหล",
    "Skills: ทักษะ/ความกระตือรือร้น",
    "Opinions: ความคิดเห็น/ความเชื่อ",
    "Correction: การแก้ไข/การตัดสิน",
    "Wanting: ความต้องการ/การรวมกลุ่ม",
    "The Now: ปัจจุบัน/การลงมือ",
    "The Hunter/Huntress: การล่า/การควบคุม",
    "Openness: การเปิดใจ/เสน่ห์ทางสังคม",
    "Assimilation: การหลอมรวม/การจัดโครงสร้าง",
    "Rationalization: การใช้เหตุผล/การตระหนักรู้",
    "Innocence: ความบริสุทธิ์/จิตวิญญาณ",
    "The Egoist: เจ้าตัวเอง/กลลวง",
    "Caring: การดูแล/การหล่อเลี้ยง",
    "The Game Player: ผู้เล่นเกม/จุดหมาย",
    "Perseverance: ความมุ่งมั่น/ความเพียร",
    "Feelings: ความรู้สึก/การยอมรับ",
    "Leading: การนำ/อิทธิพล",
    "Transformation: การเปลี่ยนผ่าน/ความต่อเนื่อง",
    "Retreat: การถอย/ความเป็นส่วนตัว",
    "Power: พลังงาน/การสร้าง",
    "Change: การเปลี่ยนแปลง/ประสบการณ์",
    "Crisis: วิกฤต/การเปลี่ยนผ่าน",
    "Friendship: มิตรภาพ/ชุมชน",
    "The Fighter: นักสู้/ความหมาย",
    "Provocation: การยั่วยุ/อารมณ์",
    "Deliverance: การปลดปล่อย/ชุมชน",
    "Contraction: การหดตัว/จุดเริ่มต้น",
    "Growth: การเติบโต/การทำให้สมบูรณ์",
    "Insight: ความเข้าใจ/โครงสร้าง",
    "Alertness: ความระวัง/การยอมจำนน",
    "The Gatherer: ผู้รวบรวม/เงิน",
    "Love of the Body: ความรักในร่างกาย/การค้นพบ",
    "Realization: การตระหนัก/การตัดสินใจ",
    "Depth: ความลึก/พรสวรรค์",
    "Principles: หลักการ/การปฏิวัติ",
    "Values: ค่านิยม/การรักษา",
    "Shock: ความตกใจ/การเริ่มต้น",
    "Stillness: ความนิ่ง/สมาธิ",
    "Beginnings: การเริ่มต้น/การพัฒนา",
    "Ambition: ความทะเยอทะยาน/การยกระดับ",
    "Spirit: จิตวิญญาณ/อารมณ์",
    "Curiosity: ความอยากรู้/การกระตุ้น",
    "Intuition: สัญชาตญาณ/คลื่นความคิด",
    "Vitality: ความมีชีวิตชีวา/ความสุข",
    "Intimacy: ความใกล้ชิด/การสร้างชีวิต",
    "Acceptance: การยอมรับ/การเปลี่ยนผ่าน",
    "Inner Truth: ความจริงภายใน/ความลึกลับ",
    "Detail: รายละเอียด/การยอมรับ",
    "Doubt: ความสงสัย/ตรรกะ",
    "Confusion: ความสับสน/การเปิดรับความคิดใหม่",
];

fn gate_keyword(gate: u8) -> &'static str {
    GATE_KEYWORDS[(gate.saturating_sub(1) as usize).min(63)]
}

fn channel_name(channel: Channel) -> (&'static str, &'static str) {
    match channel.gates {
        (1, 8) => ("Inspiration", "แรงบันดาลใจ/รูปแบบชีวิต"),
        (2, 14) => ("The Beat", "จังหวะ/ทิศทางชีวิต"),
        (3, 60) => ("Mutation", "การเปลี่ยนผ่าน/การเริ่มต้นใหม่"),
        (4, 63) => ("Logic", "ตรรกะ/ความเข้าใจ"),
        (5, 15) => ("Rhythm", "จังหวะ/การไหลของชีวิต"),
        (6, 59) => ("Intimacy", "ความใกล้ชิด/การสร้างชีวิต"),
        (7, 31) => ("The Alpha", "การนำทาง/บทบาทผู้นำ"),
        (9, 52) => ("Concentration", "สมาธิ/ความมุ่งมั่น"),
        (10, 20) => ("Awakening", "การตื่นรู้/การมีชีวิตของตัวเอง"),
        (10, 34) => ("Exploration", "การสำรวจ/ทำตามหัวใจ"),
        (10, 57) => ("Perfected Form", "สัญชาตญาณ/การอยู่รอด"),
        (11, 56) => ("Curiosity", "ความอยากรู้/เรื่องเล่า"),
        (12, 22) => ("Openness", "การเปิดใจ/อารมณ์และการแสดงออก"),
        (13, 33) => ("The Prodigal", "ประสบการณ์ชีวิต/การถอยกลับ"),
        (16, 48) => ("Talent", "พรสวรรค์/ทักษะ"),
        (17, 62) => ("Acceptance", "การยอมรับ/รายละเอียด"),
        (18, 58) => ("Judgment", "การปรับปรุง/ความรู้สึกไม่พอใจ"),
        (19, 49) => ("Synthesis", "การรวมกลุ่ม/ความต้องการ"),
        (20, 34) => ("Charisma", "เสน่ห์/การลงมือ"),
        (20, 57) => ("The Brainwave", "ความคิดสร้างสรรค์ฉับพลัน"),
        (21, 45) => ("Money", "การจัดการเงิน/ทรัพยากร"),
        (23, 43) => ("Structuring", "การจัดโครงสร้าง/ความเข้าใจ"),
        (24, 61) => ("Awareness", "การตระหนักรู้/ความลึกลับ"),
        (25, 51) => ("Initiation", "การเริ่มต้น/ความกล้า"),
        (26, 44) => ("Surrender", "การต่อรอง/สัญชาตญาณ"),
        (27, 50) => ("Preservation", "การดูแล/ค่านิยม"),
        (28, 38) => ("Struggle", "การต่อสู้/ความหมาย"),
        (29, 46) => ("Discovery", "การค้นพบ/การมุ่งมั่น"),
        (30, 41) => ("Recognition", "การยอมรับ/จินตนาการ"),
        (32, 54) => ("Transformation", "การเปลี่ยนแปลง/ความทะเยอทะยาน"),
        (34, 57) => ("Power", "พลัง/สัญชาตญาณ"),
        (35, 36) => ("Transitoriness", "การเปลี่ยนแปลง/ประสบการณ์"),
        (37, 40) => ("Community", "ชุมชน/ข้อตกลง"),
        (39, 55) => ("Emoting", "อารมณ์/การกระตุ้น"),
        (42, 53) => ("Maturation", "การเติบโต/การเริ่มต้น"),
        (47, 64) => ("Abstraction", "นามธรรม/ความคิดสร้างสรรค์"),
        _ => ("Unknown channel", "ช่องทางที่ยังไม่ระบุชื่อในตาราง"),
    }
}

fn channel_line(channel: Channel) -> String {
    let (name, meaning) = channel_name(channel);
    format!("{channel} — {name}: {meaning}")
}

fn type_description(hd_type: HdType) -> &'static str {
    match hd_type {
        HdType::Manifestor => {
            "ลงมือได้เองและมีพลังขับเคลื่อนตรง; ต้องแจ้งให้คนรอบข้างทราบก่อนลงมือ; สันติภาพคือจุดหมาย และความโกรธคือสัญญาณเมื่อถูกควบคุม"
        }
        HdType::Generator => {
            "มีพลังงาน Sacral ต่อเนื่องสำหรับงานที่รัก; รอการตอบสนองจากสิ่งรอบตัว; ความพอใจคือสัญญาณว่ามาถูกทาง และความหงุดหงิดคือสัญญาณเมื่อฝืนทำ"
        }
        HdType::ManifestingGenerator => {
            "ตอบสนองแล้วลงมือได้เร็ว ทำหลายอย่างได้ในเวลาเดียวกัน; แจ้งคนอื่นเมื่อจะเปลี่ยนทิศ; ความพอใจและสันติภาพคือสัญญาณสมดุล"
        }
        HdType::Projector => {
            "เป็นผู้นำทาง/ผู้แนะนำที่อ่านพลังงานและศักยภาพของผู้อื่นได้ดี; ไม่ได้ออกแบบมาเพื่อเริ่มงานหรือทำงานหนักต่อเนื่องตลอดวัน; รอการเชิญและการยอมรับ; ความสำเร็จคือสัญญาณบวก และความขมขื่นคือสัญญาณเมื่อไม่ได้รับการมองเห็น"
        }
        HdType::Reflector => {
            "รับและสะท้อนสภาพแวดล้อม; ไม่มีศูนย์กลางที่กำหนดถาวร; ต้องสังเกตสภาพแวดล้อมและรอวัฏจักรจันทร์; ความประหลาดใจคือสัญญาณบวก และความผิดหวังคือสัญญาณเมื่อฝืนอยู่ผิดที่"
        }
    }
}

fn authority_advice(authority: Authority) -> &'static str {
    match authority {
        Authority::Emotional => "รอให้อารมณ์ชัดเจนก่อนตัดสินใจ; อย่าตัดสินใจที่จุดสูงสุดหรือต่ำสุดของคลื่นอารมณ์",
        Authority::Sacral => "ฟังเสียง/ความรู้สึกในท้องและพลังงานที่มีอยู่; ตอบสนองทันทีต่อสิ่งที่อยู่ตรงหน้า",
        Authority::Splenic => "เชื่อสัญชาตญาณแบบแวบแรกที่เงียบและเบา; มักพูดครั้งเดียวแล้วหายไป",
        Authority::Ego => "ฟังเจตจำนงและความต้องการที่แท้จริง; สิ่งที่อยากทำจริงและพร้อมผูกพัน",
        Authority::SelfProjected => "พูดความจริงออกมาเพื่อฟังเสียงของตัวเอง; เลือกคนที่ไว้ใจได้เป็นกระจกสะท้อน",
        Authority::Mental => "ตัดสินใจผ่านการพูดคุยกับคนที่ไว้ใจในสภาพแวดล้อมที่ใช่; ให้เวลากับการประมวลผล",
        Authority::Lunar => "ใช้เวลาวันจันทร์เต็มดวงและสังเกตความรู้สึกในสภาพแวดล้อมที่ต่างกันก่อนตัดสินใจ",
    }
}

fn definition_description(definition: Definition) -> &'static str {
    match definition {
        Definition::None => {
            "ไม่มี definition ถาวร (แบบ Reflector) — รับและสะท้อนสภาพแวดล้อม ต้องรอวงจรจันทร์"
        }
        Definition::Single => {
            "พลังงานไหลต่อเนื่องเป็นวงเดียว — มีความสม่ำเสมอภายใน แต่บางครั้งอาจยึดจุดยืนของตัวเอง"
        }
        Definition::Split => "มีสองส่วนที่ต้องเชื่อมกันผ่านคน/สภาพแวดล้อม — ต้องมีพื้นที่หรือคนที่ช่วยเชื่อม",
        Definition::TripleSplit => "มีสามส่วน — ต้องใช้เครือข่าย/สภาพแวดล้อมที่หลากหลายในการเชื่อม",
        Definition::QuadrupleSplit => "มีสี่ส่วน — ต้องการเวลาและพื้นที่ในการประสาน",
    }
}

fn center_meaning(center: Center) -> &'static str {
    match center {
        Center::Head => "แรงบันดาลใจ/ความกดดันทางความคิด",
        Center::Ajna => "การคิด/การตีความ",
        Center::Throat => "การสื่อสาร/การแสดงออก",
        Center::G => "ตัวตน/ทิศทาง/ความรัก",
        Center::Heart => "เจตจำนง/คุณค่า/คำสัญญา",
        Center::Spleen => "สัญชาตญาณ/สุขภาพ/ความกลัว",
        Center::SolarPlexus => "อารมณ์/ความรู้สึก/จิตวิญญาณ",
        Center::Sacral => "พลังงาน/การทำงาน/การสร้าง",
        Center::Root => "แรงกดดัน/แรงขับ/การต่อสู้",
    }
}

fn center_thai(center: Center) -> &'static str {
    match center {
        Center::Head => "หัว",
        Center::Ajna => "อะจญา",
        Center::Throat => "คอ",
        Center::G => "จี/ตัวตน",
        Center::Heart => "หัวใจ/อีโก้",
        Center::Spleen => "ม้าม",
        Center::SolarPlexus => "สุริยะประสาท",
        Center::Sacral => "แซครัล",
        Center::Root => "ราก",
    }
}

fn center_label(center: Center) -> String {
    format!("{} ({})", center.name(), center_thai(center))
}

fn open_center_advice(center: Center) -> &'static str {
    match center {
        Center::Head => "รับแรงบันดาลใจ/ความกดดันทางความคิดจากผู้อื่น; ไม่จำเป็นต้องมีคำตอบทุกเรื่อง; ให้เวลาเงียบ",
        Center::Ajna => "ใจเปิดกว้าง รับแนวคิดหลายทาง; ระวังความลังเลหรือถูกชักจูง; ใช้ข้อมูลที่ตรวจสอบแล้ว",
        Center::Heart => "ไม่ต้องพิสูจน์คุณค่าตัวเองด้วยการให้สัญญา; ระวังการรับปากเกินตัวเพื่อให้คนยอมรับ",
        Center::Spleen => "ไม่มีสัญญาณความปลอดภัยถาวร; สภาพแวดล้อมมีผลต่อความรู้สึกปลอดภัย; สร้างกิจวัตรที่มั่นคง",
        Center::SolarPlexus => {
            "รับอารมณ์ของผู้อื่นได้ง่าย; อย่าตัดสินใจตอนอารมณ์ขึ้น ๆ ลง ๆ; แยกความรู้สึกของตนจากของผู้อื่น"
        }
        Center::Sacral => {
            "พลังงานไม่ต่อเนื่องแบบ Generator; ต้องพักจริงจัง; เลือกงานที่ทำเป็นช่วงและไม่เปรียบเทียบกับคนอื่น"
        }
        Center::Root => "รับความเร่งรีบ/แรงกดดันจากภายนอก; ฝึกหายใจ ผ่อนคลาย และไม่รีบทำตามจังหวะของคนอื่น",
        Center::Throat => "การสื่อสารเปิดรับอิทธิพลจากผู้อื่น; ระวังการพูดเพื่อเอาอกเอาใจหรือเรียกร้องความสนใจ",
        Center::G => "ตัวตนเปิดรับการเปลี่ยนแปลงตามสภาพแวดล้อม; ค้นหาทิศทางผ่านประสบการณ์และการเคลื่อนไหว",
    }
}

fn profile_line(line: u8) -> &'static str {
    match line {
        1 => "Investigator — ต้องการข้อมูล/รากฐานที่มั่นคง และชอบศึกษาลึก",
        2 => "Hermit — ต้องมีเวลาเงียบและทำงานในสิ่งที่ถนัด; คนอื่นเห็นคุณค่าจากการถูกเรียก",
        3 => "Experimenter — เรียนรู้จากการลองผิดลองถูก; ผ่านประสบการณ์จริงมากกว่าทฤษฎี",
        4 => "Networker/Opportunist — โอกาสและความสำเร็จมาจากเครือข่าย ความสัมพันธ์ และคนที่ไว้ใจ",
        5 => "Heretic/Generalist — มองเห็นทางออกและให้คำแนะนำที่ใช้ได้จริง; อาจถูกคาดหวังให้แก้ปัญหา",
        6 => "Role Model — ผ่านประสบการณ์แล้วกลายเป็นแบบอย่าง; ชีวิตแบ่งเป็นช่วง ๆ",
        _ => "เส้นโปรไฟล์ที่ยังไม่ระบุ",
    }
}

fn profile_phase(profile: (u8, u8), age: Option<f64>) -> Option<String> {
    if !profile.1.eq(&6) {
        return None;
    }
    Some(match age {
        Some(age) if age < 30.0 => "ช่วง 0–30 ของเส้น 6: อยู่บนดาดฟ้า ทดลองกับชีวิตและเรียนรู้จากประสบการณ์ตรง".to_string(),
        Some(age) if age < 50.0 => "ช่วง 30–50 ของเส้น 6: กำลังก้าวลงจากดาดฟ้า ใคร่ครวญและสังเคราะห์ประสบการณ์; อาจอยากเลือกคน/งานน้อยลงแต่ลึกขึ้น".to_string(),
        Some(_) => "ช่วง 50+ ของเส้น 6: บทบาทแบบอย่างที่คนอื่นเชื่อถือและมาขอคำแนะนำ".to_string(),
        None => "เส้น 6 มีสามช่วง: 0–30 อยู่บนดาดฟ้า, 30–50 ใคร่ครวญ/ก้าวลง, 50+ เป็นแบบอย่าง".to_string(),
    })
}

fn age_at(chart: &HumanDesignChart, now: Moment) -> Option<f64> {
    let days = now.jd_ut() - chart.moment.jd_ut();
    (days >= 0.0).then_some(days / 365.2425)
}

fn cross_geometry_text(chart: &HumanDesignChart) -> &'static str {
    match chart.cross.geometry {
        crate::human_design::CrossGeometry::RightAngle => {
            "เส้นทางชีวิต آموزندهจากประสบการณ์ส่วนตัวและความสัมพันธ์กับผู้อื่น (ชะตาชีวิตส่วนตัว)"
        }
        crate::human_design::CrossGeometry::Juxtaposition => {
            "เส้นทางเฉพาะตัว/ชะตาคงที่ ต้องเดินตามแนวทางของตัวเอง"
        }
        crate::human_design::CrossGeometry::LeftAngle => "เส้นทางที่เชื่อมกับผู้อื่นและส่วนรวม",
    }
}

/// Interpret a natal Human Design chart.
pub fn interpret_human_design(chart: &HumanDesignChart, now: Option<Moment>) -> Interpretation {
    let mut out = Interpretation::new("Human Design");
    let mut type_section = vec![
        format!(
            "Type: {} — {}",
            chart.hd_type.name(),
            type_description(chart.hd_type)
        ),
        format!(
            "กลยุทธ์: {} — {}",
            chart.hd_type.strategy(),
            match chart.hd_type {
                HdType::Manifestor => "แจ้งคนอื่นก่อนลงมือ",
                HdType::Generator => "รอ respond แล้วลงมือ",
                HdType::ManifestingGenerator => "รอ respond แล้วแจ้ง",
                HdType::Projector => "รอการเชิญและการยอมรับ",
                HdType::Reflector => "รอวงจรจันทร์",
            }
        ),
        format!(
            "Signature: {} | Not-self: {}",
            chart.signature(),
            chart.not_self_theme()
        ),
        format!(
            "Definition: {} — {}",
            chart.definition.name(),
            definition_description(chart.definition)
        ),
    ];
    if let Some(now) = now {
        if let Some(age) = age_at(chart, now) {
            if let Some(phase) = profile_phase(chart.profile, Some(age)) {
                type_section.push(format!("อายุประมาณ {age:.1} ปี — {phase}"));
            }
        }
    }
    out.section("ประเภท กลยุทธ์ และ Definition", type_section);

    out.section(
        "อำนาจการตัดสินใจ (Authority)",
        vec![format!(
            "Authority: {} — {}",
            chart.authority.name(),
            authority_advice(chart.authority)
        )],
    );

    let mut profile = vec![
        format!("Profile: {}/{}", chart.profile.0, chart.profile.1),
        format!("เส้น {}: {}", chart.profile.0, profile_line(chart.profile.0)),
        format!("เส้น {}: {}", chart.profile.1, profile_line(chart.profile.1)),
    ];
    if let Some(phase) = profile_phase(chart.profile, now.and_then(|now| age_at(chart, now))) {
        profile.push(phase);
    }
    out.section("โปรไฟล์ (Profile)", profile);

    let defined: Vec<String> = chart
        .defined_centers
        .iter()
        .map(|center| format!("{} — {}", center_label(*center), center_meaning(*center)))
        .collect();
    let mut centers = vec![if defined.is_empty() {
        "ไม่มีศูนย์ที่กำหนด)".to_string()
    } else {
        format!("ศูนย์ที่กำหนด: {}", defined.join("; "))
    }];
    centers.push(format!(
        "ศูนย์ที่เปิด ({}): {}",
        chart.open_centers.len(),
        chart
            .open_centers
            .iter()
            .map(|center| center_label(*center))
            .collect::<Vec<_>>()
            .join(", ")
    ));
    for center in &chart.open_centers {
        centers.push(format!(
            "{} — {}",
            center_label(*center),
            open_center_advice(*center)
        ));
    }
    out.section("ศูนย์พลังงาน (Centers)", centers);

    let mut channels = Vec::new();
    if chart.channels.is_empty() {
        channels.push("ไม่มีช่องทางที่กำหนด (ศูนย์ทั้งหมดเปิด)".to_string());
    } else {
        for channel in &chart.channels {
            channels.push(channel_line(*channel));
        }
    }
    channels.push(format!(
        "ประตูที่เปิดใช้งาน ({}): {}",
        chart.active_gates.len(),
        chart
            .active_gates
            .iter()
            .map(|gate| gate.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    ));
    out.section("ช่องทางและประตู", channels);

    let mut cross = Vec::new();
    cross.push(
        "Incarnation Cross คือ 'แกนทิศทางชีวิต' ใน Human Design — คำนวณจากประตูของ Sun และ Earth ทั้งด้านที่รู้ตัว (Personality) และไม่รู้ตัว (Design); เป็นหัวข้อของบทเรียนและทิศทางชีวิต ไม่ใช่คำทำนายตายตัว".to_string(),
    );
    cross.push(format!(
        "ประเภท Cross: {} — {}",
        chart.cross.geometry.name(),
        cross_geometry_text(chart)
    ));
    cross.push(format!(
        "รหัส Cross: {}/{} | {}/{} — อ่านว่า Personality Sun = {}, Personality Earth = {}, Design Sun = {}, Design Earth = {}",
        chart.cross.personality_sun.gate,
        chart.cross.personality_earth.gate,
        chart.cross.design_sun.gate,
        chart.cross.design_earth.gate,
        chart.cross.personality_sun.gate,
        chart.cross.personality_earth.gate,
        chart.cross.design_sun.gate,
        chart.cross.design_earth.gate
    ));
    cross.push(
        "ความหมายของคู่ Sun/Earth: Sun = เจตจำนง/ตัวตนที่แสดงออก; Earth = สิ่งที่ค้ำจุนและสร้างสมดุลให้ Sun"
            .to_string(),
    );
    cross.push(format!(
        "Personality Sun = ประตู {} — {}",
        chart.cross.personality_sun.gate,
        gate_keyword(chart.cross.personality_sun.gate)
    ));
    cross.push(format!(
        "Personality Earth = ประตู {} — {}",
        chart.cross.personality_earth.gate,
        gate_keyword(chart.cross.personality_earth.gate)
    ));
    cross.push(format!(
        "Design Sun = ประตู {} — {}",
        chart.cross.design_sun.gate,
        gate_keyword(chart.cross.design_sun.gate)
    ));
    cross.push(format!(
        "Design Earth = ประตู {} — {}",
        chart.cross.design_earth.gate,
        gate_keyword(chart.cross.design_earth.gate)
    ));
    cross.push(
        "วิธีอ่านแบบง่าย: อ่านประตูทั้งสี่ข้างบนว่าเป็นบทบาท/คุณภาพชีวิตที่คุณมีติดตัว; แกนนี้ช่วยอธิบาย 'แนวทางชีวิต' ไม่ได้กำหนดทุกอย่าง".to_string(),
    );
    out.section("Incarnation Cross (แกนทิศทางชีวิต)", cross);

    let mut advice = Vec::new();
    advice.push(format!(
        "ใช้กลยุทธ์ {} — เป้าหมายคือ {}",
        chart.hd_type.strategy(),
        chart.hd_type.signature()
    ));
    advice.push(format!(
        "ตัดสินใจตาม Authority {}: {}",
        chart.authority.name(),
        authority_advice(chart.authority)
    ));
    if chart.open_centers.contains(&Center::Sacral) {
        advice.push("Sacral เปิด: พักให้เป็นและอย่าวัดคุณค่าด้วยปริมาณงานต่อเนื่อง".to_string());
    }
    if chart.open_centers.contains(&Center::SolarPlexus) {
        advice.push(
            "Solar Plexus เปิด: ระวังการรับอารมณ์คนอื่นมาเป็นของตัวเอง และไม่ใช้ความกดดันนั้นตัดสินใจ".to_string(),
        );
    }
    if chart.open_centers.contains(&Center::Root) {
        advice.push("Root เปิด: ระวังความเร่งรีบที่รับมาจากภายนอก; ฝึกผ่อนคลายก่อนตอบสนอง".to_string());
    }
    if chart.profile.0 == 4 || chart.profile.1 == 4 {
        advice.push("เส้น 4: โอกาสสำคัญมักมาจากเครือข่ายและคนที่ไว้ใจ — ดูแลความสัมพันธ์ระยะยาว".to_string());
    }
    if chart.profile.1 == 6 {
        advice
            .push("เส้น 6: ให้เวลากับการใคร่ครวญประสบการณ์; ช่วง 30–50 เป็นการเปลี่ยนผ่านที่สำคัญ".to_string());
    }
    out.section("ข้อเสนอแนะจาก Human Design", advice);

    match chart.hd_type {
        HdType::Projector => {
            out.theme(Theme::Guidance, "Projector");
        }
        HdType::Manifestor => {
            out.theme(Theme::Leadership, "Manifestor");
        }
        HdType::Generator => {
            out.theme(Theme::Creativity, "Generator");
        }
        HdType::ManifestingGenerator => {
            out.theme(Theme::Creativity, "Manifesting Generator");
        }
        HdType::Reflector => {
            out.theme(Theme::Intuition, "Reflector");
        }
    }
    if chart.authority == Authority::SelfProjected {
        out.theme(Theme::Communication, "Self-Projected Authority");
    }
    if chart
        .channels
        .iter()
        .any(|channel| channel.gates == (7, 31))
    {
        out.theme(Theme::Leadership, "ช่องทาง 7–31 The Alpha");
        out.theme(Theme::Guidance, "ช่องทาง 7–31 The Alpha");
    }
    if chart.open_centers.contains(&Center::Sacral) {
        out.theme(Theme::Rest, "Sacral เปิด");
    }
    if chart.open_centers.contains(&Center::Root) {
        out.theme(Theme::Pressure, "Root เปิด");
    }
    if chart.profile.0 == 4 || chart.profile.1 == 4 {
        out.theme(Theme::Community, "โพรไฟล์มีเส้น 4");
    }
    if chart.profile.1 == 6 {
        out.theme(Theme::Teaching, "โพรไฟล์มีเส้น 6 (Role Model)");
    }
    out
}

/// Interpret a structural Human Design composite.
pub fn interpret_hd_composite(
    a: &HumanDesignChart,
    b: &HumanDesignChart,
    composite: &HdCompositeChart,
) -> Interpretation {
    let mut out = Interpretation::new("Human Design Composite");
    out.section(
        "ประเภทและศูนย์ของ Composite",
        vec![
            format!(
                "Person A: {} {}/{}; Person B: {} {}/{}",
                a.hd_type.name(),
                a.profile.0,
                a.profile.1,
                b.hd_type.name(),
                b.profile.0,
                b.profile.1
            ),
            format!(
                "Combined type: {} — {}",
                composite.hd_type.name(),
                type_description(composite.hd_type)
            ),
            format!(
                "Combined authority: {} — {}",
                composite.authority.name(),
                authority_advice(composite.authority)
            ),
            format!(
                "Combined definition: {} — {}",
                composite.definition.name(),
                definition_description(composite.definition)
            ),
            format!(
                "Defined centers: {}; open centers: {}",
                composite
                    .defined_centers
                    .iter()
                    .map(|center| center_label(*center))
                    .collect::<Vec<_>>()
                    .join(", "),
                composite
                    .open_centers
                    .iter()
                    .map(|center| center_label(*center))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        ],
    );

    let mut channels = Vec::new();
    if composite.channels.is_empty() {
        channels.push("ไม่มีช่องทางที่กำหนดร่วมกัน".to_string());
    } else {
        for channel in &composite.channels {
            let origin = if !a.channels.contains(channel) && !b.channels.contains(channel) {
                "เกิดจากการรวมกัน"
            } else if a.channels.contains(channel) && b.channels.contains(channel) {
                "มีในทั้งสองคน"
            } else {
                "มีในคนใดคนหนึ่ง"
            };
            channels.push(format!("{} [{origin}]", channel_line(*channel)));
        }
    }
    channels.push(
        "composite นี้เป็น structural: ยังไม่จำแนก electromagnetic/companionship/compromise channels"
            .to_string(),
    );
    channels.push("ไม่ใช้เป็นคำตัดสินความเข้ากันได้ของความสัมพันธ์โดยลำพัง".to_string());
    out.section("ช่องทางและข้อจำกัดของ Composite", channels);

    if composite
        .channels
        .iter()
        .any(|channel| channel.gates == (7, 31))
    {
        out.theme(Theme::Leadership, "7–31 ปรากฏใน composite");
    }
    if composite
        .channels
        .iter()
        .any(|channel| channel.gates == (5, 15) || channel.gates == (10, 20))
    {
        out.theme(Theme::Independence, "มีช่องทางที่เกี่ยวกับจังหวะ/ตัวตนใน composite");
    }
    if composite
        .channels
        .iter()
        .any(|channel| channel.gates == (37, 40) || channel.gates == (6, 59))
    {
        out.theme(Theme::Relationship, "มีช่องทางด้านความสัมพันธ์/ชุมชนใน composite");
    }
    out
}

/// Interpret a Human Design transit overlay.
pub fn interpret_hd_transit(natal: &HumanDesignChart, overlay: &HdTransitChart) -> Interpretation {
    let mut out = Interpretation::new("Human Design Transit Overlay");
    let mut channels = Vec::new();
    if overlay.new_channels.is_empty() {
        channels.push("Transit นี้ไม่ได้สร้างช่องทางใหม่ที่ครบวงจร".to_string());
    } else {
        for channel in &overlay.new_channels {
            channels.push(format!(
                "{} [ช่องทางชั่วคราวจาก transit]",
                channel_line(*channel)
            ));
        }
    }
    let defined: Vec<String> = overlay
        .transit_defined_centers
        .iter()
        .map(|center| format!("{} — {}", center_label(*center), center_meaning(*center)))
        .collect();
    channels.push(format!(
        "ศูนย์ที่ถูกกำหนดเพิ่มจาก transit ({}): {}",
        overlay.transit_defined_centers.len(),
        if defined.is_empty() {
            "ไม่มี".to_string()
        } else {
            defined.join("; ")
        }
    ));
    channels.push(format!(
        "Combined type/authority/definition: {} / {} / {}",
        overlay.combined_type.name(),
        overlay.combined_authority.name(),
        overlay.combined_definition.name()
    ));
    channels.push(format!(
        "ประตูที่ transit เปิด: {}",
        overlay
            .transit_gates
            .iter()
            .map(|gate| gate.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    ));
    channels.push(format!(
        "Baseline natal: {} {}/{} — transit เป็นเพียงการเพิ่ม gates ชั่วคราว ไม่ได้เปลี่ยนดวงเกิด",
        natal.hd_type.name(),
        natal.profile.0,
        natal.profile.1
    ));
    out.section("Transit overlay", channels);
    out.section(
        "ข้อเสนอแนะจาก HD Transit",
        vec![
            "ช่องทาง/ศูนย์ที่ transit เปิดเพิ่มเป็นช่วงชั่วคราว: ใช้สังเกตประสบการณ์ แต่ไม่ต้องเปลี่ยนอัตลักษณ์ถาวรตามนั้น".to_string(),
            "ถ้า transit ทำให้ศูนย์ที่โดยปกติเปิดอยู่ถูกกำหนดชั่วคราว อาจรู้สึกมีพลังงาน/ความกดดันเพิ่ม; พักและสังเกตก่อนตัดสินใจ".to_string(),
            "การตัดสินใจยังคงใช้ Authority ของดวงเกิด ไม่ใช่พลังงานชั่วคราวของ transit".to_string(),
        ],
    );
    for center in &overlay.transit_defined_centers {
        match center {
            Center::Sacral => out.theme(Theme::Creativity, "transit กำหนด Sacral ชั่วคราว"),
            Center::Heart => out.theme(Theme::Structure, "transit กำหนด Heart ชั่วคราว"),
            Center::SolarPlexus => {
                out.theme(Theme::Relationship, "transit กำหนด Solar Plexus ชั่วคราว")
            }
            Center::Spleen => out.theme(Theme::Intuition, "transit กำหนด Spleen ชั่วคราว"),
            Center::Root => out.theme(Theme::Pressure, "transit กำหนด Root ชั่วคราว"),
            Center::Head | Center::Ajna => {
                out.theme(Theme::Research, "transit กำหนด Head/Ajna ชั่วคราว")
            }
            Center::Throat => out.theme(Theme::Communication, "transit กำหนด Throat ชั่วคราว"),
            Center::G => out.theme(Theme::Independence, "transit กำหนด G ชั่วคราว"),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::human_design::{compute_composite, compute_human_design, compute_transit_overlay};

    fn natal() -> HumanDesignChart {
        compute_human_design(Moment::parse("1992-08-08 16:49 +07:00", 0).unwrap()).unwrap()
    }

    #[test]
    fn interprets_known_natal_chart() {
        let chart = natal();
        let reading = interpret_human_design(
            &chart,
            Some(Moment::parse("2026-12-15 12:00 +07:00", 0).unwrap()),
        );
        let text = reading.render();
        assert_eq!(reading.system, "Human Design");
        assert!(text.contains("Projector"), "{text}");
        assert!(text.contains("Self-Projected"), "{text}");
        assert!(text.contains("4/6"), "{text}");
        assert!(text.contains("The Alpha"), "{text}");
        assert!(text.contains("Sacral เปิด"), "{text}");
        assert!(text.contains("30–50"), "{text}");
        assert!(text.contains("Incarnation Cross (แกนทิศทางชีวิต)"), "{text}");
        assert!(text.contains("รหัส Cross: 7/13 | 2/1"), "{text}");
        assert!(text.contains("Personality Sun = ประตู 7"), "{text}");
        assert!(!reading.sections.is_empty());
    }

    #[test]
    fn interprets_composite_and_transit() {
        let a = natal();
        let b = compute_human_design(Moment::parse("1990-05-15 14:30 +07:00", 0).unwrap()).unwrap();
        let composite = compute_composite(&a, &b);
        let reading = interpret_hd_composite(&a, &b, &composite);
        let text = reading.render();
        assert!(text.contains("Composite"), "{text}");
        assert!(text.contains("Combined type"), "{text}");
        assert!(!reading.sections.is_empty());

        let overlay =
            compute_transit_overlay(&a, Moment::parse("2026-12-15 12:00 +07:00", 0).unwrap());
        let reading = interpret_hd_transit(&a, &overlay);
        let text = reading.render();
        assert!(text.contains("Transit Overlay"), "{text}");
        assert!(text.contains("Sacral"), "{text}");
        assert!(!reading.sections.is_empty());
    }
}
