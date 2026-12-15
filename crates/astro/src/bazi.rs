//! Chinese Four Pillars of Destiny (BaZi / 八字).
//!
//! Year and month pillars are delimitated by the Sun's apparent longitude
//! (Li Chun at 315° starts the year and the Yin month). The day pillar uses
//! the traditional 60-day cycle anchored at 2000-01-01 = Wu Wu (戊午), and the
//! hour pillar follows the Five Rats rule. Five-element counts, Ten Gods and
//! optional luck cycles (大运) are included.

use crate::ephemeris::{
    self, equation_of_time_minutes, li_chun_jd, norm360, solve_solar_longitude, sun_longitude,
};
use crate::time::{jdn_from_ymd, CivilDateTime, Moment};
use crate::{AstroError, Result};
use std::fmt;

const STEM_EN: [&str; 10] = [
    "Jia", "Yi", "Bing", "Ding", "Wu", "Ji", "Geng", "Xin", "Ren", "Gui",
];
const STEM_ZH: [&str; 10] = ["甲", "乙", "丙", "丁", "戊", "己", "庚", "辛", "壬", "癸"];
const BRANCH_EN: [&str; 12] = [
    "Zi", "Chou", "Yin", "Mao", "Chen", "Si", "Wu", "Wei", "Shen", "You", "Xu", "Hai",
];
const BRANCH_ZH: [&str; 12] = [
    "子", "丑", "寅", "卯", "辰", "巳", "午", "未", "申", "酉", "戌", "亥",
];
const ANIMALS: [&str; 12] = [
    "Rat", "Ox", "Tiger", "Rabbit", "Dragon", "Snake", "Horse", "Goat", "Monkey", "Rooster", "Dog",
    "Pig",
];

/// The five phases (Wu Xing).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Element {
    Wood,
    Fire,
    Earth,
    Metal,
    Water,
}

impl Element {
    pub const ALL: [Element; 5] = [
        Element::Wood,
        Element::Fire,
        Element::Earth,
        Element::Metal,
        Element::Water,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn english(self) -> &'static str {
        match self {
            Element::Wood => "Wood",
            Element::Fire => "Fire",
            Element::Earth => "Earth",
            Element::Metal => "Metal",
            Element::Water => "Water",
        }
    }

    pub fn thai(self) -> &'static str {
        match self {
            Element::Wood => "ไม้",
            Element::Fire => "ไฟ",
            Element::Earth => "ดิน",
            Element::Metal => "ทอง",
            Element::Water => "น้ำ",
        }
    }

    pub fn chinese(self) -> &'static str {
        match self {
            Element::Wood => "木",
            Element::Fire => "火",
            Element::Earth => "土",
            Element::Metal => "金",
            Element::Water => "水",
        }
    }

    /// The element this one produces (Wood → Fire → Earth → Metal → Water → Wood).
    pub fn generates(self) -> Element {
        Element::ALL[(self.index() + 1) % 5]
    }

    /// The element that produces this one.
    pub fn generated_by(self) -> Element {
        Element::ALL[(self.index() + 4) % 5]
    }

    /// The element this one controls (Wood → Earth → Water → Fire → Metal → Wood).
    pub fn controls(self) -> Element {
        match self {
            Element::Wood => Element::Earth,
            Element::Fire => Element::Metal,
            Element::Earth => Element::Water,
            Element::Metal => Element::Wood,
            Element::Water => Element::Fire,
        }
    }

    /// The element that controls this one.
    pub fn controlled_by(self) -> Element {
        match self {
            Element::Wood => Element::Metal,
            Element::Fire => Element::Water,
            Element::Earth => Element::Wood,
            Element::Metal => Element::Fire,
            Element::Water => Element::Earth,
        }
    }
}

impl fmt::Display for Element {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.english(), self.thai())
    }
}

/// Yin/Yang polarity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Polarity {
    Yang,
    Yin,
}

impl fmt::Display for Polarity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Polarity::Yang => "Yang",
            Polarity::Yin => "Yin",
        })
    }
}

/// One of the ten Heavenly Stems (天干).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Stem(pub usize);

impl Stem {
    pub const ALL: [Stem; 10] = [
        Stem(0),
        Stem(1),
        Stem(2),
        Stem(3),
        Stem(4),
        Stem(5),
        Stem(6),
        Stem(7),
        Stem(8),
        Stem(9),
    ];

    pub fn english(self) -> &'static str {
        STEM_EN[self.0 % 10]
    }

    pub fn chinese(self) -> &'static str {
        STEM_ZH[self.0 % 10]
    }

    pub fn element(self) -> Element {
        Element::ALL[(self.0 % 10) / 2]
    }

    pub fn polarity(self) -> Polarity {
        if self.0 % 2 == 0 {
            Polarity::Yang
        } else {
            Polarity::Yin
        }
    }
}

impl fmt::Display for Stem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.chinese(), self.english())
    }
}

/// One of the twelve Earthly Branches (地支).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Branch(pub usize);

impl Branch {
    pub const ALL: [Branch; 12] = [
        Branch(0),
        Branch(1),
        Branch(2),
        Branch(3),
        Branch(4),
        Branch(5),
        Branch(6),
        Branch(7),
        Branch(8),
        Branch(9),
        Branch(10),
        Branch(11),
    ];

