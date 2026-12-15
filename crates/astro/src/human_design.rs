//! Human Design: the Rave Mandala gate/line/color/tone/base wheel, Personality
//! and Design activations (Design = Sun 88° earlier), channels, centers, type,
//! authority, profile, definition and incarnation-cross gates.

use crate::ephemeris::{
    body_longitude, mean_node_longitude, moon_longitude, norm180, norm360, sun_longitude, Body,
};
use crate::time::Moment;
use crate::Result;
use std::collections::BTreeSet;
use std::fmt;

/// The nine Human Design centers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Center {
    Head,
    Ajna,
    Throat,
    G,
    Heart,
    Spleen,
    SolarPlexus,
    Sacral,
    Root,
}

impl Center {
    pub const ALL: [Center; 9] = [
        Center::Head,
        Center::Ajna,
        Center::Throat,
        Center::G,
        Center::Heart,
        Center::Spleen,
        Center::SolarPlexus,
        Center::Sacral,
        Center::Root,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Center::Head => "Head",
            Center::Ajna => "Ajna",
            Center::Throat => "Throat",
            Center::G => "G / Self",
            Center::Heart => "Heart / Ego",
            Center::Spleen => "Spleen",
            Center::SolarPlexus => "Solar Plexus",
            Center::Sacral => "Sacral",
            Center::Root => "Root",
        }
    }

    pub fn thai(self) -> &'static str {
        match self {
            Center::Head => "หัว",
            Center::Ajna => "อะจญา",
            Center::Throat => "คอ",
            Center::G => "จี / ตัวตน",
            Center::Heart => "หัวใจ / อีโก้",
            Center::Spleen => "ม้าม",
            Center::SolarPlexus => "สุริยะประสาท",
            Center::Sacral => "ศักดิ์สิทธิ์",
            Center::Root => "ราก",
        }
    }
}

impl fmt::Display for Center {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The thirteen Human Design activation points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HdBody {
    Sun,
    Earth,
    Moon,
    NorthNode,
    SouthNode,
    Mercury,
    Venus,
    Mars,
    Jupiter,
    Saturn,
    Uranus,
    Neptune,
    Pluto,
}

impl HdBody {
    pub const ALL: [HdBody; 13] = [
        HdBody::Sun,
        HdBody::Earth,
        HdBody::Moon,
        HdBody::NorthNode,
        HdBody::SouthNode,
        HdBody::Mercury,
        HdBody::Venus,
        HdBody::Mars,
        HdBody::Jupiter,
        HdBody::Saturn,
        HdBody::Uranus,
        HdBody::Neptune,
        HdBody::Pluto,
    ];

    pub fn name(self) -> &'static str {
        match self {
            HdBody::Sun => "Sun",
            HdBody::Earth => "Earth",
            HdBody::Moon => "Moon",
            HdBody::NorthNode => "North Node",
            HdBody::SouthNode => "South Node",
            HdBody::Mercury => "Mercury",
            HdBody::Venus => "Venus",
            HdBody::Mars => "Mars",
            HdBody::Jupiter => "Jupiter",
            HdBody::Saturn => "Saturn",
            HdBody::Uranus => "Uranus",
            HdBody::Neptune => "Neptune",
            HdBody::Pluto => "Pluto",
        }
    }

    /// Tropical longitude used by the gate wheel.
    pub fn longitude(self, jd: f64) -> f64 {
        match self {
            HdBody::Sun => sun_longitude(jd),
            HdBody::Earth => norm360(sun_longitude(jd) + 180.0),
            HdBody::Moon => moon_longitude(jd),
            HdBody::NorthNode => mean_node_longitude(jd),
            HdBody::SouthNode => norm360(mean_node_longitude(jd) + 180.0),
            HdBody::Mercury => body_longitude(Body::Mercury, jd),
            HdBody::Venus => body_longitude(Body::Venus, jd),
            HdBody::Mars => body_longitude(Body::Mars, jd),
            HdBody::Jupiter => body_longitude(Body::Jupiter, jd),
            HdBody::Saturn => body_longitude(Body::Saturn, jd),
            HdBody::Uranus => body_longitude(Body::Uranus, jd),
            HdBody::Neptune => body_longitude(Body::Neptune, jd),
            HdBody::Pluto => body_longitude(Body::Pluto, jd),
        }
    }
}

impl fmt::Display for HdBody {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Gate, line, color, tone and base in the Rave Mandala.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GatePosition {
    pub gate: u8,
    pub line: u8,
    pub color: u8,
    pub tone: u8,
    pub base: u8,
}

impl GatePosition {
    /// Compact notation `gate.line`, e.g. `17.1`.
    pub fn compact(&self) -> String {
        format!("{}.{}", self.gate, self.line)
    }

