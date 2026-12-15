use super::{house_keyword, sign_keyword, Interpretation, Theme};
use crate::ephemeris::Body;
use crate::transit::{NatalPoint, Synastry, TransitChart};
use crate::western::{Aspect, AspectKind, Dignity, PlanetPosition, SignElement, WesternChart};

fn body_thai(body: Body) -> &'static str {
    match body {
        Body::Sun => "อาทิตย์",
        Body::Moon => "จันทร์",
        Body::Mercury => "พุธ",
        Body::Venus => "ศุกร์",
        Body::Mars => "อังคาร",
        Body::Jupiter => "พฤหัสบดี",
        Body::Saturn => "เสาร์",
        Body::Uranus => "ยูเรนัส",
        Body::Neptune => "เนปจูน",
        Body::Pluto => "พลูโต",
        Body::NorthNode => "ราหูเหนือ",
    }
}

fn body_label(body: Body) -> String {
    format!("{} ({})", body.name(), body_thai(body))
}

fn body_role(body: Body) -> &'static str {
    match body {
        Body::Sun => "ตัวตน เจตจำนง และพลังชีวิต",
        Body::Moon => "อารมณ์ ความต้องการ และสัญชาตญาณ",
        Body::Mercury => "ความคิด การสื่อสาร และการเรียนรู้",
        Body::Venus => "ค่านิยม ความรัก และความงาม",
        Body::Mars => "แรงขับ ความปรารถนา และการลงมือ",
        Body::Jupiter => "การเติบโต ความหมาย และโอกาส",
        Body::Saturn => "วินัย ขอบเขต และความรับผิดชอบ",
        Body::Uranus => "นวัตกรรม อิสระ และการเปลี่ยนแปลงฉับพลัน",
        Body::Neptune => "จินตนาการ ศรัทธา และโลกภายใน",
        Body::Pluto => "พลังอำนาจ การเปลี่ยนแปลง และการเกิดใหม่",
        Body::NorthNode => "ทิศทางชีวิตและการเติบโต",
    }
}

fn point_label(point: NatalPoint) -> String {
    match point {
        NatalPoint::Planet(body) => body_label(body),
        NatalPoint::Point(body) => format!("{} (จุด)", body_label(body)),
        NatalPoint::Ascendant => "Ascendant (ลัคนา)".to_string(),
        NatalPoint::Midheaven => "Midheaven (MC)".to_string(),
        NatalPoint::Descendant => "Descendant (Dsc)".to_string(),
        NatalPoint::ImumCoeli => "Imum Coeli (IC)".to_string(),
    }
}

fn point_role(point: NatalPoint) -> &'static str {
    match point {
        NatalPoint::Planet(body) => body_role(body),
        NatalPoint::Point(body) => body_role(body),
        NatalPoint::Ascendant => "ตัวตน/ภาพลักษณ์",
        NatalPoint::Midheaven => "อาชีพ/ชื่อเสียง",
        NatalPoint::Descendant => "คู่ครอง/ความสัมพันธ์",
        NatalPoint::ImumCoeli => "บ้าน/ฐานราก",
    }
}

fn aspect_theme(kind: AspectKind) -> &'static str {
    match kind {
        AspectKind::Conjunction => "การหลอมรวม/การเน้นย้ำ",
        AspectKind::Sextile => "โอกาสและความคล่องตัว",
        AspectKind::Square => "แรงตึงที่ต้องบริหาร",
        AspectKind::Trine => "พรสวรรค์และการไหลลื่น",
        AspectKind::Opposition => "ขั้วตรงข้ามที่ต้องสร้างสมดุล",
        AspectKind::Quincunx => "การปรับจูนและความรู้สึกไม่ลงตัว",
    }
}

fn element_thai(element: SignElement) -> &'static str {
    match element {
        SignElement::Fire => "ไฟ",
        SignElement::Earth => "ดิน",
        SignElement::Air => "ลม",
        SignElement::Water => "น้ำ",
    }
}

