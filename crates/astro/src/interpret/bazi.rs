use super::{Interpretation, Theme};
use crate::bazi::{BaziChart, Element, Interaction, InteractionKind, TenGod};
use crate::time::Moment;

const PILLAR_LABELS: [&str; 4] = ["Year", "Month", "Day", "Hour"];
const TEN_GOD_ORDER: [TenGod; 10] = [
    TenGod::Friend,
    TenGod::RobWealth,
    TenGod::EatingGod,
    TenGod::HurtingOfficer,
    TenGod::IndirectWealth,
    TenGod::DirectWealth,
    TenGod::SevenKillings,
    TenGod::DirectOfficer,
    TenGod::IndirectResource,
    TenGod::DirectResource,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StrengthLabel {
    Weak,
    Balanced,
    Strong,
}

impl StrengthLabel {
    fn thai(self) -> &'static str {
        match self {
            StrengthLabel::Weak => "อ่อน",
            StrengthLabel::Balanced => "สมดุล",
            StrengthLabel::Strong => "แข็ง",
        }
    }
}

struct Strength {
    score: f64,
    label: StrengthLabel,
    has_root: bool,
    month_element: Element,
}

fn weight(dm: Element, element: Element) -> f64 {
    if element == dm {
        1.0
    } else if element == dm.generated_by() {
        0.8
    } else if element == dm.generates() {
        -0.5
    } else if element == dm.controls() {
        -0.4
    } else {
        -0.7
    }
}

/// A deliberately simple balance heuristic. It counts visible stems, hidden
/// stems (main qi with weight 1, the rest 0.5) and the month branch's seasonal
/// element. It is a rule of thumb for interpretation, not a classical score.
fn assess_strength(chart: &BaziChart) -> Strength {
    let dm = chart.day_master.element();
    let resource = dm.generated_by();
    let month_element = chart.pillars[1].branch.element();
    let mut score = 0.0;
    let season = if month_element == dm {
        1.5
    } else if month_element == resource {
        0.8
    } else if month_element == dm.generates() {
        -0.6
    } else if month_element == dm.controls() {
        -0.8
    } else {
        -1.2
    };
    score += season;
    for pillar in &chart.pillars {
        score += weight(dm, pillar.stem.element());
        for (index, stem) in pillar.branch.hidden_stems().iter().enumerate() {
            let branch_weight = if index == 0 { 1.0 } else { 0.5 };
            score += weight(dm, stem.element()) * branch_weight;
        }
    }
    let has_root = chart.pillars.iter().any(|pillar| {
        pillar
            .branch
            .hidden_stems()
            .iter()
            .any(|s| s.element() == dm)
    });
    let label = if score > 1.5 {
        StrengthLabel::Strong
    } else if score < -1.0 {
        StrengthLabel::Weak
    } else {
        StrengthLabel::Balanced
    };
    Strength {
        score,
        label,
        has_root,
        month_element,
    }
}