    /// Full sub-line notation `gate.line.color.tone.base`.
    pub fn full(&self) -> String {
        format!(
            "{}.{}.{}.{}.{}",
            self.gate, self.line, self.color, self.tone, self.base
        )
    }
}

impl fmt::Display for GatePosition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.gate, self.line)
    }
}

/// One activation (Personality or Design).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Activation {
    pub body: HdBody,
    pub longitude: f64,
    pub position: GatePosition,
}

/// A defined channel connecting two gates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Channel {
    /// Gate pair with the smaller gate first.
    pub gates: (u8, u8),
}

impl Channel {
    pub fn new(a: u8, b: u8) -> Self {
        Self {
            gates: if a <= b { (a, b) } else { (b, a) },
        }
    }

    pub fn centers(&self) -> (Center, Center) {
        (gate_center(self.gates.0), gate_center(self.gates.1))
    }

    pub fn label(&self) -> String {
        format!("{}-{}", self.gates.0, self.gates.1)
    }
}

impl fmt::Display for Channel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (a, b) = self.centers();
        write!(f, "{}-{} ({} ↔ {})", self.gates.0, self.gates.1, a, b)
    }
}

/// Human Design type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HdType {
    Manifestor,
    Generator,
    ManifestingGenerator,
    Projector,
    Reflector,
}

impl HdType {
    pub fn name(self) -> &'static str {
        match self {
            HdType::Manifestor => "Manifestor",
            HdType::Generator => "Generator",
            HdType::ManifestingGenerator => "Manifesting Generator",
            HdType::Projector => "Projector",
            HdType::Reflector => "Reflector",
        }
    }

    pub fn strategy(self) -> &'static str {
        match self {
            HdType::Manifestor => "Inform, then act",
            HdType::Generator => "Wait to respond",
            HdType::ManifestingGenerator => "Wait to respond, then inform",
            HdType::Projector => "Wait for the invitation",
            HdType::Reflector => "Wait a lunar cycle",
        }
    }

    pub fn signature(self) -> &'static str {
        match self {
            HdType::Manifestor => "Peace",
            HdType::Generator => "Satisfaction",
            HdType::ManifestingGenerator => "Satisfaction and Peace",
            HdType::Projector => "Success",
            HdType::Reflector => "Surprise",
        }
    }

    pub fn not_self_theme(self) -> &'static str {
        match self {
            HdType::Manifestor => "Anger",
            HdType::Generator => "Frustration",
            HdType::ManifestingGenerator => "Frustration and Anger",
            HdType::Projector => "Bitterness",
            HdType::Reflector => "Disappointment",
        }
    }
}

impl fmt::Display for HdType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Inner authority.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Authority {
    Emotional,
    Sacral,
    Splenic,
    Ego,
    SelfProjected,
    Mental,
    Lunar,
}

impl Authority {
    pub fn name(self) -> &'static str {
        match self {
            Authority::Emotional => "Emotional (Solar Plexus)",
            Authority::Sacral => "Sacral",
            Authority::Splenic => "Splenic",
            Authority::Ego => "Ego / Heart",
            Authority::SelfProjected => "Self-Projected (G)",
            Authority::Mental => "Mental / Environmental",
            Authority::Lunar => "Lunar",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Authority::Emotional => {
                "Wait for emotional clarity; clarity arrives over time, not in the now."
            }
            Authority::Sacral => "Respond in the moment through gut sounds and available energy.",
            Authority::Splenic => "Trust quiet, instant intuitive knowing — it speaks once.",
            Authority::Ego => "Follow genuine will and commitment; what you truly want matters.",
            Authority::SelfProjected => "Speak your truth aloud to hear your own direction.",
            Authority::Mental => {
                "Decide through discussion with trusted people in the right environment."
            }
            Authority::Lunar => {
                "Wait through a full lunar cycle and sample the decision in different environments."
            }
        }
    }
}

impl fmt::Display for Authority {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Number of separate areas of definition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Definition {
    None,
    Single,
    Split,
    TripleSplit,
    QuadrupleSplit,
}

impl Definition {
    pub fn from_components(n: usize) -> Self {
        match n {
            0 => Definition::None,
            1 => Definition::Single,
            2 => Definition::Split,
            3 => Definition::TripleSplit,
            _ => Definition::QuadrupleSplit,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Definition::None => "No definition",
            Definition::Single => "Single definition",
            Definition::Split => "Split definition",
            Definition::TripleSplit => "Triple split definition",
            Definition::QuadrupleSplit => "Quadruple split definition",
        }
    }
}

/// Incarnation-cross geometry derived from the profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrossGeometry {
    RightAngle,
    Juxtaposition,
    LeftAngle,
}

impl CrossGeometry {
    pub fn name(self) -> &'static str {
        match self {
            CrossGeometry::RightAngle => "Right Angle",
            CrossGeometry::Juxtaposition => "Juxtaposition",
            CrossGeometry::LeftAngle => "Left Angle",
        }
    }
}