    pub fn english(self) -> &'static str {
        BRANCH_EN[self.0 % 12]
    }

    pub fn chinese(self) -> &'static str {
        BRANCH_ZH[self.0 % 12]
    }

    pub fn animal(self) -> &'static str {
        ANIMALS[self.0 % 12]
    }

    pub fn element(self) -> Element {
        match self.0 % 12 {
            0 | 11 => Element::Water,
            1 | 4 | 7 | 10 => Element::Earth,
            2 | 3 => Element::Wood,
            5 | 6 => Element::Fire,
            _ => Element::Metal,
        }
    }

    pub fn polarity(self) -> Polarity {
        if self.0 % 2 == 0 {
            Polarity::Yang
        } else {
            Polarity::Yin
        }
    }

    /// Hidden Heavenly Stems (藏干), main stem first.
    pub fn hidden_stems(self) -> &'static [Stem] {
        match self.0 % 12 {
            0 => &[Stem(9)],
            1 => &[Stem(5), Stem(9), Stem(7)],
            2 => &[Stem(0), Stem(2), Stem(4)],
            3 => &[Stem(1)],
            4 => &[Stem(4), Stem(1), Stem(9)],
            5 => &[Stem(2), Stem(4), Stem(6)],
            6 => &[Stem(3), Stem(5)],
            7 => &[Stem(5), Stem(3), Stem(1)],
            8 => &[Stem(6), Stem(8), Stem(4)],
            9 => &[Stem(7)],
            10 => &[Stem(4), Stem(7), Stem(3)],
            _ => &[Stem(8), Stem(0)],
        }
    }
}

impl fmt::Display for Branch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}{} ({})",
            self.chinese(),
            self.english(),
            self.animal()
        )
    }
}

/// A pillar: one Heavenly Stem over one Earthly Branch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pillar {
    pub stem: Stem,
    pub branch: Branch,
}

impl Pillar {
    pub fn new(stem: usize, branch: usize) -> Self {
        Self {
            stem: Stem(stem % 10),
            branch: Branch(branch % 12),
        }
    }

    /// Construct from a sexagenary index (0 = Jia Zi).
    pub fn from_cycle(index: usize) -> Self {
        let i = index % 60;
        Self::new(i % 10, i % 12)
    }

    /// Index in the 60-year cycle (0 = Jia Zi).
    pub fn cycle_index(&self) -> usize {
        (0..60)
            .find(|&i| i % 10 == self.stem.0 && i % 12 == self.branch.0)
            .expect("every stem/branch pair from a valid pillar has a cycle index")
    }

    /// Move by `delta` steps in the sexagenary cycle.
    pub fn shift(&self, delta: i64) -> Self {
        Self::from_cycle((self.cycle_index() as i64 + delta).rem_euclid(60) as usize)
    }
}

impl fmt::Display for Pillar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}{} ({} {})",
            self.stem.chinese(),
            self.branch.chinese(),
            self.stem.english(),
            self.branch.english()
        )
    }
}

/// The Ten Gods (十神), relative to the Day Master.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TenGod {
    Friend,
    RobWealth,
    EatingGod,
    HurtingOfficer,
    IndirectWealth,
    DirectWealth,
    SevenKillings,
    DirectOfficer,
    IndirectResource,
    DirectResource,
}

impl TenGod {
    pub fn from_stems(day_master: Stem, other: Stem) -> Self {
        let dm = day_master.element();
        let oe = other.element();
        let same_polarity = day_master.polarity() == other.polarity();
        if oe == dm {
            if same_polarity {
                TenGod::Friend
            } else {
                TenGod::RobWealth
            }
        } else if dm.generates() == oe {
            if same_polarity {
                TenGod::EatingGod
            } else {
                TenGod::HurtingOfficer
            }
        } else if dm.controls() == oe {
            if same_polarity {
                TenGod::IndirectWealth
            } else {
                TenGod::DirectWealth
            }
        } else if oe.controls() == dm {
            if same_polarity {
                TenGod::SevenKillings
            } else {
                TenGod::DirectOfficer
            }
        } else if oe.generates() == dm {
            if same_polarity {
                TenGod::IndirectResource
            } else {
                TenGod::DirectResource
            }
        } else {
            unreachable!("all five-element relations are covered")
        }
    }

    pub fn english(self) -> &'static str {
        match self {
            TenGod::Friend => "Friend",
            TenGod::RobWealth => "Rob Wealth",
            TenGod::EatingGod => "Eating God",
            TenGod::HurtingOfficer => "Hurting Officer",
            TenGod::IndirectWealth => "Indirect Wealth",
            TenGod::DirectWealth => "Direct Wealth",
            TenGod::SevenKillings => "Seven Killings",
            TenGod::DirectOfficer => "Direct Officer",
            TenGod::IndirectResource => "Indirect Resource",
            TenGod::DirectResource => "Direct Resource",
        }
    }

    pub fn chinese(self) -> &'static str {
        match self {
            TenGod::Friend => "比肩",
            TenGod::RobWealth => "劫財",
            TenGod::EatingGod => "食神",
            TenGod::HurtingOfficer => "傷官",
            TenGod::IndirectWealth => "偏財",
            TenGod::DirectWealth => "正財",
            TenGod::SevenKillings => "七殺",
            TenGod::DirectOfficer => "正官",
            TenGod::IndirectResource => "偏印",
            TenGod::DirectResource => "正印",
        }
    }
}