fn element_interpretation(element: SignElement) -> &'static str {
    match element {
        SignElement::Fire => "กระตือรือร้น เริ่มต้นเร็ว แสดงออกไว และมองเห็นภาพรวม; ควรมีวินัยและอยู่กับปัจจุบัน",
        SignElement::Earth => "ปฏิบัติจริง เน้นผลลัพธ์และความมั่นคง; ควรเปิดพื้นที่ให้ความรู้สึกและความยืดหยุ่น",
        SignElement::Air => "คิดเร็ว สื่อสารเก่ง และมองจากหลายมุม; ควรลงมือและฟังความรู้สึก",
        SignElement::Water => "อ่อนไหว มีจินตนาการและสัญชาตญาณ; ควรตั้งขอบเขตและใช้เหตุผลประกอบ",
    }
}

fn modality_interpretation(modality: &str) -> &'static str {
    match modality {
        "Cardinal" => "เริ่มต้นได้ดี ชอบริเริ่มและเปลี่ยนแปลง; ระวังการต่อเนื่องเมื่อเจอแรงต้าน",
        "Fixed" => "มั่นคง อดทน ยึดหลัก; ระวังความดื้อหรือยึดติดกับรูปแบบเดิม",
        "Mutable" => "ปรับตัวเก่ง เรียนรู้เร็ว; ระวังการกระจัดกระจายและเปลี่ยนทิศบ่อย",
        _ => "",
    }
}

fn traditional_ruler(sign_index: usize) -> Body {
    match sign_index % 12 {
        0 | 7 => Body::Mars,
        1 | 6 => Body::Venus,
        2 | 5 => Body::Mercury,
        3 => Body::Moon,
        4 => Body::Sun,
        8 | 11 => Body::Jupiter,
        9 | 10 => Body::Saturn,
        _ => Body::Sun,
    }
}

fn sign_planet(chart: &WesternChart, body: Body) -> Option<&PlanetPosition> {
    chart.planet(body)
}