/// The four gates of the incarnation cross (the profile geometry is separate).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncarnationCross {
    pub personality_sun: GatePosition,
    pub personality_earth: GatePosition,
    pub design_sun: GatePosition,
    pub design_earth: GatePosition,
    pub geometry: CrossGeometry,
}

impl IncarnationCross {
    /// `Right Angle: 47/22 | 12/11` (Personality Sun/Earth | Design Sun/Earth).
    pub fn label(&self) -> String {
        format!(
            "{} Cross (gates {}/{} | {}/{})",
            self.geometry.name(),
            self.personality_sun.gate,
            self.personality_earth.gate,
            self.design_sun.gate,
            self.design_earth.gate
        )
    }
}

/// A complete Human Design chart.
#[derive(Debug, Clone, PartialEq)]
pub struct HumanDesignChart {
    pub moment: Moment,
    /// JD at which the Sun stood 88° before the birth Sun (Design).
    pub design_jd: f64,
    /// The moment corresponding to `design_jd` (same UTC offset as birth).
    pub design_moment: Moment,
    pub personality: Vec<Activation>,
    pub design: Vec<Activation>,
    pub profile: (u8, u8),
    pub hd_type: HdType,
    pub authority: Authority,
    pub definition: Definition,
    pub defined_centers: Vec<Center>,
    pub open_centers: Vec<Center>,
    pub channels: Vec<Channel>,
    pub active_gates: Vec<u8>,
    pub cross: IncarnationCross,
    pub notes: Vec<String>,
}

impl HumanDesignChart {
    pub fn strategy(&self) -> &'static str {
        self.hd_type.strategy()
    }

    pub fn signature(&self) -> &'static str {
        self.hd_type.signature()
    }

    pub fn not_self_theme(&self) -> &'static str {
        self.hd_type.not_self_theme()
    }

    pub fn profile_label(&self) -> String {
        format!("{}/{}", self.profile.0, self.profile.1)
    }

    /// Structural composite (partnership) bodygraph from two charts.
    pub fn composite_with(&self, other: &HumanDesignChart) -> HdCompositeChart {
        compute_composite(self, other)
    }

    /// Overlay the current transits onto this natal chart.
    pub fn transit_overlay(&self, moment: Moment) -> HdTransitChart {
        compute_transit_overlay(self, moment)
    }
}

/// Structural composite of two Human Design charts: the union of both charts'
/// active gates, with channels, centers, type, authority and definition
/// recomputed from that combined bodygraph.
#[derive(Debug, Clone, PartialEq)]
pub struct HdCompositeChart {
    pub active_gates: Vec<u8>,
    pub channels: Vec<Channel>,
    pub defined_centers: Vec<Center>,
    pub open_centers: Vec<Center>,
    pub hd_type: HdType,
    pub authority: Authority,
    pub definition: Definition,
    pub notes: Vec<String>,
}

/// Transiting activations overlaid on a natal Human Design chart.
#[derive(Debug, Clone, PartialEq)]
pub struct HdTransitChart {
    pub moment: Moment,
    /// Thirteen activations of the transiting planets (Personality only).
    pub activations: Vec<Activation>,
    /// Unique gates activated by the transit.
    pub transit_gates: Vec<u8>,
    pub natal_channels: Vec<Channel>,
    pub combined_channels: Vec<Channel>,
    /// Channels completed only when the transit is added.
    pub new_channels: Vec<Channel>,
    pub combined_defined_centers: Vec<Center>,
    pub combined_open_centers: Vec<Center>,
    pub combined_type: HdType,
    pub combined_authority: Authority,
    pub combined_definition: Definition,
    /// Centers that become defined only with the transit overlay.
    pub transit_defined_centers: Vec<Center>,
    pub notes: Vec<String>,
}

/// The 64 gates in zodiacal order. Gate 41 begins at 2° Aquarius (tropical
/// 302°), following the standard Rave Mandala longitude convention.
pub const GATE_WHEEL: [u8; 64] = [
    41, 19, 13, 49, 30, 55, 37, 63, 22, 36, 25, 17, 21, 51, 42, 3, 27, 24, 2, 23, 8, 20, 16, 35,
    45, 12, 15, 52, 39, 53, 62, 56, 31, 33, 7, 4, 29, 59, 40, 64, 47, 6, 46, 18, 48, 57, 32, 50,
    28, 44, 1, 43, 14, 34, 9, 5, 26, 11, 10, 58, 38, 54, 61, 60,
];