impl fmt::Display for TenGod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.chinese(), self.english())
    }
}

/// Kinds of stem/branch interaction (合冲害破会) recognised between pillars.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InteractionKind {
    StemCombination,
    StemClash,
    BranchClash,
    BranchSixHarmony,
    BranchThreeHarmony,
    BranchDirectionalMeeting,
    BranchHarm,
    BranchDestruction,
}

impl InteractionKind {
    pub fn name(self) -> &'static str {
        match self {
            InteractionKind::StemCombination => "stem combination",
            InteractionKind::StemClash => "stem clash",
            InteractionKind::BranchClash => "branch clash",
            InteractionKind::BranchSixHarmony => "six harmony",
            InteractionKind::BranchThreeHarmony => "three harmony",
            InteractionKind::BranchDirectionalMeeting => "directional meeting",
            InteractionKind::BranchHarm => "harm",
            InteractionKind::BranchDestruction => "destruction",
        }
    }

    pub fn chinese(self) -> &'static str {
        match self {
            InteractionKind::StemCombination => "天干五合",
            InteractionKind::StemClash => "天干相冲",
            InteractionKind::BranchClash => "六冲",
            InteractionKind::BranchSixHarmony => "六合",
            InteractionKind::BranchThreeHarmony => "三合",
            InteractionKind::BranchDirectionalMeeting => "三会",
            InteractionKind::BranchHarm => "六害",
            InteractionKind::BranchDestruction => "六破",
        }
    }

    /// True for the combining/meeting interactions, false for clashes and harms.
    pub fn is_harmonious(self) -> bool {
        matches!(
            self,
            InteractionKind::StemCombination
                | InteractionKind::BranchSixHarmony
                | InteractionKind::BranchThreeHarmony
                | InteractionKind::BranchDirectionalMeeting
        )
    }
}

impl fmt::Display for InteractionKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.chinese(), self.name())
    }
}

/// One interaction found between pillars.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interaction {
    pub kind: InteractionKind,
    /// Indices into the slice of pillars that was analysed.
    pub pillar_indices: Vec<usize>,
    /// Element produced by a three-harmony or directional meeting.
    pub element: Option<Element>,
    /// Short pair/group label such as `子–午` or `申–子–辰`.
    pub label: String,
}

const BRANCH_SIX_HARMONY: [(usize, usize); 6] = [(0, 1), (2, 11), (3, 10), (4, 9), (5, 8), (6, 7)];
/// Heavenly stem clashes: 甲庚, 乙辛, 丙壬, 丁癸. 戊 and 己 (earth) do not clash.
const STEM_CLASHES: [(usize, usize); 4] = [(0, 6), (1, 7), (2, 8), (3, 9)];
const BRANCH_HARM: [(usize, usize); 6] = [(0, 7), (1, 6), (2, 5), (3, 4), (8, 11), (9, 10)];
const BRANCH_DESTRUCTION: [(usize, usize); 6] = [(0, 9), (3, 6), (4, 1), (7, 10), (2, 11), (5, 8)];
/// Three-harmony groups (三合局) and their resulting element.
const BRANCH_THREE_HARMONY: [([usize; 3], Element); 4] = [
    ([8, 0, 4], Element::Water), // 申子辰
    ([2, 6, 10], Element::Fire), // 寅午戌
    ([11, 3, 7], Element::Wood), // 亥卯未
    ([5, 9, 1], Element::Metal), // 巳酉丑
];
/// Directional meetings (三会方) and their resulting element.
const BRANCH_DIRECTIONAL: [([usize; 3], Element); 4] = [
    ([2, 3, 4], Element::Wood),   // 寅卯辰
    ([5, 6, 7], Element::Fire),   // 巳午未
    ([8, 9, 10], Element::Metal), // 申酉戌
    ([11, 0, 1], Element::Water), // 亥子丑
];

fn contains_unordered_pair(pair: (usize, usize), a: usize, b: usize) -> bool {
    (pair.0 == a && pair.1 == b) || (pair.0 == b && pair.1 == a)
}

fn three_group_matches(group: [usize; 3], a: usize, b: usize, c: usize) -> bool {
    [a, b, c].iter().all(|v| group.contains(v))
        && [a, b, c]
            .iter()
            .enumerate()
            .all(|(i, v)| [a, b, c].iter().skip(i + 1).all(|w| w != v))
}