fn ten_god_description(god: TenGod) -> &'static str {
    match god {
        TenGod::Friend => "ความเป็นตัวของตัวเองสูง มีเพื่อนหรือคู่แข่งที่ช่วยผลักดัน; ระวังความดื้อหรือยึดมุมมองเดียว",
        TenGod::RobWealth => {
            "กล้าได้กล้าเสีย ชอบแข่งขันและบริหารทรัพยากรร่วมกับผู้อื่น; ระวังการตัดสินใจหุนหันหรือใช้จ่ายเกิน"
        }
        TenGod::EatingGod => {
            "ความคิดสร้างสรรค์ การสื่อสาร การสอน ฝีมือ และความสุขจากสิ่งที่ทำ; ระวังทำหลายอย่างจนกระจาย"
        }
        TenGod::HurtingOfficer => {
            "แสดงออกเฉียบแหลม คิดนอกกรอบ มีวาทศิลป์; ระวังคำพูดที่รุนแรงหรือต่อต้านเกินจำเป็น"
        }
        TenGod::IndirectWealth => {
            "มองเห็นโอกาสและเครือข่ายทางทรัพย์ กล้าลงทุนหรือ diversified; ระวังความผันผวนและวินัยการเงิน"
        }
        TenGod::DirectWealth => {
            "ให้ความสำคัญกับความมั่นคง ทรัพย์สิน และความรับผิดชอบต่อครอบครัว; ระวังทำงานหนักเกินไปเพื่อความมั่นคง"
        }
        TenGod::SevenKillings => {
            "ทนแรงกดดันได้ดี กล้าเผชิญการแข่งขันและแก้วิกฤต; ระวังความเครียด การปะทะกับอำนาจ และการแบกภาระเกินตัว"
        }
        TenGod::DirectOfficer => {
            "มีวินัย รับผิดชอบ ใส่ใจชื่อเสียงและกฎเกณฑ์; ระวังความตึงเครียดหรือ rigidity เมื่อถูกควบคุม"
        }
        TenGod::IndirectResource => {
            "สัญชาตญาณดี เรียนจากประสบการณ์และ mentors แบบนอกกรอบ; ระวังคิดมากหรือหลบเลี่ยงการลงมือ"
        }
        TenGod::DirectResource => {
            "ให้คุณค่ากับการเรียนรู้ ใบรับรอง ครู และการสนับสนุนจากครอบครัว; ระวังพึ่งพาภายนอกมากเกิน"
        }
    }
}

fn element_meaning(element: Element) -> &'static str {
    match element {
        Element::Wood => "การเติบโต การวางแผน การเรียนรู้ และการสนับสนุน",
        Element::Fire => "การแสดงออก ความอบอุ่น การมองเห็น และความมีชีวิตชีวา",
        Element::Earth => "ความมั่นคง การดูแล ความต่อเนื่อง และการตั้งรกราก",
        Element::Metal => "ระเบียบ มาตรฐาน คุณค่า และการตัดสินใจ",
        Element::Water => "ปัญญา ความยืดหยุ่น การไหลของชีวิต และการฟังภายใน",
    }
}

fn element_practice(element: Element) -> &'static str {
    match element {
        Element::Wood => "เรียนรู้/อ่าน/เขียน หา mentor และลงทุนกับทักษะระยะยาว",
        Element::Fire => "แสดงผลงาน พบปะผู้คน และทำงานที่จุดประกายความมีชีวิตชีวา",
        Element::Earth => "สร้าง routine ดูแลร่างกาย และทำงานให้เป็นระบบ",
        Element::Metal => "วางมาตรฐาน จัดระเบียบ และตัดสิ่งที่ไม่จำเป็นออก",
        Element::Water => "พักผ่อน ทำสมาธิ และยอมรับความยืดหยุ่นของแผน",
    }
}

fn element_english_thai(element: Element) -> String {
    format!("{} ({})", element.english(), element.thai())
}

fn ten_god_index(god: TenGod) -> usize {
    TEN_GOD_ORDER
        .iter()
        .position(|candidate| *candidate == god)
        .unwrap_or(0)
}

fn ten_god_counts(chart: &BaziChart) -> [usize; 10] {
    let mut counts = [0usize; 10];
    for stem in chart.pillars.iter().map(|pillar| pillar.stem) {
        counts[ten_god_index(chart.ten_god_of(stem))] += 1;
    }
    for index in 0..4 {
        for god in chart.hidden_ten_gods(index) {
            counts[ten_god_index(god)] += 1;
        }
    }
    counts
}

fn ten_god_totals(counts: &[usize; 10]) -> String {
    TEN_GOD_ORDER
        .iter()
        .zip(counts.iter())
        .filter(|(_, count)| **count > 0)
        .map(|(god, count)| format!("{} {}", god.english(), count))
        .collect::<Vec<_>>()
        .join(", ")
}

fn top_ten_gods(counts: &[usize; 10]) -> Vec<(TenGod, usize)> {
    let mut gods: Vec<(TenGod, usize)> = TEN_GOD_ORDER
        .iter()
        .zip(counts.iter())
        .map(|(god, count)| (*god, *count))
        .filter(|(_, count)| *count > 0)
        .collect();
    gods.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then(ten_god_index(a.0).cmp(&ten_god_index(b.0)))
    });
    gods
}