/// The 36 channels of the bodygraph.
pub const CHANNELS: [(u8, u8); 36] = [
    (64, 47),
    (61, 24),
    (63, 4),
    (17, 62),
    (43, 23),
    (11, 56),
    (7, 31),
    (1, 8),
    (13, 33),
    (10, 20),
    (10, 57),
    (10, 34),
    (25, 51),
    (5, 15),
    (14, 2),
    (29, 46),
    (21, 45),
    (16, 48),
    (20, 57),
    (20, 34),
    (35, 36),
    (12, 22),
    (26, 44),
    (40, 37),
    (57, 34),
    (50, 27),
    (6, 59),
    (32, 54),
    (28, 38),
    (18, 58),
    (9, 52),
    (3, 60),
    (42, 53),
    (49, 19),
    (55, 39),
    (30, 41),
];

/// Center containing a gate.
pub fn gate_center(gate: u8) -> Center {
    match gate {
        64 | 61 | 63 => Center::Head,
        47 | 24 | 4 | 17 | 43 | 11 => Center::Ajna,
        62 | 23 | 56 | 35 | 12 | 45 | 33 | 8 | 31 | 20 | 16 => Center::Throat,
        1 | 13 | 25 | 46 | 2 | 15 | 10 | 7 => Center::G,
        21 | 40 | 26 | 51 => Center::Heart,
        48 | 57 | 44 | 50 | 32 | 28 | 18 => Center::Spleen,
        36 | 22 | 37 | 6 | 49 | 55 | 30 => Center::SolarPlexus,
        5 | 14 | 29 | 59 | 9 | 3 | 42 | 27 | 34 => Center::Sacral,
        53 | 60 | 52 | 19 | 39 | 41 | 58 | 38 | 54 => Center::Root,
        _ => panic!("gate {gate} is outside 1…64"),
    }
}

/// Map a tropical longitude to gate, line, color, tone and base.
pub fn gate_position(longitude: f64) -> GatePosition {
    let offset = norm360(longitude - 302.0); // Gate 41 begins at 2° Aquarius.
    let gate_index = ((offset / 5.625).floor() as usize).min(63);
    let gate = GATE_WHEEL[gate_index];
    let within = offset - gate_index as f64 * 5.625;
    let line = ((within / 0.9375).floor() as u8 + 1).min(6);
    let after_line = within % 0.9375;
    let color = ((after_line / 0.15625).floor() as u8 + 1).min(6);
    let after_color = after_line % 0.15625;
    let tone = ((after_color / (0.15625 / 6.0)).floor() as u8 + 1).min(6);
    let after_tone = after_color % (0.15625 / 6.0);
    let base = ((after_tone / (0.15625 / 30.0)).floor() as u8 + 1).min(5);
    GatePosition {
        gate,
        line,
        color,
        tone,
        base,
    }
}

/// Design JD: the moment when the Sun was 88° of solar arc before birth.
pub fn design_jd(birth_jd: f64) -> f64 {
    let target = norm360(sun_longitude(birth_jd) - 88.0);
    let mut jd = birth_jd - 88.0 / 0.9856;
    for _ in 0..30 {
        let diff = norm180(sun_longitude(jd) - target);
        if diff.abs() < 1e-10 {
            break;
        }
        jd -= diff / 0.9856;
    }
    jd
}

fn activations_at(jd: f64) -> Vec<Activation> {
    HdBody::ALL
        .iter()
        .map(|&body| {
            let longitude = body.longitude(jd);
            Activation {
                body,
                longitude,
                position: gate_position(longitude),
            }
        })
        .collect()
}

fn active_channels(active_gates: &BTreeSet<u8>) -> Vec<Channel> {
    CHANNELS
        .iter()
        .filter(|(a, b)| active_gates.contains(a) && active_gates.contains(b))
        .map(|&(a, b)| Channel::new(a, b))
        .collect()
}

fn defined_centers(channels: &[Channel]) -> BTreeSet<Center> {
    let mut centers = BTreeSet::new();
    for c in channels {
        let (a, b) = c.centers();
        centers.insert(a);
        centers.insert(b);
    }
    centers
}

fn adjacency(channels: &[Channel]) -> Vec<(Center, Center)> {
    channels.iter().map(|c| c.centers()).collect()
}

fn reachable_from(start: Center, channels: &[Channel]) -> BTreeSet<Center> {
    let edges = adjacency(channels);
    let mut seen = BTreeSet::new();
    let mut stack = vec![start];
    seen.insert(start);
    while let Some(node) = stack.pop() {
        for (a, b) in &edges {
            let next = if *a == node {
                Some(*b)
            } else if *b == node {
                Some(*a)
            } else {
                None
            };
            if let Some(n) = next {
                if seen.insert(n) {
                    stack.push(n);
                }
            }
        }
    }
    seen
}

fn component_count(defined: &BTreeSet<Center>, channels: &[Channel]) -> usize {
    let mut remaining: BTreeSet<Center> = defined.clone();
    let mut count = 0;
    while let Some(&start) = remaining.iter().next() {
        count += 1;
        let reach = reachable_from(start, channels);
        for c in reach {
            remaining.remove(&c);
        }
    }
    count
}