/// Analyse stem/branch interactions among the supplied pillars. Pass the four
/// natal pillars for a natal analysis, or append a luck/annual pillar to see
/// how it interacts with the chart.
pub fn analyze_interactions(pillars: &[Pillar]) -> Vec<Interaction> {
    let mut out = Vec::new();
    let n = pillars.len();
    for i in 0..n {
        for j in (i + 1)..n {
            let a = pillars[i];
            let b = pillars[j];
            // Heavenly stems: combinations (甲己, 乙庚, 丙辛, 丁壬, 戊癸) and
            // clashes (甲庚, 乙辛, 丙壬, 丁癸).
            let si = a.stem.0;
            let sj = b.stem.0;
            if (si + 5) % 10 == sj || (sj + 5) % 10 == si {
                out.push(Interaction {
                    kind: InteractionKind::StemCombination,
                    pillar_indices: vec![i, j],
                    element: None,
                    label: format!("{}–{}", a.stem.chinese(), b.stem.chinese()),
                });
            }
            if STEM_CLASHES
                .iter()
                .any(|&p| contains_unordered_pair(p, si, sj))
            {
                out.push(Interaction {
                    kind: InteractionKind::StemClash,
                    pillar_indices: vec![i, j],
                    element: None,
                    label: format!("{}–{}", a.stem.chinese(), b.stem.chinese()),
                });
            }
            // Earthly branches: clash, six harmony, harm and destruction.
            let bi = a.branch.0;
            let bj = b.branch.0;
            let mut pair = |kind: InteractionKind| {
                out.push(Interaction {
                    kind,
                    pillar_indices: vec![i, j],
                    element: None,
                    label: format!("{}–{}", a.branch.chinese(), b.branch.chinese()),
                });
            };
            if (bi + 6) % 12 == bj {
                pair(InteractionKind::BranchClash);
            }
            if BRANCH_SIX_HARMONY
                .iter()
                .any(|&p| contains_unordered_pair(p, bi, bj))
            {
                pair(InteractionKind::BranchSixHarmony);
            }
            if BRANCH_HARM
                .iter()
                .any(|&p| contains_unordered_pair(p, bi, bj))
            {
                pair(InteractionKind::BranchHarm);
            }
            if BRANCH_DESTRUCTION
                .iter()
                .any(|&p| contains_unordered_pair(p, bi, bj))
            {
                pair(InteractionKind::BranchDestruction);
            }
        }
    }
    // Three-way combinations.
    if n >= 3 {
        for i in 0..n {
            for j in (i + 1)..n {
                for k in (j + 1)..n {
                    let (bi, bj, bk) = (
                        pillars[i].branch.0,
                        pillars[j].branch.0,
                        pillars[k].branch.0,
                    );
                    for (group, element) in BRANCH_THREE_HARMONY {
                        if three_group_matches(group, bi, bj, bk) {
                            out.push(Interaction {
                                kind: InteractionKind::BranchThreeHarmony,
                                pillar_indices: vec![i, j, k],
                                element: Some(element),
                                label: format!(
                                    "{}–{}–{}",
                                    Branch(group[0]).chinese(),
                                    Branch(group[1]).chinese(),
                                    Branch(group[2]).chinese()
                                ),
                            });
                        }
                    }
                    for (group, element) in BRANCH_DIRECTIONAL {
                        if three_group_matches(group, bi, bj, bk) {
                            out.push(Interaction {
                                kind: InteractionKind::BranchDirectionalMeeting,
                                pillar_indices: vec![i, j, k],
                                element: Some(element),
                                label: format!(
                                    "{}–{}–{}",
                                    Branch(group[0]).chinese(),
                                    Branch(group[1]).chinese(),
                                    Branch(group[2]).chinese()
                                ),
                            });
                        }
                    }
                }
            }
        }
    }
    out
}

/// Annual pillar (流年) for a "Li Chun year": 1984 = Jia Zi.
pub fn annual_pillar(year: i32) -> Pillar {
    Pillar::from_cycle((year as i64 - 1984).rem_euclid(60) as usize)
}

/// The twelve monthly pillars of a Li Chun year, starting with the Yin month
/// (Li Chun → Jing Zhe) and ending with the Chou month (Xiao Han → Li Chun).
pub fn monthly_pillars(li_chun_year: i32) -> [Pillar; 12] {
    let year_pillar = annual_pillar(li_chun_year);
    let mut out = [Pillar::new(0, 0); 12];
    for (offset, slot) in out.iter_mut().enumerate() {
        let stem = (year_pillar.stem.0 % 5 * 2 + 2 + offset) % 10;
        let branch = (2 + offset) % 12;
        *slot = Pillar::new(stem, branch);
    }
    out
}

/// One flow-year pillar relative to a natal chart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnnualPillar {
    /// Li Chun year (2024 = the year beginning at Li Chun 2024).
    pub year: i32,
    pub pillar: Pillar,
    /// Ten God of the annual stem relative to the natal Day Master.
    pub ten_god: TenGod,
    /// Interactions between the annual pillar and the natal pillars.
    pub interactions: Vec<Interaction>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gender {
    Male,
    Female,
}

/// Options controlling chart construction.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BaziOptions {
    /// Adjust the day/hour pillar for longitude and the equation of time.
    /// Year and month pillars always follow the actual instant.
    pub use_true_solar_time: bool,
    /// Treat 23:00–23:59 as the beginning of the next day (late Zi hour).
    pub late_zi_next_day: bool,
    /// Needed only for luck cycles (大运).
    pub gender: Option<Gender>,
}

/// One ten-year luck pillar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LuckPillar {
    pub pillar: Pillar,
    pub start_age: f64,
    pub end_age: f64,
    /// Approximate JD at which this luck pillar begins.
    pub start_jd: f64,
}

/// The sequence of luck pillars for a chart.
#[derive(Debug, Clone, PartialEq)]
pub struct LuckCycles {
    pub forward: bool,
    /// Age in (tropical) years at the first luck pillar.
    pub start_age: f64,
    pub pillars: Vec<LuckPillar>,
    pub notes: Vec<String>,
}