fn interaction_description(interaction: &Interaction) -> String {
    let pillars = interaction
        .pillar_indices
        .iter()
        .map(|index| PILLAR_LABELS.get(*index).copied().unwrap_or("?"))
        .collect::<Vec<_>>()
        .join(" + ");
    let meaning = match interaction.kind {
        InteractionKind::StemCombination => "แรงรวม/พันธะระหว่างบทบาท — มีโอกาสและข้อผูกพันที่ต้องบริหารให้ชัด",
        InteractionKind::StemClash => "แรงปะทะระหว่างบทบาท — ต้องบริหารจังหวะการพูด อำนาจ และการแสดงออก",
        InteractionKind::BranchClash => "การเคลื่อนย้าย เปลี่ยนแปลง หรือความไม่นิ่งในเรื่องที่เกี่ยวข้อง",
        InteractionKind::BranchSixHarmony => "ความร่วมมือ/การประสานที่ช่วยให้เรื่องที่เกี่ยวข้องไปกันได้ง่ายขึ้น",
        InteractionKind::BranchThreeHarmony => {
            "พลังธาตุรวมกลุ่ม — จุดแข็งด้านความต่อเนื่องและวัฒนธรรมการทำงาน"
        }
        InteractionKind::BranchDirectionalMeeting => "พลังธาตุรวมกลุ่มตามฤดูกาล — แนวโน้มจุดแข็งที่เด่นชัด",
        InteractionKind::BranchHarm => "แรงเสียดทานเล็กน้อย/ความไม่ลงตัวที่ต้องใช้การเจรจาและความอดทน",
        InteractionKind::BranchDestruction => "แรงกัดกร่อน/ความขัดแย้งแฝงที่ควรระวังไม่ให้สะสม",
    };
    let element = interaction
        .element
        .map(|element| format!(" → {}", element_english_thai(element)))
        .unwrap_or_default();
    format!(
        "{} ({}) [{pillars}] {}: {meaning}{element}",
        interaction.kind.chinese(),
        interaction.kind.name(),
        interaction.label
    )
}

fn date_from_jd(jd: f64, offset_minutes: i32) -> String {
    let date = crate::time::CivilDateTime::from_jd(jd + offset_minutes as f64 / 1440.0);
    format!("{:04}-{:02}-{:02}", date.year, date.month, date.day)
}

fn format_luck_pillar(chart: &BaziChart, index: usize, luck: &crate::bazi::LuckCycles) -> String {
    let cycle = &luck.pillars[index];
    let stem_god = chart.ten_god_of(cycle.pillar.stem);
    let branch_element = cycle.pillar.branch.element();
    format!(
        "รอบที่ {}: {} ({:.1}–{:.1} ปี, ~{}): stem เป็น {} — {}; กิ่งหลักเป็น {}",
        index + 1,
        cycle.pillar,
        cycle.start_age,
        cycle.end_age,
        date_from_jd(cycle.start_jd, chart.moment.offset_minutes()),
        stem_god,
        ten_god_short(stem_god),
        element_english_thai(branch_element)
    )
}

fn ten_god_short(god: TenGod) -> &'static str {
    match god {
        TenGod::Friend => "ตัวตน/เพื่อน",
        TenGod::RobWealth => "แข่งขัน/ทรัพย์",
        TenGod::EatingGod => "สร้างสรรค์/แสดงออก",
        TenGod::HurtingOfficer => "เฉียบแหลม/ต่อต้าน",
        TenGod::IndirectWealth => "โอกาสทางทรัพย์",
        TenGod::DirectWealth => "ความมั่นคงทางทรัพย์",
        TenGod::SevenKillings => "แรงกดดัน/ความกล้า",
        TenGod::DirectOfficer => "วินัย/ชื่อเสียง",
        TenGod::IndirectResource => "สัญชาตญาณ/การเรียนรู้",
        TenGod::DirectResource => "การสนับสนุน/การศึกษา",
    }
}