fn classify_type(defined: &BTreeSet<Center>, channels: &[Channel]) -> HdType {
    if defined.is_empty() {
        return HdType::Reflector;
    }
    let sacral = defined.contains(&Center::Sacral);
    let reach = if defined.contains(&Center::Throat) {
        reachable_from(Center::Throat, channels)
    } else {
        BTreeSet::new()
    };
    let motor_to_throat = [
        Center::Root,
        Center::Sacral,
        Center::SolarPlexus,
        Center::Heart,
    ]
    .iter()
    .any(|m| reach.contains(m));
    match (sacral, motor_to_throat) {
        (true, true) => HdType::ManifestingGenerator,
        (true, false) => HdType::Generator,
        (false, true) => HdType::Manifestor,
        (false, false) => HdType::Projector,
    }
}

fn authority_for(defined: &BTreeSet<Center>) -> Authority {
    if defined.contains(&Center::SolarPlexus) {
        Authority::Emotional
    } else if defined.contains(&Center::Sacral) {
        Authority::Sacral
    } else if defined.contains(&Center::Spleen) {
        Authority::Splenic
    } else if defined.contains(&Center::Heart) {
        Authority::Ego
    } else if defined.contains(&Center::G) {
        Authority::SelfProjected
    } else if defined.contains(&Center::Ajna) || defined.contains(&Center::Head) {
        Authority::Mental
    } else {
        Authority::Lunar
    }
}

fn cross_geometry(profile: (u8, u8)) -> CrossGeometry {
    match profile {
        (4, 1) => CrossGeometry::Juxtaposition,
        (5, 1) | (5, 2) | (6, 2) | (6, 3) => CrossGeometry::LeftAngle,
        _ => CrossGeometry::RightAngle,
    }
}

struct AnalyzedGraph {
    channels: Vec<Channel>,
    defined_centers: Vec<Center>,
    open_centers: Vec<Center>,
    hd_type: HdType,
    authority: Authority,
    definition: Definition,
}

fn analyze_graph(active_gates: &BTreeSet<u8>) -> AnalyzedGraph {
    let channels = active_channels(active_gates);
    let defined = defined_centers(&channels);
    let defined_centers = Center::ALL
        .iter()
        .copied()
        .filter(|c| defined.contains(c))
        .collect();
    let open_centers = Center::ALL
        .iter()
        .copied()
        .filter(|c| !defined.contains(c))
        .collect();
    AnalyzedGraph {
        hd_type: classify_type(&defined, &channels),
        authority: authority_for(&defined),
        definition: Definition::from_components(component_count(&defined, &channels)),
        channels,
        defined_centers,
        open_centers,
    }
}

/// Compute a Human Design chart. Location is not required.
pub fn compute_human_design(moment: Moment) -> Result<HumanDesignChart> {
    let jd = moment.jd_ut();
    let design = design_jd(jd);
    let personality = activations_at(jd);
    let design_act = activations_at(design);

    let mut active_gates = BTreeSet::new();
    for a in personality.iter().chain(design_act.iter()) {
        active_gates.insert(a.position.gate);
    }
    let analysis = analyze_graph(&active_gates);

    let p_sun = personality
        .iter()
        .find(|a| a.body == HdBody::Sun)
        .expect("Sun is always present");
    let p_earth = personality
        .iter()
        .find(|a| a.body == HdBody::Earth)
        .expect("Earth is always present");
    let d_sun = design_act
        .iter()
        .find(|a| a.body == HdBody::Sun)
        .expect("Sun is always present");
    let d_earth = design_act
        .iter()
        .find(|a| a.body == HdBody::Earth)
        .expect("Earth is always present");
    let profile = (p_sun.position.line, d_sun.position.line);
    let cross = IncarnationCross {
        personality_sun: p_sun.position,
        personality_earth: p_earth.position,
        design_sun: d_sun.position,
        design_earth: d_earth.position,
        geometry: cross_geometry(profile),
    };

    Ok(HumanDesignChart {
        moment,
        design_jd: design,
        design_moment: moment.with_jd(design),
        personality,
        design: design_act,
        profile,
        hd_type: analysis.hd_type,
        authority: analysis.authority,
        definition: analysis.definition,
        defined_centers: analysis.defined_centers,
        open_centers: analysis.open_centers,
        channels: analysis.channels,
        active_gates: active_gates.into_iter().collect(),
        cross,
        notes: vec![
            "Design is the moment the Sun stood 88° of solar arc before birth.".to_string(),
            "The wheel starts at Gate 41, 2° Aquarius tropical; nodes are mean nodes."
                .to_string(),
            "Only type, authority, profile, definition, centers, channels and cross gates are derived; variables (PHS, environment, etc.) are not.".to_string(),
        ],
    })
}