/// A complete BaZi chart.
#[derive(Debug, Clone, PartialEq)]
pub struct BaziChart {
    pub moment: Moment,
    /// Local clock time supplied by the user.
    pub local_time: CivilDateTime,
    /// Time actually used for the day and hour pillars (true solar time when
    /// requested, otherwise local clock time).
    pub time_used: CivilDateTime,
    pub use_true_solar_time: bool,
    /// Year, month, day and hour pillars, in that order.
    pub pillars: [Pillar; 4],
    pub day_master: Stem,
    pub year_animal: &'static str,
    /// 0 = Yin month (Li Chun … Jing Zhe), 1 = Mao, … 11 = Chou.
    pub month_offset: usize,
    /// Counts of the visible eight characters' primary elements.
    pub element_counts: [usize; 5],
    /// Counts of all hidden stems in the four branches (including main qi).
    pub hidden_element_counts: [usize; 5],
    pub luck: Option<LuckCycles>,
    pub notes: Vec<String>,
}

impl BaziChart {
    pub fn ten_god_of(&self, stem: Stem) -> TenGod {
        TenGod::from_stems(self.day_master, stem)
    }

    /// Ten Gods of the four visible stems (year, month, day, hour).
    pub fn stem_ten_gods(&self) -> [TenGod; 4] {
        [
            self.ten_god_of(self.pillars[0].stem),
            self.ten_god_of(self.pillars[1].stem),
            self.ten_god_of(self.pillars[2].stem),
            self.ten_god_of(self.pillars[3].stem),
        ]
    }

    pub fn hidden_stems(&self, pillar_index: usize) -> &'static [Stem] {
        self.pillars[pillar_index].branch.hidden_stems()
    }

    pub fn hidden_ten_gods(&self, pillar_index: usize) -> Vec<TenGod> {
        self.hidden_stems(pillar_index)
            .iter()
            .map(|s| self.ten_god_of(*s))
            .collect()
    }

    /// Relative balance of the visible elements (0..=1), in Element::ALL order.
    pub fn element_ratios(&self) -> [f64; 5] {
        let total: usize = self.element_counts.iter().sum();
        let mut out = [0.0; 5];
        if total > 0 {
            for (i, c) in self.element_counts.iter().enumerate() {
                out[i] = *c as f64 / total as f64;
            }
        }
        out
    }

    /// Stem/branch interactions among the four natal pillars.
    pub fn interactions(&self) -> Vec<Interaction> {
        analyze_interactions(&self.pillars)
    }

    /// Annual pillar for a "Li Chun year" (1984 = Jia Zi).
    pub fn annual_pillar(&self, year: i32) -> Pillar {
        annual_pillar(year)
    }

    /// Flow years from `start_year` (Li Chun year) with their Ten God and
    /// interactions with the natal chart.
    pub fn annual_pillars(&self, start_year: i32, count: usize) -> Vec<AnnualPillar> {
        let mut out = Vec::with_capacity(count);
        for offset in 0..count {
            let year = start_year + offset as i32;
            let pillar = annual_pillar(year);
            let mut pillars = self.pillars.to_vec();
            pillars.push(pillar);
            let interactions = analyze_interactions(&pillars)
                .into_iter()
                .filter(|interaction| interaction.pillar_indices.contains(&4))
                .collect();
            out.push(AnnualPillar {
                year,
                pillar,
                ten_god: self.ten_god_of(pillar.stem),
                interactions,
            });
        }
        out
    }

    /// Monthly pillars of a Li Chun year, starting with the Yin month.
    pub fn monthly_pillars(&self, li_chun_year: i32) -> [Pillar; 12] {
        monthly_pillars(li_chun_year)
    }
}

/// Convert local clock time to true solar time using the chart's UTC offset,
/// the geographic longitude and the equation of time.
fn true_solar_time(moment: Moment, longitude_east: f64, local: CivilDateTime) -> CivilDateTime {
    let tz_meridian = moment.offset_minutes() as f64 / 4.0;
    let longitude_correction_min = 4.0 * (longitude_east - tz_meridian);
    let eot_min = equation_of_time_minutes(moment.jd_ut());
    let adjusted = local.jd() + (longitude_correction_min + eot_min) / 1440.0;
    CivilDateTime::from_jd(adjusted)
}