fn sun_themes(sign_index: usize) -> (Theme, Theme) {
    match sign_index % 12 {
        0 => (Theme::Leadership, Theme::Creativity),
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

fn moon_theme(sign_index: usize) -> Theme {
    match sign_index % 12 {
        0 => Theme::Independence,
        1 => Theme::Structure,
        2 => Theme::Communication,
        3 => Theme::Relationship,
        4 => Theme::Creativity,
        5 => Theme::Service,
        6 => Theme::Relationship,
        7 => Theme::Research,
        8 => Theme::Independence,
        9 => Theme::Structure,
        10 => Theme::Community,
        11 => Theme::Intuition,
        _ => Theme::Intuition,
    }
}

fn dignity_lists(chart: &WesternChart) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut positive = Vec::new();
    let mut challenged = Vec::new();
    let mut retrograde = Vec::new();
    for planet in &chart.planets {
        if planet.retrograde {
            retrograde.push(planet.body.name().to_string());
        }
        match planet.dignity {
            Some(Dignity::Domicile) | Some(Dignity::Exaltation) => positive.push(format!(
                "{} ({})",
                planet.body.name(),
                planet.dignity.unwrap().name()
            )),
            Some(Dignity::Detriment) | Some(Dignity::Fall) => challenged.push(format!(
                "{} ({})",
                planet.body.name(),
                planet.dignity.unwrap().name()
            )),
            _ => {}
        }
    }
    (positive, challenged, retrograde)
}

fn aspect_line(aspect: &Aspect) -> String {
    format!(
        "{} {} {} (orb {:.2}°): {} ระหว่าง {} กับ {}",
        body_label(aspect.a),
        aspect.kind.name(),
        body_label(aspect.b),
        aspect.orb,
        aspect_theme(aspect.kind),
        body_role(aspect.a),
        body_role(aspect.b)
    )
}

fn selected_aspects(chart: &WesternChart) -> Vec<&Aspect> {
    let mut selected: Vec<&Aspect> = chart
        .aspects
        .iter()
        .filter(|aspect| {
            aspect.orb <= 2.0
                || matches!(aspect.a, Body::Sun | Body::Moon)
                || matches!(aspect.b, Body::Sun | Body::Moon)
        })
        .collect();
    selected.sort_by(|a, b| a.orb.total_cmp(&b.orb));
    selected.truncate(10);
    selected
}

/// Interpret a Western natal chart.
pub fn interpret_western(chart: &WesternChart) -> Interpretation {
    let mut out = Interpretation::new("Western Tropical Astrology");

    let sun = sign_planet(chart, Body::Sun);
    let moon = sign_planet(chart, Body::Moon);
    let asc_sign = chart.ascendant_sign();
    let ruler = traditional_ruler(asc_sign.index());
    let ruler_planet = sign_planet(chart, ruler);

    let mut core = Vec::new();
    if let Some(sun) = sun {
        core.push(format!(
            "Sun (อาทิตย์) ราศี{} — {}; อยู่ในเรือน {} ({})",
            sun.sign.thai(),
            sign_keyword(sun.sign.index()),
            sun.house,
            house_keyword(sun.house)
        ));
    }
    if let Some(moon) = moon {
        core.push(format!(
            "Moon (จันทร์) ราศี{} — {}; อยู่ในเรือน {} ({})",
            moon.sign.thai(),
            sign_keyword(moon.sign.index()),
            moon.house,
            house_keyword(moon.house)
        ));
    }
    core.push(format!(
        "Ascendant (ลัคนา) ราศี{} — {}",
        asc_sign.thai(),
        sign_keyword(asc_sign.index())
    ));
    if let Some(ruler_planet) = ruler_planet {
        core.push(format!(
            "ดาวเจ้าดวง: {} — ผู้ปกครองลัคนาตามระบบดั้งเดิม; อยู่ราศี{} เรือน {} — {}",
            body_label(ruler),
            ruler_planet.sign.thai(),
            ruler_planet.house,
            house_keyword(ruler_planet.house)
        ));
    }
    out.section("แกนสามเสา (Sun–Moon–Ascendant)", core);

    let mc = chart.midheaven_sign();
    let mc_ruler = traditional_ruler(mc.index());
    let mc_ruler_planet = sign_planet(chart, mc_ruler);
    let tenth: Vec<String> = chart
        .planets
        .iter()
        .filter(|planet| planet.house == 10)
        .map(|planet| body_label(planet.body))
        .collect();
    let mut career = vec![format!(
        "Midheaven (MC) ราศี{} — อาชีพ/ชื่อเสียง: {}",
        mc.thai(),
        sign_keyword(mc.index())
    )];
    if let Some(planet) = mc_ruler_planet {
        career.push(format!(
            "เจ้าเรือน MC ({}) อยู่ราศี{} เรือน {} — อาชีพเชื่อมกับ{}",
            body_label(mc_ruler),
            planet.sign.thai(),
            planet.house,
            house_keyword(planet.house)
        ));
    }
    if tenth.is_empty() {
        career.push("ไม่มีดาวเคราะห์ในเรือน 10 โดยตรง".to_string());
    } else {
        career.push(format!("ดาวในเรือน 10: {}", tenth.join(", ")));
    }
    out.section("แกนอาชีพและบทบาทสาธารณะ", career);

    let mut planets = Vec::new();
    for planet in &chart.planets {
        if matches!(planet.body, Body::Sun | Body::Moon) {
            continue;
        }
        let retro = if planet.retrograde {
            " (retrograde — แสดงออกแบบทบทวนภายใน)"
        } else {
            ""
        };
        planets.push(format!(
            "{} ราศี{} เรือน {}{}: {} — {}; {}",
            body_label(planet.body),
            planet.sign.thai(),
            planet.house,
            retro,
            body_role(planet.body),
            sign_keyword(planet.sign.index()),
            house_keyword(planet.house)
        ));
    }
    for point in &chart.points {
        planets.push(format!(
            "{} ราศี{} เรือน {} — {}",
            body_label(point.body),
            point.sign.thai(),
            point.house,
            body_role(point.body)
        ));
    }
    out.section("ดาวเคราะห์และจุดสำคัญรายดวง", planets);

    let (positive, challenged, retrograde) = dignity_lists(chart);
    let mut dignities = Vec::new();
    dignities.push(if positive.is_empty() {
        "จุดแข็งตาม essential dignity: ไม่มีดาวใน domicile/exaltation".to_string()
    } else {
        format!("จุดแข็งตาม essential dignity: {}", positive.join(", "))
    });
    dignities.push(if challenged.is_empty() {
        "จุดที่ต้องพัฒนา: ไม่มีดาวใน detriment/fall".to_string()
    } else {
        format!("จุดที่ต้องพัฒนา (detriment/fall): {}", challenged.join(", "))
    });
    if retrograde.is_empty() {
        dignities.push("Retrograde: ไม่มีดาวเคราะห์ถอยหลัง".to_string());
    } else {
        dignities.push(format!(
            "Retrograde: {} — พลังงานที่แสดงออกไปทางภายใน การทบทวน และการเรียนรู้ซ้ำ",
            retrograde.join(", ")
        ));
    }
    out.section("Essential dignity และ Retrograde", dignities);

    let soft = chart
        .aspects
        .iter()
        .filter(|a| matches!(a.kind, AspectKind::Sextile | AspectKind::Trine))
        .count();
    let hard = chart
        .aspects
        .iter()
        .filter(|a| {
            matches!(
                a.kind,
                AspectKind::Square | AspectKind::Opposition | AspectKind::Quincunx
            )
        })
        .count();
    let conjunct = chart
        .aspects
        .iter()
        .filter(|a| a.kind == AspectKind::Conjunction)
        .count();
    let mut aspects = vec![format!(
        "สรุป aspect: เชิงสนับสนุน/คล่องตัว {soft}, เชิงท้าทาย {hard}, conjunction {conjunct}"
    )];
    let selected = selected_aspects(chart);
    if selected.is_empty() {
        aspects.push("ไม่พบ aspect ที่เข้าเกณฑ์".to_string());
    } else {
        aspects.push("aspect ที่เลือก: orb แคบ (≤2°) หรือเกี่ยวกับ Sun/Moon; เรียงตามความแน่น".to_string());
        for aspect in selected {
            aspects.push(aspect_line(aspect));
        }
    }
    out.section("แรงส่งและแรงตึง (Aspects)", aspects);

    let mut balance = Vec::new();
    let max_element = chart.element_counts.iter().copied().max().unwrap_or(0);
    let dominant_elements: Vec<SignElement> = SignElement::ALL
        .iter()
        .copied()
        .filter(|element| chart.element_counts[*element as usize] == max_element)
        .collect();
    balance.push(format!(
        "ธาตุ: Fire {}, Earth {}, Air {}, Water {}",
        chart.element_counts[0],
        chart.element_counts[1],
        chart.element_counts[2],
        chart.element_counts[3]
    ));
    for element in dominant_elements {
        balance.push(format!(
            "ธาตุเด่น: {} — {}",
            element_thai(element),
            element_interpretation(element)
        ));
    }
    let max_modality = chart.modality_counts.iter().copied().max().unwrap_or(0);
    let modality_names = ["Cardinal", "Fixed", "Mutable"];
    let dominant_modalities: Vec<&str> = modality_names
        .iter()
        .copied()
        .enumerate()
        .filter(|(index, _)| chart.modality_counts[*index] == max_modality)
        .map(|(_, name)| name)
        .collect();
    balance.push(format!(
        "โหมด: Cardinal {}, Fixed {}, Mutable {}",
        chart.modality_counts[0], chart.modality_counts[1], chart.modality_counts[2]
    ));
    for name in dominant_modalities {
        balance.push(format!(
            "โหมดเด่น: {} — {}",
            name,
            modality_interpretation(name)
        ));
    }
    out.section("สมดุลธาตุและโหมด", balance);

    let mut advice = Vec::new();
    if !positive.is_empty() {
        advice.push(format!(
            "ใช้จุดแข็งของ {} อย่างมีสติ (ไม่ใช่การฝืนธรรมชาติของตัวเอง)",
            positive.join(", ")
        ));
    }
    if hard > 0 {
        advice.push(
            "แรงตึง (square/opposition/quincunx) เป็นพื้นที่ฝึกการประนีประนอม: หลีกเลี่ยงการมองว่าอีกขั้วเป็นศัตรู"
                .to_string(),
        );
    }
    if let Some(planet) = mc_ruler_planet {
        advice.push(format!(
            "พัฒนาอาชีพผ่านเรือน {} ({}) ของเจ้าเรือน MC — {}",
            planet.house,
            house_keyword(planet.house),
            body_role(mc_ruler)
        ));
    }
    for element in SignElement::ALL {
        if chart.element_counts[element as usize] == max_element {
            advice.push(format!(
                "ธาตุ{}เด่น: {}",
                element_thai(element),
                element_interpretation(element)
            ));
        }
    }
    if !retrograde.is_empty() {
        advice.push(format!(
            "ดาวถอยหลัง ({}) ต้องการเวลาใคร่ครวญ: หลีกเลี่ยงการตัดสินใจเร่งรีบ",
            retrograde.join(", ")
        ));
    }
    out.section("ข้อเสนอแนะจาก Western", advice);

    if let Some(sun) = sun {
        let (one, two) = sun_themes(sun.sign.index());
        out.theme(one, format!("Sun ราศี{}", sun.sign.thai()));
        out.theme(two, format!("Sun ราศี{}", sun.sign.thai()));
    }
    if let Some(moon) = moon {
        out.theme(
            moon_theme(moon.sign.index()),
            format!("Moon ราศี{}", moon.sign.thai()),
        );
    }
    let house_count = |house: usize| {
        chart
            .planets
            .iter()
            .filter(|planet| planet.house == house)
            .count()
    };
    if house_count(8) >= 2 {
        out.theme(Theme::Research, "เรือน 8 มีดาวมากกว่าหนึ่งดวง");
        out.theme(Theme::Transformation, "เรือน 8 เด่น");
    }
    if house_count(12) >= 2 {
        out.theme(Theme::Intuition, "เรือน 12 เด่น");
        out.theme(Theme::Rest, "เรือน 12 ต้องการพื้นที่เงียบ/การพักฟื้น");
    }
    if house_count(7) >= 2 {
        out.theme(Theme::Relationship, "เรือน 7 เด่น");
    }
    if house_count(10) >= 1 {
        out.theme(Theme::Transformation, "มีดาวในเรือน 10");
    }
    if let Some(moon) = moon {
        if moon.house == 11 {
            out.theme(Theme::Community, "Moon อยู่ในเรือน 11");
        }
    }
    if let Some(saturn) = chart.planet(Body::Saturn) {
        if saturn.house == 1 || saturn.dignity == Some(Dignity::Domicile) {
            out.theme(Theme::Structure, "Saturn โดดเด่น (เรือน 1 หรือ domicile)");
        }
    }
    if chart.aspects.iter().any(|aspect| {
        matches!(
            aspect.kind,
            AspectKind::Square | AspectKind::Opposition | AspectKind::Quincunx
        ) && (matches!(
            aspect.a,
            Body::Sun | Body::Moon | Body::Saturn | Body::Pluto
        ) || matches!(
            aspect.b,
            Body::Sun | Body::Moon | Body::Saturn | Body::Pluto
        ))
    }) {
        out.theme(
            Theme::Pressure,
            "มี aspect ท้าทายที่เกี่ยวกับ Sun/Moon/Saturn/Pluto",
        );
    }
    if chart
        .planet(Body::Mars)
        .is_some_and(|planet| planet.house == 5)
    {
        out.theme(Theme::Creativity, "Mars อยู่ในเรือน 5");
    }
    if chart
        .planet(Body::Jupiter)
        .is_some_and(|planet| planet.house == 8)
    {
        out.theme(Theme::Research, "Jupiter อยู่ในเรือน 8");
    }
    out
}

/// Interpret a transit chart relative to the natal Western chart.
pub fn interpret_transits(natal: &WesternChart, transit: &TransitChart) -> Interpretation {
    let mut out = Interpretation::new("Western Transits");
    let mut aspects: Vec<_> = transit.aspects.iter().collect();
    aspects.sort_by(|a, b| a.orb.total_cmp(&b.orb));
    let hard = aspects
        .iter()
        .filter(|aspect| {
            matches!(
                aspect.kind,
                AspectKind::Square | AspectKind::Opposition | AspectKind::Quincunx
            )
        })
        .count();
    let soft = aspects
        .iter()
        .filter(|aspect| matches!(aspect.kind, AspectKind::Sextile | AspectKind::Trine))
        .count();
    let mut overview = vec![format!(
        "Transit ณ {} เทียบกับดวงเกิด {}",
        crate::time::Moment::from_jd(transit.jd_ut, natal.moment.offset_minutes())
            .local()
            .format_datetime(),
        natal.moment.local().format_datetime()
    )];
    overview.push(format!(
        "aspect ทั้งหมด {} รายการ (เชิงสนับสนุน {soft}, เชิงท้าทาย {hard})",
        aspects.len()
    ));
    if let Some(first) = aspects.first() {
        overview.push(format!(
            "aspect ที่แน่นที่สุด: {} {} {} (orb {:.2}°)",
            first.transiting.name(),
            first.kind.name(),
            point_label(first.natal),
            first.orb
        ));
    }
    out.section("ภาพรวม", overview);

    let mut lines = Vec::new();
    for aspect in aspects.iter().take(8) {
        lines.push(format!(
            "{} {} {} (orb {:.2}°, {}): {} ระหว่าง {} กับ {}",
            body_label(aspect.transiting),
            aspect.kind.name(),
            point_label(aspect.natal),
            aspect.orb,
            if aspect.applying {
                "กำลังเข้าใกล้"
            } else {
                "กำลังแยก"
            },
            aspect_theme(aspect.kind),
            body_role(aspect.transiting),
            point_role(aspect.natal)
        ));
    }
    if lines.is_empty() {
        lines.push("ไม่มี transit aspect ภายใน orb ที่กำหนด".to_string());
    } else {
        lines.insert(
            0,
            "aspect ที่แน่นที่สุด 8 รายการ (ผลของ transit เป็นจังหวะชั่วคราว)".to_string(),
        );
    }
    out.section("Transit aspects ที่สำคัญ", lines);
    out.section(
        "ข้อเสนอแนะจาก Transit",
        vec![
            "ใช้ transit เป็นข้อมูลจังหวะและการสะท้อนตนเอง ไม่ใช่คำตัดสินชะตาหรือเหตุผลเดียวในการตัดสินใจสำคัญ"
                .to_string(),
            if hard > soft {
                "ช่วงนี้มีแรงตึงมากกว่าความคล่องตัว: จัดลำดับความสำคัญ พักให้พอ และหลีกเลี่ยงการปะทะโดยไม่จำเป็น"
                    .to_string()
            } else if hard == soft {
                "ช่วงนี้มีแรงตึงและความคล่องตัวพอ ๆ กัน: ใช้จังหวะสนับสนุนให้เต็มที่ และบริหารแรงตึงด้วยสติ".to_string()
            } else {
                "ช่วงนี้มีความคล่องตัวหรือแรงสนับสนุนมากกว่าแรงตึง: เหมาะกับการลงมือกับสิ่งที่เตรียมไว้".to_string()
            },
        ],
    );
    if hard > 0 {
        out.theme(Theme::Pressure, "transit มี aspect ท้าทาย");
    }
    if soft > 0 {
        out.theme(Theme::Creativity, "transit มี aspect สนับสนุน");
    }
    if aspects.iter().any(|aspect| {
        aspect.transiting == Body::Saturn || aspect.natal == NatalPoint::Planet(Body::Saturn)
    }) {
        out.theme(Theme::Structure, "transit เกี่ยวข้องกับ Saturn");
    }
    if aspects
        .iter()
        .any(|aspect| aspect.transiting == Body::Pluto)
    {
        out.theme(Theme::Transformation, "transit เกี่ยวข้องกับ Pluto");
    }
    out
}

/// Interpret cross-aspects between two Western charts.
pub fn interpret_synastry(
    a: &WesternChart,
    b: &WesternChart,
    synastry: &Synastry,
) -> Interpretation {
    let mut out = Interpretation::new("Western Synastry");
    let mut aspects: Vec<_> = synastry.aspects.iter().collect();
    aspects.sort_by(|x, y| x.orb.total_cmp(&y.orb));
    let mut overview = vec![format!(
        "Cross-aspects {} รายการ (A → B); เรียงตาม orb และแสดง 10 รายการที่แน่นที่สุด",
        aspects.len()
    )];
    for (label, chart) in [("A", a), ("B", b)] {
        let sun = chart
            .planet(Body::Sun)
            .map(|p| format!("{} ราศี{}", body_label(Body::Sun), p.sign.thai()))
            .unwrap_or_default();
        let moon = chart
            .planet(Body::Moon)
            .map(|p| format!("{} ราศี{}", body_label(Body::Moon), p.sign.thai()))
            .unwrap_or_default();
        overview.push(format!(
            "Chart {label}: {sun}; {moon}; Ascendant ราศี{}",
            chart.ascendant_sign().thai()
        ));
    }
    out.section("ภาพรวม", overview);

    let mut lines = Vec::new();
    for aspect in aspects.iter().take(10) {
        lines.push(format!(
            "A: {} {} B: {} (orb {:.2}°): {} ระหว่าง {} กับ {}",
            body_label(aspect.a),
            aspect.kind.name(),
            body_label(aspect.b),
            aspect.orb,
            aspect_theme(aspect.kind),
            body_role(aspect.a),
            body_role(aspect.b)
        ));
    }
    if lines.is_empty() {
        lines.push("ไม่พบ cross-aspect ภายใน orb ที่กำหนด".to_string());
    }
    out.section("Cross-aspects ที่สำคัญ", lines);
    out.section(
        "ข้อเสนอแนะจาก Synastry",
        vec![
            "การตีความ synastry ในที่นี้ดูเฉพาะ planet-to-planet cross-aspects; ไม่ได้รวม house overlay หรือ aspect กับ angles".to_string(),
            "aspect เชิงท้าทายไม่ใช่ความเข้ากันไม่ได้โดยอัตโนมัติ — มันบอกพื้นที่ที่ต้องสื่อสารและสร้างข้อตกลง".to_string(),
            "อ่านประกอบกับบริบทความสัมพันธ์และความพร้อมของแต่ละคน ไม่มีคำตัดสินว่าคู่ควรหรือไม่ควร".to_string(),
        ],
    );
    let has_contact = |a_body: Body, b_body: Body| {
        aspects
            .iter()
            .any(|aspect| aspect.a == a_body && aspect.b == b_body)
    };
    if has_contact(Body::Sun, Body::Moon) || has_contact(Body::Moon, Body::Sun) {
        out.theme(Theme::Relationship, "มี Sun–Moon contact");
    }
    if has_contact(Body::Mercury, Body::Mercury)
        || has_contact(Body::Mercury, Body::Sun)
        || has_contact(Body::Sun, Body::Mercury)
    {
        out.theme(Theme::Communication, "มี Mercury contact ระหว่างกัน");
    }
    if aspects
        .iter()
        .any(|aspect| matches!(aspect.kind, AspectKind::Square | AspectKind::Opposition))
    {
        out.theme(Theme::Pressure, "synastry มี hard aspect");
    }
    if aspects.iter().any(|aspect| {
        matches!(aspect.a, Body::Venus | Body::Jupiter)
            && matches!(aspect.kind, AspectKind::Trine | AspectKind::Sextile)
    }) {
        out.theme(Theme::Relationship, "มี Venus/Jupiter soft aspect");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::Moment;
    use crate::transit::{compute_synastry, compute_transits};
    use crate::western::{compute_western, HouseSystem};

    fn a() -> WesternChart {
        compute_western(
            Moment::parse("1992-08-08 16:49 +07:00", 0).unwrap(),
            6.5411,
            101.2804,
            HouseSystem::Placidus,
        )
        .unwrap()
    }

    #[test]
    fn interprets_known_western_chart() {
        let chart = a();
        let reading = interpret_western(&chart);
        let text = reading.render();
        assert_eq!(reading.system, "Western Tropical Astrology");
        assert!(text.contains("ราศีสิงห์"), "{text}");
        assert!(text.contains("Essential dignity"), "{text}");
        assert!(text.contains("แรงส่งและแรงตึง"), "{text}");
        assert!(text.contains("domicile"), "{text}");
        assert!(!reading.sections.is_empty());
    }

    #[test]
    fn interprets_transits_and_synastry() {
        let natal = a();
        let transit =
            compute_transits(&natal, Moment::parse("2026-12-15 12:00 +07:00", 0).unwrap()).unwrap();
        let transit_reading = interpret_transits(&natal, &transit);
        let text = transit_reading.render();
        assert!(text.contains("Transit"), "{text}");
        assert!(text.contains("aspect"), "{text}");
        assert!(!transit_reading.sections.is_empty());

        let b = compute_western(
            Moment::parse("1990-05-15 14:30 +07:00", 0).unwrap(),
            13.75,
            100.5,
            HouseSystem::Placidus,
        )
        .unwrap();
        let synastry = compute_synastry(&natal, &b);
        let synastry_reading = interpret_synastry(&natal, &b, &synastry);
        let text = synastry_reading.render();
        assert!(text.contains("Synastry"), "{text}");
        assert!(text.contains("Cross-aspects"), "{text}");
        assert!(!synastry_reading.sections.is_empty());
    }
}