/// Convenience constructor from a moment.
pub fn compute_hd(moment: Moment) -> Result<HumanDesignChart> {
    compute_human_design(moment)
}

/// Combine two charts into a structural composite bodygraph.
pub fn compute_composite(a: &HumanDesignChart, b: &HumanDesignChart) -> HdCompositeChart {
    let active: BTreeSet<u8> = a
        .active_gates
        .iter()
        .chain(b.active_gates.iter())
        .copied()
        .collect();
    let analysis = analyze_graph(&active);
    HdCompositeChart {
        active_gates: active.into_iter().collect(),
        channels: analysis.channels,
        defined_centers: analysis.defined_centers,
        open_centers: analysis.open_centers,
        hd_type: analysis.hd_type,
        authority: analysis.authority,
        definition: analysis.definition,
        notes: vec![
            "Composite bodygraph = union of both charts' gates; channels, centers, type, authority and definition are recomputed from the combined graph."
                .into(),
            "This is a structural composite. Relationship mechanics such as electromagnetic/companionship channels are not classified here."
                .into(),
        ],
    }
}

/// Overlay transiting planet activations onto a natal chart.
pub fn compute_transit_overlay(natal: &HumanDesignChart, moment: Moment) -> HdTransitChart {
    let jd = moment.jd_ut();
    let activations = activations_at(jd);
    let transit_gates: BTreeSet<u8> = activations.iter().map(|a| a.position.gate).collect();
    let natal_gates: BTreeSet<u8> = natal.active_gates.iter().copied().collect();
    let combined: BTreeSet<u8> = natal_gates.union(&transit_gates).copied().collect();
    let natal_channels = natal.channels.clone();
    let analysis = analyze_graph(&combined);
    let new_channels: Vec<Channel> = analysis
        .channels
        .iter()
        .copied()
        .filter(|c| !natal_channels.contains(c))
        .collect();
    let transit_defined_centers: Vec<Center> = analysis
        .defined_centers
        .iter()
        .copied()
        .filter(|c| !natal.defined_centers.contains(c))
        .collect();
    HdTransitChart {
        moment,
        activations,
        transit_gates: transit_gates.into_iter().collect(),
        natal_channels,
        combined_channels: analysis.channels,
        new_channels,
        combined_defined_centers: analysis.defined_centers,
        combined_open_centers: analysis.open_centers,
        combined_type: analysis.hd_type,
        combined_authority: analysis.authority,
        combined_definition: analysis.definition,
        transit_defined_centers,
        notes: vec![
            "Transit overlay uses the thirteen planetary activations at the transit moment added to the natal gate set."
                .into(),
            "Transits can temporarily define new channels and centers; the natal chart remains the baseline."
                .into(),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set_of(values: &[u8]) -> BTreeSet<u8> {
        values.iter().copied().collect()
    }

    #[test]
    fn gate_wheel_boundaries() {
        // 2° Aquarius = 302° tropical starts Gate 41.
        let p = gate_position(302.0);
        assert_eq!((p.gate, p.line, p.color, p.tone, p.base), (41, 1, 1, 1, 1));
        let p = gate_position(302.0 + 0.9375 - 1e-9);
        assert_eq!((p.gate, p.line), (41, 1));
        let p = gate_position(302.0 + 0.9375 + 1e-9);
        assert_eq!((p.gate, p.line), (41, 2));
        // Next gate starts 5.625° later: Gate 19.
        let p = gate_position(302.0 + 5.625 + 1e-9);
        assert_eq!((p.gate, p.line), (19, 1));
        // Gate 60 closes the wheel just before 302°.
        let p = gate_position(302.0 - 1e-6);
        assert_eq!(p.gate, 60);
        assert_eq!(p.line, 6);
        // Wrap around.
        assert_eq!(gate_position(302.0 + 360.0).gate, 41);
        // 0° Aries = 58° after Gate 41's start → wheel index 10 = Gate 25,
        // two lines in ("25.2" in standard chart notation).
        let p = gate_position(0.0);
        assert_eq!((p.gate, p.line), (25, 2));
        // Sub-line arithmetic stays in range.
        for i in 0..=3600 {
            let p = gate_position(i as f64 * 0.1);
            assert!((1..=64).contains(&p.gate));
            assert!((1..=6).contains(&p.line));
            assert!((1..=6).contains(&p.color));
            assert!((1..=6).contains(&p.tone));
            assert!((1..=5).contains(&p.base));
        }
    }

    #[test]
    fn wheel_and_centers_cover_all_gates() {
        let mut sorted = GATE_WHEEL.to_vec();
        sorted.sort_unstable();
        assert_eq!(sorted, (1..=64).collect::<Vec<u8>>());
        let mut counts = [0usize; 9];
        for gate in 1..=64u8 {
            let c = gate_center(gate);
            let idx = Center::ALL.iter().position(|x| *x == c).unwrap();
            counts[idx] += 1;
        }
        assert_eq!(counts, [3, 6, 11, 8, 4, 7, 7, 9, 9]);
        // All defined channels are valid and connect different centers.
        for (a, b) in CHANNELS {
            assert!((1..=64).contains(&a) && (1..=64).contains(&b));
            assert_ne!(gate_center(a), gate_center(b), "channel {a}-{b}");
        }
    }

    #[test]
    fn design_is_88_solar_degrees_before_birth() {
        let m = Moment::parse("1990-05-15 14:30 +07:00", 0).unwrap();
        let jd = design_jd(m.jd_ut());
        let diff = norm360(sun_longitude(m.jd_ut()) - sun_longitude(jd));
        assert!((diff - 88.0).abs() < 1e-6, "diff {diff}");
        assert!(jd < m.jd_ut());
        assert!((m.jd_ut() - jd - 89.0).abs() < 2.0); // ≈ 88–90 days
    }

    #[test]
    fn chart_has_13_activations_each_and_consistent_components() {
        let m = Moment::parse("1990-05-15 14:30 +07:00", 0).unwrap();
        let c = compute_human_design(m).unwrap();
        assert_eq!(c.personality.len(), 13);
        assert_eq!(c.design.len(), 13);
        assert_eq!(c.design_moment.jd_ut(), c.design_jd);
        assert!((1..=6).contains(&c.profile.0) && (1..=6).contains(&c.profile.1));
        // All active channels are present in the active gate set.
        let active: BTreeSet<u8> = c.active_gates.iter().copied().collect();
        for ch in &c.channels {
            assert!(active.contains(&ch.gates.0) && active.contains(&ch.gates.1));
        }
        // Every defined center comes from a channel.
        let derived = defined_centers(&c.channels);
        assert_eq!(c.defined_centers.len(), derived.len());
        for center in &c.defined_centers {
            assert!(derived.contains(center));
        }
        // Profile and cross agree.
        assert_eq!(c.cross.personality_sun.line, c.profile.0);
        assert_eq!(c.cross.design_sun.line, c.profile.1);
        assert_eq!(c.cross.geometry, cross_geometry(c.profile));
        // Type is consistent with the centers/channels.
        assert_eq!(c.hd_type, classify_type(&derived, &c.channels));
        assert_eq!(c.authority, authority_for(&derived));
    }

    #[test]
    fn reflector_when_no_channels() {
        let empty = set_of(&[]);
        let ch = active_channels(&empty);
        let defined = defined_centers(&ch);
        assert!(defined.is_empty());
        assert_eq!(classify_type(&defined, &ch), HdType::Reflector);
        assert_eq!(authority_for(&defined), Authority::Lunar);
        assert_eq!(Definition::from_components(0), Definition::None);
    }

    #[test]
    fn type_classification_synthetic() {
        // Sacral + Root via 9-52, plus Throat? Not connected to throat → Generator.
        let ch = vec![Channel::new(9, 52)];
        let def = defined_centers(&ch);
        assert_eq!(classify_type(&def, &ch), HdType::Generator);
        assert_eq!(authority_for(&def), Authority::Sacral);
        // Sacral → (20-34) → Throat: Manifesting Generator.
        let ch = vec![Channel::new(20, 34)];
        let def = defined_centers(&ch);
        assert_eq!(classify_type(&def, &ch), HdType::ManifestingGenerator);
        // Heart → (21-45) → Throat, no Sacral: Manifestor.
        let ch = vec![Channel::new(21, 45)];
        let def = defined_centers(&ch);
        assert_eq!(classify_type(&def, &ch), HdType::Manifestor);
        assert_eq!(authority_for(&def), Authority::Ego);
        // Ajna → (17-62) → Throat, no motors: Projector, Mental authority.
        let ch = vec![Channel::new(17, 62)];
        let def = defined_centers(&ch);
        assert_eq!(classify_type(&def, &ch), HdType::Projector);
        assert_eq!(authority_for(&def), Authority::Mental);
        // Emotional authority has priority over Sacral.
        let ch = vec![Channel::new(6, 59)];
        let def = defined_centers(&ch);
        assert_eq!(authority_for(&def), Authority::Emotional);
        // Two disconnected channels → split definition.
        let ch = vec![Channel::new(9, 52), Channel::new(17, 62)];
        let def = defined_centers(&ch);
        assert_eq!(
            Definition::from_components(component_count(&def, &ch)),
            Definition::Split
        );
        // Four disconnected pairs → quadruple split.
        let ch = vec![
            Channel::new(64, 47),
            Channel::new(10, 57),
            Channel::new(21, 45),
            Channel::new(9, 52),
        ];
        let def = defined_centers(&ch);
        assert_eq!(
            Definition::from_components(component_count(&def, &ch)),
            Definition::QuadrupleSplit
        );
    }

    #[test]
    fn cross_profile_geometry() {
        assert_eq!(cross_geometry((1, 3)), CrossGeometry::RightAngle);
        assert_eq!(cross_geometry((4, 1)), CrossGeometry::Juxtaposition);
        assert_eq!(cross_geometry((6, 2)), CrossGeometry::LeftAngle);
        assert_eq!(cross_geometry((5, 1)), CrossGeometry::LeftAngle);
        assert_eq!(cross_geometry((2, 4)), CrossGeometry::RightAngle);
    }

    #[test]
    fn composite_with_self_equals_the_natal_graph() {
        let moment = Moment::parse("1990-05-15 14:30 +07:00", 0).unwrap();
        let chart = compute_human_design(moment).unwrap();
        let composite = chart.composite_with(&chart);
        assert_eq!(composite.channels, chart.channels);
        assert_eq!(composite.defined_centers, chart.defined_centers);
        assert_eq!(composite.open_centers, chart.open_centers);
        assert_eq!(composite.active_gates, chart.active_gates);
        assert_eq!(composite.hd_type, chart.hd_type);
        assert_eq!(composite.authority, chart.authority);
        assert_eq!(composite.definition, chart.definition);
    }

    #[test]
    fn composite_is_the_union_and_a_superset() {
        let a = compute_human_design(Moment::parse("1990-05-15 14:30 +07:00", 0).unwrap()).unwrap();
        let b = compute_human_design(Moment::parse("1992-08-08 16:49 +07:00", 0).unwrap()).unwrap();
        let composite = compute_composite(&a, &b);
        let mut expected: Vec<u8> = a
            .active_gates
            .iter()
            .chain(b.active_gates.iter())
            .copied()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        expected.sort_unstable();
        assert_eq!(composite.active_gates, expected);
        for channel in a.channels.iter().chain(b.channels.iter()) {
            assert!(composite.channels.contains(channel));
        }
        for center in a.defined_centers.iter().chain(b.defined_centers.iter()) {
            assert!(composite.defined_centers.contains(center));
        }
        // The summary fields agree with the recomputed graph.
        let channel_list = composite.channels.clone();
        let active: BTreeSet<u8> = composite.active_gates.iter().copied().collect();
        assert_eq!(channel_list, active_channels(&active));
        let defined: BTreeSet<Center> = composite.defined_centers.iter().copied().collect();
        assert_eq!(composite.hd_type, classify_type(&defined, &channel_list));
        assert_eq!(composite.authority, authority_for(&defined));
        assert_eq!(
            composite.definition,
            Definition::from_components(component_count(&defined, &channel_list))
        );
    }

    #[test]
    fn transit_overlay_at_birth_adds_nothing_new() {
        let natal =
            compute_human_design(Moment::parse("1992-08-08 16:49 +07:00", 0).unwrap()).unwrap();
        let overlay = natal.transit_overlay(natal.moment);
        assert_eq!(overlay.activations.len(), 13);
        assert!(overlay.new_channels.is_empty());
        assert_eq!(overlay.combined_channels, natal.channels);
        assert_eq!(overlay.combined_defined_centers, natal.defined_centers);
        assert_eq!(overlay.combined_type, natal.hd_type);
        assert_eq!(overlay.combined_authority, natal.authority);
        assert_eq!(overlay.combined_definition, natal.definition);
        assert!(overlay.transit_defined_centers.is_empty());
        for gate in &overlay.transit_gates {
            assert!(natal.active_gates.contains(gate));
        }
    }

    #[test]
    fn transit_overlay_later_preserves_natal_channels_and_can_add() {
        let natal =
            compute_human_design(Moment::parse("1992-08-08 16:49 +07:00", 0).unwrap()).unwrap();
        let transit = Moment::parse("2026-12-15 12:00 +00:00", 0).unwrap();
        let overlay = compute_human_design(natal.moment)
            .unwrap()
            .transit_overlay(transit);
        assert_eq!(overlay.activations.len(), 13);
        for channel in &natal.channels {
            assert!(overlay.combined_channels.contains(channel));
        }
        for channel in &overlay.new_channels {
            assert!(!natal.channels.contains(channel));
            assert!(overlay.combined_channels.contains(channel));
        }
        for center in &natal.defined_centers {
            assert!(overlay.combined_defined_centers.contains(center));
        }
        for center in &overlay.transit_defined_centers {
            assert!(overlay.combined_defined_centers.contains(center));
            assert!(!natal.defined_centers.contains(center));
        }
        let active: BTreeSet<u8> = natal
            .active_gates
            .iter()
            .chain(overlay.transit_gates.iter())
            .copied()
            .collect();
        assert_eq!(overlay.combined_channels, active_channels(&active));
        assert_eq!(overlay.notes.len(), 2);
    }
}