/// Compute a BaZi chart for an instant. `longitude_east` is required only when
/// `options.use_true_solar_time` is set.
pub fn compute_bazi(
    moment: Moment,
    longitude_east: Option<f64>,
    options: &BaziOptions,
) -> Result<BaziChart> {
    let jd = moment.jd_ut();
    let local = moment.local();
    let mut notes = Vec::new();

    let time_used = if options.use_true_solar_time {
        let lon = longitude_east.ok_or_else(|| {
            AstroError::InvalidInput("true solar time requires a longitude".into())
        })?;
        ephemeris::validate_geo(0.0, lon)?;
        let adjusted = true_solar_time(moment, lon, local);
        notes.push(
            "Day/hour pillars use true solar time (longitude correction + equation of time)."
                .to_string(),
        );
        adjusted
    } else {
        local
    };

    // ---- Year pillar: changes at Li Chun (apparent solar longitude 315°).
    let li_chun = li_chun_jd(local.year);
    let bazi_year = if jd < li_chun {
        local.year - 1
    } else {
        local.year
    };
    let year_cycle = (bazi_year as i64 - 1984).rem_euclid(60) as usize;
    let year_pillar = Pillar::from_cycle(year_cycle);

    // ---- Month pillar: each 30° of solar longitude is one month.
    let solar_lon = sun_longitude(jd);
    let month_offset = (((norm360(solar_lon - 315.0) / 30.0).floor() as usize).min(11)) % 12;
    let month_stem = (year_pillar.stem.0 % 5 * 2 + 2 + month_offset) % 10;
    let month_branch = (2 + month_offset) % 12;
    let month_pillar = Pillar::new(month_stem, month_branch);

    // ---- Day pillar: 2000-01-01 = Wu Wu (index 54), JDN 2451545.
    let jdn = jdn_from_ymd(time_used.year, time_used.month, time_used.day);
    let mut day_cycle = (jdn + 49).rem_euclid(60) as usize;

    // ---- Hour pillar.
    let hour_float =
        time_used.hour as f64 + time_used.minute as f64 / 60.0 + time_used.second / 3600.0;
    let hour_branch = ((((hour_float + 1.0).rem_euclid(24.0)) / 2.0).floor() as usize).min(11);
    if options.late_zi_next_day && time_used.hour >= 23 {
        day_cycle = (day_cycle + 1) % 60;
        notes.push(
            "23:00–23:59 is treated as the start of the next day (late Zi hour).".to_string(),
        );
    }
    let day_pillar = Pillar::from_cycle(day_cycle);
    let zi_hour_stem = (day_pillar.stem.0 % 5) * 2;
    let hour_stem = (zi_hour_stem + hour_branch) % 10;
    let hour_pillar = Pillar::new(hour_stem, hour_branch);
    let pillars = [year_pillar, month_pillar, day_pillar, hour_pillar];

    // ---- Element counts.
    let mut element_counts = [0usize; 5];
    let mut hidden_element_counts = [0usize; 5];
    for p in pillars {
        element_counts[p.stem.element().index()] += 1;
        element_counts[p.branch.element().index()] += 1;
        for hs in p.branch.hidden_stems() {
            hidden_element_counts[hs.element().index()] += 1;
        }
    }

    // ---- Luck cycles.
    let luck = options.gender.map(|gender| {
        let yang_year = year_pillar.stem.polarity() == Polarity::Yang;
        let forward =
            (yang_year && gender == Gender::Male) || (!yang_year && gender == Gender::Female);
        let boundary_target = if forward {
            norm360(315.0 + 30.0 * (month_offset + 1) as f64)
        } else {
            norm360(315.0 + 30.0 * month_offset as f64)
        };
        let approx = jd + if forward { 15.2 } else { -15.2 };
        let boundary_jd = solve_solar_longitude(boundary_target, approx);
        let days = (boundary_jd - jd).abs();
        let start_age = days / 3.0;
        let mut luck_notes = vec![
            "Start age = days to the adjacent solar-term boundary / 3 (3 days ≈ 1 year)."
                .to_string(),
            "Luck pillar dates are approximate (tropical years); schools differ on year length."
                .to_string(),
        ];
        if days < 0.01 {
            luck_notes
                .push("Birth is on a solar-term boundary; the adjacent boundary was used.".into());
        }
        let mut list = Vec::with_capacity(8);
        for k in 1..=8i64 {
            let shift = if forward { k } else { -k };
            let pillar = month_pillar.shift(shift);
            let start = start_age + 10.0 * (k - 1) as f64;
            let end = start + 10.0;
            let start_jd = jd + start * 365.2422;
            list.push(LuckPillar {
                pillar,
                start_age: start,
                end_age: end,
                start_jd,
            });
        }
        LuckCycles {
            forward,
            start_age,
            pillars: list,
            notes: luck_notes,
        }
    });

    Ok(BaziChart {
        moment,
        local_time: local,
        time_used,
        use_true_solar_time: options.use_true_solar_time,
        pillars,
        day_master: day_pillar.stem,
        year_animal: year_pillar.branch.animal(),
        month_offset,
        element_counts,
        hidden_element_counts,
        luck,
        notes,
    })
}