/// Interpret a BaZi chart. `now` is used only to locate the current ten-year
/// luck cycle; the natal reading itself is independent of the current date.
pub fn interpret_bazi(chart: &BaziChart, now: Option<Moment>) -> Interpretation {
    let dm = chart.day_master.element();
    let strength = assess_strength(chart);
    let counts = ten_god_counts(chart);
    let ranked = top_ten_gods(&counts);
    let mut out = Interpretation::new("BaZi (八字)");

    let polarity = chart.day_master.polarity();
    let mut core = vec![format!(
        "Day Master: {} {} ({}) — {}",
        chart.day_master.chinese(),
        chart.day_master.english(),
        chart.day_master.element().english(),
        element_meaning(dm)
    )];
    core.push(format!(
        "น้ำหนักธาตุโดยประมาณ: {} (คะแนน {:.1}; เกณฑ์ -1.0 ถึง +1.5 = สมดุล){}",
        strength.label.thai(),
        strength.score,
        if strength.has_root {
            " และมีธาตุเดียวกันเป็นรากในกิ่ง"
        } else {
            " และไม่มีธาตุเดียวกันเป็นรากในกิ่ง"
        }
    ));
    core.push(format!(
        "เกิดเดือน {} (ธาตุ {}): ฤดูกาล{} — {}",
        chart.pillars[1].branch.english(),
        element_english_thai(strength.month_element),
        if matches!(
            (dm, strength.month_element),
            (day_master, month) if month == day_master || month == day_master.generated_by()
        ) {
            "สนับสนุน"
        } else {
            "ไม่ได้สนับสนุน"
        },
        "การประเมินนี้เป็นเกณฑ์สมดุลแบบง่ายในโค้ด"
    ));
    core.push(format!(
        "ขั้ว (Polarity): {} — {}",
        polarity,
        if matches!(polarity, crate::bazi::Polarity::Yang) {
            "แสดงออกตรงไปตรงมา มองเห็นภาพรวมได้ง่าย"
        } else {
            "รับรู้ละเอียด อ่อนโยน และทำงานเบื้องหลังได้ดี"
        }
    ));
    out.section("แกนตัวตน (Day Master)", core);

    let resource = dm.generated_by();
    let mut balance = vec![format!(
        "ธาตุที่ปรากฏ (8 ตัวอักษร): Wood {}, Fire {}, Earth {}, Metal {}, Water {}",
        chart.element_counts[Element::Wood.index()],
        chart.element_counts[Element::Fire.index()],
        chart.element_counts[Element::Earth.index()],
        chart.element_counts[Element::Metal.index()],
        chart.element_counts[Element::Water.index()]
    )];
    balance.push(format!(
        "ธาตุจาก hidden stems: Wood {}, Fire {}, Earth {}, Metal {}, Water {}",
        chart.hidden_element_counts[Element::Wood.index()],
        chart.hidden_element_counts[Element::Fire.index()],
        chart.hidden_element_counts[Element::Earth.index()],
        chart.hidden_element_counts[Element::Metal.index()],
        chart.hidden_element_counts[Element::Water.index()]
    ));
    let (needed, balance_advice) = match strength.label {
        StrengthLabel::Weak => (
            vec![resource, dm],
            "แนวโน้มอ่อน: ควรเสริมธาตุที่ให้การสนับสนุนและธาตุเดียวกัน เพื่อเพิ่มความมั่นใจและลดการแบกภาระคนเดียว"
                .to_string(),
        ),
        StrengthLabel::Strong => (
            vec![dm.generates(), dm.controls()],
            "แนวโน้มแข็ง: ควรใช้พลังผ่านการสร้างผลงานและความรับผิดชอบ ไม่ปล่อยให้กลายเป็นการแข็งกร้าว"
                .to_string(),
        ),
        StrengthLabel::Balanced => (
            vec![],
            "แนวโน้มสมดุล: รักษาจังหวะชีวิตและเสริมธาตุที่ขาดตามฤดูกาล".to_string(),
        ),
    };
    if needed.is_empty() {
        let lowest = Element::ALL
            .iter()
            .copied()
            .min_by_key(|element| chart.element_counts[element.index()]);
        if let Some(lowest) = lowest {
            balance.push(format!(
                "ธาตุที่ปรากฏน้อยที่สุด: {} — {}; {}",
                element_english_thai(lowest),
                element_meaning(lowest),
                element_practice(lowest)
            ));
        }
    } else {
        for element in &needed {
            balance.push(format!(
                "ธาตุที่ควรเสริม: {} — {}; {}",
                element_english_thai(*element),
                element_meaning(*element),
                element_practice(*element)
            ));
        }
    }
    balance.push(balance_advice);
    out.section("ธาตุและสมดุล", balance);

    let mut gods = vec![format!(
        "Ten Gods (นับจาก stem + hidden stems): {}",
        ten_god_totals(&counts)
    )];
    if ranked.is_empty() {
        gods.push("ไม่พบ Ten Gods ที่มีน้ำหนักชัดเจน".to_string());
    } else {
        for (god, count) in ranked.iter().take(2) {
            gods.push(format!(
                "เด่น: {} ({}) ×{} — {}",
                god.chinese(),
                god.english(),
                count,
                ten_god_description(*god)
            ));
        }
        let eating = counts[ten_god_index(TenGod::EatingGod)]
            + counts[ten_god_index(TenGod::HurtingOfficer)];
        let pressure = counts[ten_god_index(TenGod::SevenKillings)]
            + counts[ten_god_index(TenGod::DirectOfficer)];
        if counts[ten_god_index(TenGod::EatingGod)] >= 2
            && counts[ten_god_index(TenGod::SevenKillings)] >= 2
        {
            gods.push("พบแนว 食神制殺 (Eating God ควบคุม Seven Killings): ใช้สติ ฝีมือ และการสื่อสารรับมือแรงกดดัน; ระวังความเครียดและถ้อยคำที่รุนแรงเมื่อถูกกดดัน".to_string());
        }
        if eating >= 3 && pressure <= 1 {
            gods.push("ธาตุ輸出 (Eating God/Hurting Officer) มากกว่าแรงกดดัน: การแสดงออกและความคิดสร้างสรรค์เป็นช่องทางหลักของชีวิต".to_string());
        }
        if counts[ten_god_index(TenGod::IndirectResource)]
            + counts[ten_god_index(TenGod::DirectResource)]
            >= 3
            && pressure >= 2
        {
            gods.push("มีแนว 殺印相生 (แรงกดดันหล่อหลอมเป็นความรู้/วุฒิภาวะ): เรียนรู้จากความท้าทายและถ่ายทอดประสบการณ์".to_string());
        }
    }
    out.section("Ten Gods", gods);

    let interactions = chart.interactions();
    let mut interaction_lines = Vec::new();
    if interactions.is_empty() {
        interaction_lines
            .push("ไม่พบคู่ปฏิสัมพันธ์หลัก (合冲害破会) ในเสาทั้งสี่ — โครงสร้างค่อนข้างนิ่ง".to_string());
    } else {
        for interaction in &interactions {
            interaction_lines.push(interaction_description(interaction));
        }
    }
    out.section("ปฏิสัมพันธ์ระหว่างเสา", interaction_lines);

    let mut timing = Vec::new();
    match &chart.luck {
        Some(luck) => {
            timing.push(format!(
                "มี luck cycle 8 รอบ ({}): รอบแรกเริ่มอายุ {:.1} ปี; รอบสุดท้ายสิ้นสุดอายุ {:.1} ปี",
                if luck.forward {
                    "เดินหน้า"
                } else {
                    "ถอยหลัง"
                },
                luck.start_age,
                luck.pillars
                    .last()
                    .map(|p| p.end_age)
                    .unwrap_or(luck.start_age)
            ));
            let age = now.and_then(|now| {
                let days = now.jd_ut() - chart.moment.jd_ut();
                (days >= 0.0).then_some(days / 365.2425)
            });
            if let Some(age) = age {
                if let Some((index, cycle)) = luck
                    .pillars
                    .iter()
                    .enumerate()
                    .find(|(_, cycle)| age >= cycle.start_age && age < cycle.end_age)
                {
                    let stem_god = chart.ten_god_of(cycle.pillar.stem);
                    let branch = cycle.pillar.branch.element();
                    timing.push(format!(
                        "รอบปัจจุบัน (อายุ {age:.1} ปี): {} ({:.1}–{:.1} ปี, ~{}) — stem {} ({stem_god}); กิ่งหลัก {}; {}",
                        cycle.pillar,
                        cycle.start_age,
                        cycle.end_age,
                        date_from_jd(cycle.start_jd, chart.moment.offset_minutes()),
                        cycle.pillar.stem.english(),
                        element_english_thai(branch),
                        if branch == dm || branch == resource {
                            "ธาตุนี้เกื้อหนุน Day Master"
                        } else {
                            "ธาตุนี้เพิ่มแรงผลักดัน/ความท้าทาย"
                        }
                    ));
                    timing.push(format!(
                        "ความหมายของ Ten God ในรอบนี้: {} — {}",
                        stem_god,
                        ten_god_description(stem_god)
                    ));
                    if let Some(next) = luck.pillars.get(index + 1) {
                        timing.push(format!(
                            "รอบถัดไป: {} เริ่มประมาณอายุ {:.1} ปี (~{})",
                            next.pillar,
                            next.start_age,
                            date_from_jd(next.start_jd, chart.moment.offset_minutes())
                        ));
                    }
                } else if age >= luck.pillars.last().map(|p| p.end_age).unwrap_or(0.0) {
                    timing.push("อายุปัจจุบันอยู่หลังจากลำดับ luck cycle ที่คำนวณไว้".to_string());
                } else {
                    timing.push("อายุปัจจุบันยังไม่ถึงรอบ luck cycle แรก".to_string());
                }
            } else {
                timing.push("ไม่ได้ระบุเวลาปัจจุบัน จึงสรุปเฉพาะโครงสร้างของ luck cycle".to_string());
            }
            timing.push(format!(
                "จุดเริ่มต้นของลำดับ luck cycle: {}",
                format_luck_pillar(chart, 0, luck)
            ));
        }
        None => timing.push(
            "ยังไม่ได้คำนวณ luck cycle — ใช้ --gender male|female เพื่อเพิ่มการวิเคราะห์จังหวะชีวิต".to_string(),
        ),
    }
    out.section("จังหวะชีวิต (Luck cycles)", timing);

    let mut advice = Vec::new();
    for element in &needed {
        advice.push(format!(
            "เสริมธาตุ{}: {}",
            element.thai(),
            element_practice(*element)
        ));
    }
    if let Some((god, _)) = ranked.first() {
        advice.push(format!(
            "ใช้จุดเด่น {} อย่างมีสติ: {}",
            god.english(),
            ten_god_description(*god)
        ));
    }
    if interactions.iter().any(|i| {
        matches!(
            i.kind,
            InteractionKind::StemClash | InteractionKind::BranchClash | InteractionKind::BranchHarm
        )
    }) {
        advice.push(
            "มีแรงปะทะ/แรงเสียดทานในโครงดวง: ฝึกพูดให้ชัด ฟังให้เต็มที่ และทำข้อตกลงเป็นลายลักษณ์อักษร".to_string(),
        );
    }
    if needed.is_empty() {
        advice.push("ไม่พบธาตุที่ต้องเสริมอย่างเร่งด่วน: รักษาสมดุลด้วยจังหวะชีวิตและฤดูกาล".to_string());
    }
    out.section("ข้อเสนอแนะจาก BaZi", advice);

    let mut themes = Vec::new();
    if strength.label == StrengthLabel::Weak {
        themes.push((
            Theme::Community,
            "Day Master อ่อนต้องอาศัยเพื่อน/เครือข่ายและแหล่งสนับสนุน".to_string(),
        ));
        themes.push((
            Theme::Teaching,
            "การเรียนรู้ ครู และพี่เลี้ยงเป็นทรัพยากรที่ช่วยพยุงดวง".to_string(),
        ));
    }
    for (god, _) in ranked.iter().take(2) {
        match god {
            TenGod::Friend | TenGod::RobWealth => themes.push((
                Theme::Independence,
                format!("{} เด่น — ชอบพึ่งพาตนเองและแข่งขัน", god.english()),
            )),
            TenGod::EatingGod => themes.push((
                Theme::Creativity,
                "Eating God เด่น — สร้างสรรค์และแสดงออกผ่านผลงาน".to_string(),
            )),
            TenGod::HurtingOfficer => themes.push((
                Theme::Communication,
                "Hurting Officer เด่น — สื่อสารเฉียบแหลมและคิดนอกกรอบ".to_string(),
            )),
            TenGod::IndirectWealth | TenGod::DirectWealth => themes.push((
                Theme::Wealth,
                format!("{} เด่น — ให้ความสำคัญกับทรัพย์และทรัพยากร", god.english()),
            )),
            TenGod::SevenKillings | TenGod::DirectOfficer => themes.push((
                Theme::Pressure,
                format!("{} เด่น — เผชิญแรงกดดันและบทบาทความรับผิดชอบ", god.english()),
            )),
            TenGod::IndirectResource => themes.push((
                Theme::Intuition,
                "Indirect Resource เด่น — ใช้สัญชาตญาณและเรียนรู้จากประสบการณ์".to_string(),
            )),
            TenGod::DirectResource => themes.push((
                Theme::Teaching,
                "Direct Resource เด่น — การเรียนรู้และถ่ายทอดคือทรัพยากรหลัก".to_string(),
            )),
        }
    }
    if interactions.iter().any(|i| i.kind.is_harmonious()) {
        themes.push((
            Theme::Relationship,
            "มีคู่สมดุล/แรงรวมในดวง — ความร่วมมือและพันธะสำคัญ".to_string(),
        ));
    }
    if interactions.iter().any(|i| !i.kind.is_harmonious()) {
        themes.push((
            Theme::Pressure,
            "มีแรงปะทะ/เสียดทานในเสา — ต้องบริหารความขัดแย้งและจังหวะ".to_string(),
        ));
    }
    for (theme, note) in themes {
        out.theme(theme, note);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bazi::{compute_bazi, BaziOptions, Gender};
    use crate::time::Moment;

    #[test]
    fn interprets_a_known_bazi_chart() {
        let moment = Moment::parse("1992-08-08 16:49 +07:00", 0).unwrap();
        let options = BaziOptions {
            gender: Some(Gender::Male),
            ..Default::default()
        };
        let chart = compute_bazi(moment, Some(101.2804), &options).unwrap();
        let reading = interpret_bazi(
            &chart,
            Some(Moment::parse("2026-12-15 12:00 +07:00", 0).unwrap()),
        );
        assert_eq!(reading.system, "BaZi (八字)");
        let text = reading.render();
        assert!(text.contains("丙"), "{text}");
        assert!(text.contains("อ่อน"), "{text}");
        assert!(text.contains("ธาตุที่ควรเสริม"), "{text}");
        assert!(text.contains("Eating God"), "{text}");
        assert!(text.contains("壬–丙"), "{text}");
        assert!(text.contains("รอบปัจจุบัน"), "{text}");
        assert!(!reading.sections.is_empty());
        assert!(reading.themes.iter().any(|t| t.theme == Theme::Creativity));
        assert!(reading.themes.iter().any(|t| t.theme == Theme::Pressure));
    }

    #[test]
    fn bazi_without_luck_or_now_mentions_the_gap() {
        let moment = Moment::parse("2000-01-01 12:00 +00:00", 0).unwrap();
        let chart = compute_bazi(moment, None, &BaziOptions::default()).unwrap();
        let reading = interpret_bazi(&chart, None);
        let text = reading.render();
        assert!(text.contains("ยังไม่ได้คำนวณ luck cycle"), "{text}");
        assert!(!reading.sections.is_empty());
    }
}