/// Convenience wrapper using default options.
pub fn compute_bazi_default(moment: Moment) -> Result<BaziChart> {
    compute_bazi(moment, None, &BaziOptions::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::parse_offset;

    fn chart_at(s: &str, opts: &BaziOptions) -> BaziChart {
        let m = Moment::parse(s, 0).unwrap();
        compute_bazi(m, None, opts).unwrap()
    }

    #[test]
    fn day_pillar_reference() {
        // 2000-01-01 is Wu Wu day (index 54) in the standard cycle.
        let c = chart_at("2000-01-01 12:00", &BaziOptions::default());
        assert_eq!(c.pillars[2], Pillar::new(4, 6));
        assert_eq!(c.pillars[2].stem.chinese(), "戊");
        assert_eq!(c.pillars[2].branch.chinese(), "午");
        assert_eq!(c.day_master, Stem(4));
    }

    #[test]
    fn full_chart_2000_01_01_noon_utc() {
        let c = chart_at("2000-01-01 12:00", &BaziOptions::default());
        // Before Li Chun 2000 → Ji Mao year; Zi month of a Ji year is Bing Zi.
        assert_eq!(c.pillars[0], Pillar::new(5, 3));
        assert_eq!(c.pillars[1], Pillar::new(2, 0));
        assert_eq!(c.pillars[2], Pillar::new(4, 6));
        // Wu day, noon = Wu hour → Wu Wu hour.
        assert_eq!(c.pillars[3], Pillar::new(4, 6));
        assert_eq!(c.year_animal, "Rabbit");
        assert_eq!(c.pillars[0].stem.english(), "Ji");
    }

    #[test]
    fn li_chun_switches_year_and_month() {
        let before = chart_at("2024-02-04 07:00", &BaziOptions::default());
        let after = chart_at("2024-02-04 10:00", &BaziOptions::default());
        // 2023 = Gui Mao; 2024 = Jia Chen.
        assert_eq!(before.pillars[0], Pillar::new(9, 3));
        assert_eq!(after.pillars[0], Pillar::new(0, 4));
        // Gui year Chou month = Yi Chou; Jia year Yin month = Bing Yin.
        assert_eq!(before.pillars[1], Pillar::new(1, 1));
        assert_eq!(after.pillars[1], Pillar::new(2, 2));
    }

    #[test]
    fn hour_pillar_five_rats_rule() {
        // Jia/Ji day: Zi hour is Jia Zi. At 00:30 on 2000-01-01 (Wu? no, day is Wu Wu).
        // Use 2024-02-10, a Jia Chen year; we only need the hour stem rule for the
        // actual day stem via the day pillar.
        let m = Moment::parse("2024-02-10 00:30 +07:00", 0).unwrap();
        let c = compute_bazi(m, None, &BaziOptions::default()).unwrap();
        let zi_stem = (c.pillars[2].stem.0 % 5) * 2;
        assert_eq!(c.pillars[3].branch, Branch(0));
        assert_eq!(c.pillars[3].stem, Stem(zi_stem));
        // 13:00 must be the Wei hour (branch 7).
        let m2 = Moment::parse("2024-02-10 13:00 +07:00", 0).unwrap();
        let c2 = compute_bazi(m2, None, &BaziOptions::default()).unwrap();
        assert_eq!(c2.pillars[3].branch, Branch(7));
    }

    #[test]
    fn ten_gods_sanity() {
        // Jia day master: Jia = Friend, Yi = Rob Wealth, Bing = Eating God,
        // Geng = Seven Killings, Gui = Direct Resource.
        assert_eq!(TenGod::from_stems(Stem(0), Stem(0)), TenGod::Friend);
        assert_eq!(TenGod::from_stems(Stem(0), Stem(1)), TenGod::RobWealth);
        assert_eq!(TenGod::from_stems(Stem(0), Stem(2)), TenGod::EatingGod);
        assert_eq!(TenGod::from_stems(Stem(0), Stem(6)), TenGod::SevenKillings);
        assert_eq!(TenGod::from_stems(Stem(0), Stem(9)), TenGod::DirectResource);
    }

    #[test]
    fn true_solar_time_needs_longitude_and_changes_time() {
        let m = Moment::parse("2024-01-01 12:00 +07:00", 0).unwrap();
        let opts = BaziOptions {
            use_true_solar_time: true,
            ..Default::default()
        };
        assert!(compute_bazi(m, None, &opts).is_err());
        let c = compute_bazi(m, Some(100.5), &opts).unwrap();
        // Bangkok is 4.5° west of its +07:00 meridian → about −18 min, minus EoT.
        assert!(c.time_used.hour == 11 && c.time_used.minute < 50);
    }

    #[test]
    fn luck_direction_and_start_age() {
        let male = BaziOptions {
            gender: Some(Gender::Male),
            ..Default::default()
        };
        let female = BaziOptions {
            gender: Some(Gender::Female),
            ..Default::default()
        };
        // Jia Chen year (Yang): male forward, female backward.
        let m = Moment::parse("2024-06-01 12:00 +07:00", 0).unwrap();
        let cm = compute_bazi(m, None, &male).unwrap();
        let cf = compute_bazi(m, None, &female).unwrap();
        let lm = cm.luck.unwrap();
        let lf = cf.luck.unwrap();
        assert!(lm.forward);
        assert!(!lf.forward);
        assert!(lm.start_age > 0.0 && lm.start_age < 11.0);
        assert_eq!(lm.pillars.len(), 8);
        assert_eq!(lm.pillars[0].pillar, cm.pillars[1].shift(1));
        assert_eq!(lf.pillars[0].pillar, cf.pillars[1].shift(-1));
    }

    #[test]
    fn parse_offset_reexport_used() {
        // Keep the import exercised in this module.
        assert_eq!(parse_offset("+07:00").unwrap(), 420);
    }

    #[test]
    fn annual_and_monthly_pillars() {
        assert_eq!(annual_pillar(1984), Pillar::new(0, 0)); // Jia Zi
        assert_eq!(annual_pillar(2023), Pillar::new(9, 3)); // Gui Mao
        assert_eq!(annual_pillar(2024), Pillar::new(0, 4)); // Jia Chen
        assert_eq!(annual_pillar(2025), Pillar::new(1, 5)); // Yi Si
        assert_eq!(annual_pillar(2026), Pillar::new(2, 6)); // Bing Wu

        // Jia year: Yin month is Bing Yin; the sequence ends with Ding Chou.
        let months = monthly_pillars(2024);
        assert_eq!(months[0], Pillar::new(2, 2));
        assert_eq!(months[1], Pillar::new(3, 3));
        assert_eq!(months[11], Pillar::new(3, 1));
        for (i, month) in months.iter().enumerate() {
            assert_eq!(month.branch, Branch((2 + i) % 12));
        }
        // Gui year: Yin month is Jia Yin; Chou month is Yi Chou.
        let months = monthly_pillars(2023);
        assert_eq!(months[0], Pillar::new(0, 2));
        assert_eq!(months[11], Pillar::new(1, 1));
    }

    #[test]
    fn stem_and_branch_interactions() {
        // Jia Zi + Ji Wu: Jia–Ji stem combination and Zi–Wu branch clash.
        let pillars = [Pillar::new(0, 0), Pillar::new(5, 6)];
        let found = analyze_interactions(&pillars);
        assert!(found
            .iter()
            .any(|x| x.kind == InteractionKind::StemCombination
                && x.pillar_indices == vec![0, 1]
                && x.label == "甲–己"));
        assert!(found
            .iter()
            .any(|x| x.kind == InteractionKind::BranchClash && x.label == "子–午"));
        assert!(InteractionKind::StemCombination.is_harmonious());
        assert!(!InteractionKind::BranchClash.is_harmonious());

        // Jia–Geng stem clash.
        let found = analyze_interactions(&[Pillar::new(0, 0), Pillar::new(6, 6)]);
        assert!(found
            .iter()
            .any(|x| x.kind == InteractionKind::StemClash && x.label == "甲–庚"));
        // Wu (earth) and Ren do not form a stem clash.
        let found = analyze_interactions(&[Pillar::new(4, 6), Pillar::new(8, 6)]);
        assert!(
            !found.iter().any(|x| x.kind == InteractionKind::StemClash),
            "{found:?}"
        );

        // Zi–Chou six harmony.
        let found = analyze_interactions(&[Pillar::new(0, 0), Pillar::new(5, 1)]);
        assert!(found
            .iter()
            .any(|x| x.kind == InteractionKind::BranchSixHarmony && x.label == "子–丑"));

        // Zi–Wei harm and Zi–You destruction.
        let found = analyze_interactions(&[Pillar::new(0, 0), Pillar::new(0, 7)]);
        assert!(found.iter().any(|x| x.kind == InteractionKind::BranchHarm));
        let found = analyze_interactions(&[Pillar::new(0, 0), Pillar::new(0, 9)]);
        assert!(found
            .iter()
            .any(|x| x.kind == InteractionKind::BranchDestruction));
    }

    #[test]
    fn three_way_interactions() {
        // Shen–Zi–Chen three harmony → Water.
        let found =
            analyze_interactions(&[Pillar::new(0, 8), Pillar::new(0, 0), Pillar::new(0, 4)]);
        let group = found
            .iter()
            .find(|x| x.kind == InteractionKind::BranchThreeHarmony)
            .expect("Shen–Zi–Chen three harmony");
        assert_eq!(group.element, Some(Element::Water));
        assert_eq!(group.pillar_indices, vec![0, 1, 2]);
        assert!(!found.iter().any(|x| x.kind == InteractionKind::BranchClash));

        // Yin–Mao–Chen directional meeting → Wood (also Mao–Chen harm).
        let found =
            analyze_interactions(&[Pillar::new(0, 2), Pillar::new(1, 3), Pillar::new(2, 4)]);
        let group = found
            .iter()
            .find(|x| x.kind == InteractionKind::BranchDirectionalMeeting)
            .expect("Yin–Mao–Chen directional meeting");
        assert_eq!(group.element, Some(Element::Wood));
        assert!(found
            .iter()
            .any(|x| x.kind == InteractionKind::BranchHarm && x.label == "卯–辰"));
    }

    #[test]
    fn natal_and_annual_interactions_on_a_chart() {
        let m = Moment::parse("2000-01-01 12:00", 0).unwrap();
        let chart = compute_bazi(m, None, &BaziOptions::default()).unwrap();
        let found = chart.interactions();
        let clashes = found
            .iter()
            .filter(|x| x.kind == InteractionKind::BranchClash)
            .count();
        let destructions = found
            .iter()
            .filter(|x| x.kind == InteractionKind::BranchDestruction)
            .count();
        // Month Zi clashes both Wu branches; year Mao is broken by both Wu.
        assert_eq!(clashes, 2, "{found:?}");
        assert_eq!(destructions, 2, "{found:?}");

        let annual = chart.annual_pillars(2024, 3);
        assert_eq!(annual.len(), 3);
        assert_eq!(annual[0].pillar, Pillar::new(0, 4)); // 2024 Jia Chen
        assert_eq!(annual[2].pillar, Pillar::new(2, 6)); // 2026 Bing Wu
        assert_eq!(annual[2].ten_god, TenGod::IndirectResource);
        for year in &annual {
            assert!(year
                .interactions
                .iter()
                .all(|x| x.pillar_indices.contains(&4)));
        }
        // Annual Chen harms the natal year branch Mao.
        assert!(annual[0]
            .interactions
            .iter()
            .any(|x| x.kind == InteractionKind::BranchHarm && x.label == "卯–辰"));
        assert_eq!(chart.monthly_pillars(2024)[0], Pillar::new(2, 2));
    }
}
