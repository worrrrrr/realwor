use crate::base::{builtin, KnowledgeBase};
use crate::entry::{is_valid_domain, is_valid_entry_type, Confidence, Entry, Epistemic};
use crate::time::age_in_days;
use std::collections::HashSet;

/// A pair of entries whose titles/aliases are suspiciously similar.
#[derive(Debug, Clone, PartialEq)]
pub struct DuplicateCandidate {
    pub first_id: String,
    pub second_id: String,
    pub reason: String,
    pub similarity: f64,
}

/// A declared contradiction pair. `symmetric` is false when only one side
/// lists the other (a lint warning).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContradictionPair {
    pub first_id: String,
    pub second_id: String,
    pub symmetric: bool,
}

/// Result of `realwor knowledge lint`.
#[derive(Debug, Clone, PartialEq)]
pub struct LintReport {
    pub duplicates: Vec<DuplicateCandidate>,
    pub contradictions: Vec<ContradictionPair>,
    pub stale_entries: Vec<String>,
    pub symbolic_high_confidence: Vec<String>,
    pub invalid_domains: Vec<String>,
    pub invalid_entry_types: Vec<String>,
    pub symbolic_missing_note: Vec<String>,
}

impl LintReport {
    /// Clean means no duplicate candidates, no asymmetric contradictions, no
    /// stale empirical/formal entries and no symbolic high-confidence entries
    /// lacking a primary source.
    pub fn is_clean(&self) -> bool {
        self.duplicates.is_empty()
            && self.contradictions.iter().all(|pair| pair.symmetric)
            && self.stale_entries.is_empty()
            && self.symbolic_high_confidence.is_empty()
            && self.invalid_domains.is_empty()
            && self.invalid_entry_types.is_empty()
            && self.symbolic_missing_note.is_empty()
    }

    pub fn warning_count(&self) -> usize {
        self.duplicates.len()
            + self
                .contradictions
                .iter()
                .filter(|pair| !pair.symmetric)
                .count()
            + self.stale_entries.len()
            + self.symbolic_high_confidence.len()
            + self.invalid_domains.len()
            + self.invalid_entry_types.len()
            + self.symbolic_missing_note.len()
    }
}

fn is_thai_char(ch: char) -> bool {
    ('\u{0E00}'..='\u{0E7F}').contains(&ch)
}

fn is_thai_combining_mark(ch: char) -> bool {
    matches!(ch as u32, 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E)
}

/// Lower-case, trim, collapse internal whitespace and strip Thai combining
/// marks. Used only for comparison; stored values are untouched.
pub fn normalize_for_compare(value: &str) -> String {
    let lowered: String = value.chars().flat_map(char::to_lowercase).collect();
    let stripped: String = lowered
        .chars()
        .filter(|ch| !is_thai_combining_mark(*ch))
        .collect();
    stripped.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn levenshtein_chars(a: &[char], b: &[char]) -> usize {
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    let mut current = vec![0usize; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        current[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            current[j + 1] = (previous[j + 1] + 1)
                .min(current[j] + 1)
                .min(previous[j] + cost);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[b.len()]
}

fn bigrams(text: &str) -> HashSet<(char, char)> {
    let chars: Vec<char> = text.chars().filter(|ch| !ch.is_whitespace()).collect();
    let mut set = HashSet::new();
    for window in chars.windows(2) {
        set.insert((window[0], window[1]));
    }
    set
}

struct NameInfo {
    normalized: String,
    bigrams: Option<HashSet<(char, char)>>,
    chars: Vec<char>,
}

impl NameInfo {
    fn new(name: &str) -> Self {
        let normalized = normalize_for_compare(name);
        let has_thai = normalized.chars().any(is_thai_char);
        Self {
            bigrams: if has_thai {
                Some(bigrams(&normalized))
            } else {
                None
            },
            chars: normalized.chars().collect(),
            normalized,
        }
    }
}

fn name_similarity(left: &NameInfo, right: &NameInfo) -> Option<(&'static str, f64)> {
    if left.normalized.is_empty() || right.normalized.is_empty() {
        return None;
    }
    if left.normalized == right.normalized {
        return Some(("exact", 1.0));
    }
    if left.bigrams.is_some() || right.bigrams.is_some() {
        let empty = HashSet::new();
        let left_set = left.bigrams.as_ref().unwrap_or(&empty);
        let right_set = right.bigrams.as_ref().unwrap_or(&empty);
        if left_set.is_empty() || right_set.is_empty() {
            return None;
        }
        let intersection = left_set.intersection(right_set).count();
        let union = left_set.union(right_set).count();
        let similarity = intersection as f64 / union as f64;
        if similarity >= 0.85 {
            return Some(("thai-bigram", similarity));
        }
        return None;
    }
    if left.chars.len().abs_diff(right.chars.len()) > 2 {
        return None;
    }
    // Requiring the same first character avoids treating a negated prefix
    // (for example "supervised" / "unsupervised") as a duplicate.
    if left.chars.first() != right.chars.first() {
        return None;
    }
    let distance = levenshtein_chars(&left.chars, &right.chars);
    if distance <= 2 {
        let max_len = left.chars.len().max(right.chars.len()).max(1) as f64;
        return Some(("en-edit-distance", 1.0 - distance as f64 / max_len));
    }
    None
}

fn entry_names(entry: &Entry) -> Vec<NameInfo> {
    let mut names: Vec<NameInfo> = Vec::with_capacity(2 + entry.aliases.len());
    names.push(NameInfo::new(&entry.title_th));
    names.push(NameInfo::new(&entry.title_en));
    names.extend(entry.aliases.iter().map(|alias| NameInfo::new(alias)));
    names
}

fn compare_name_sets(left: &[NameInfo], right: &[NameInfo]) -> Option<(String, f64)> {
    let mut best: Option<(String, f64)> = None;
    for left_name in left {
        for right_name in right {
            if let Some((kind, similarity)) = name_similarity(left_name, right_name) {
                if best
                    .as_ref()
                    .is_none_or(|(_, best_similarity)| similarity > *best_similarity)
                {
                    best = Some((
                        format!(
                            "{kind}: '{}' ~ '{}'",
                            left_name.normalized, right_name.normalized
                        ),
                        similarity,
                    ));
                }
            }
        }
    }
    best
}

pub(crate) fn duplicate_against(
    existing: &[Entry],
    candidate: &Entry,
) -> Option<DuplicateCandidate> {
    let candidate_names = entry_names(candidate);
    let mut best: Option<DuplicateCandidate> = None;
    for entry in existing {
        if entry.id == candidate.id {
            continue;
        }
        let existing_names = entry_names(entry);
        if let Some((reason, similarity)) = compare_name_sets(&candidate_names, &existing_names) {
            let candidate_match = DuplicateCandidate {
                first_id: candidate.id.clone(),
                second_id: entry.id.clone(),
                reason,
                similarity,
            };
            if best
                .as_ref()
                .is_none_or(|current| similarity > current.similarity)
            {
                best = Some(candidate_match);
            }
        }
    }
    best
}

/// True when a source looks like a primary/canonical text. This is a small
/// documented heuristic for the lint check; not a bibliographic verifier.
pub fn is_primary_source(source: &str) -> bool {
    let source = source.trim().to_lowercase();
    if source.is_empty() || source.starts_with("unverified:") {
        return false;
    }
    const MARKERS: [&str; 18] = [
        "primary",
        "canonical",
        "classical",
        "brihat parashara",
        "parashara",
        "hora shastra",
        "tetrabiblos",
        "ptolemy",
        "christian astrology",
        "lilly",
        "placidus de titis",
        "primum mobile",
        "yuanhai ziping",
        "sanming tonghui",
        "i ching",
        "ra uru hu",
        "human design system",
        "rave bodygraph",
    ];
    MARKERS.iter().any(|marker| source.contains(marker))
}

/// Marker check used by lint for the required not-empirical-causation note.
pub fn has_not_empirical_note(entry: &Entry) -> bool {
    const MARKERS: [&str; 6] = [
        "not an empirical",
        "not empirical",
        "not a claim of empirical",
        "no empirical causation",
        "ไม่ใช่ข้ออ้างเชิงประจักษ์",
        "ไม่ใช่ข้อสรุปเชิงประจักษ์",
    ];
    let haystack = format!(
        "{} {} {} {}",
        entry.summary_th, entry.summary_en, entry.body_th, entry.body_en
    )
    .to_lowercase();
    MARKERS.iter().any(|marker| haystack.contains(marker))
}

impl KnowledgeBase {
    /// Find duplicate candidates among all entries using normalized
    /// title/alias comparison.
    pub fn find_duplicates(&self) -> Vec<DuplicateCandidate> {
        let names: Vec<Vec<NameInfo>> = self.entries.iter().map(entry_names).collect();
        let mut candidates = Vec::new();
        for (i, left) in self.entries.iter().enumerate() {
            for (j, right) in self.entries.iter().enumerate().skip(i + 1) {
                if let Some((reason, similarity)) = compare_name_sets(&names[i], &names[j]) {
                    let (first_id, second_id) = if left.id <= right.id {
                        (left.id.clone(), right.id.clone())
                    } else {
                        (right.id.clone(), left.id.clone())
                    };
                    candidates.push(DuplicateCandidate {
                        first_id,
                        second_id,
                        reason,
                        similarity,
                    });
                }
            }
        }
        candidates.sort_by(|a, b| {
            a.first_id
                .cmp(&b.first_id)
                .then_with(|| a.second_id.cmp(&b.second_id))
        });
        candidates
    }

    /// Full lint report: duplicates, contradiction pairs, stale entries and
    /// symbolic high-confidence entries without a primary source.
    pub fn lint(&self) -> LintReport {
        let duplicates = self.find_duplicates();

        let mut contradiction_pairs: Vec<ContradictionPair> = Vec::new();
        let mut seen_pairs: HashSet<(String, String)> = HashSet::new();
        for entry in &self.entries {
            for target in &entry.contradicts {
                let Some(other) = self.get(target) else {
                    continue;
                };
                let mut pair = [entry.id.clone(), other.id.clone()];
                pair.sort();
                let key = (pair[0].clone(), pair[1].clone());
                if !seen_pairs.insert(key) {
                    continue;
                }
                let symmetric = other.contradicts.iter().any(|back| back == &entry.id);
                contradiction_pairs.push(ContradictionPair {
                    first_id: pair[0].clone(),
                    second_id: pair[1].clone(),
                    symmetric,
                });
            }
        }
        contradiction_pairs.sort_by(|a, b| {
            a.first_id
                .cmp(&b.first_id)
                .then_with(|| a.second_id.cmp(&b.second_id))
        });

        let stale_entries: Vec<String> = self
            .entries
            .iter()
            .filter(|entry| {
                matches!(entry.epistemic, Epistemic::Empirical | Epistemic::Formal)
                    && age_in_days(&entry.last_reviewed).is_some_and(|days| days > 180)
            })
            .map(|entry| entry.id.clone())
            .collect();

        let symbolic_high_confidence: Vec<String> = self
            .entries
            .iter()
            .filter(|entry| {
                entry.epistemic == Epistemic::Symbolic
                    && entry.confidence == Confidence::High
                    && !is_primary_source(&entry.source)
            })
            .map(|entry| entry.id.clone())
            .collect();

        let invalid_domains: Vec<String> = self
            .entries
            .iter()
            .filter(|entry| !is_valid_domain(&entry.domain))
            .map(|entry| entry.id.clone())
            .collect();
        let invalid_entry_types: Vec<String> = self
            .entries
            .iter()
            .filter(|entry| !is_valid_entry_type(&entry.entry_type))
            .map(|entry| entry.id.clone())
            .collect();
        // A symbolic system is covered when at least one entry in its domain
        // carries the not-empirical-causation note (the bundled origin and
        // domain-overview entries provide that coverage).
        let covered_domains: HashSet<&str> = self
            .entries
            .iter()
            .filter(|entry| entry.epistemic == Epistemic::Symbolic && has_not_empirical_note(entry))
            .map(|entry| entry.domain.as_str())
            .collect();
        let symbolic_missing_note: Vec<String> = self
            .entries
            .iter()
            .filter(|entry| {
                entry.epistemic == Epistemic::Symbolic
                    && !covered_domains.contains(entry.domain.as_str())
            })
            .map(|entry| entry.id.clone())
            .collect();

        LintReport {
            duplicates,
            contradictions: contradiction_pairs,
            stale_entries,
            symbolic_high_confidence,
            invalid_domains,
            invalid_entry_types,
            symbolic_missing_note,
        }
    }
}

/// Duplicate candidates in the bundled dataset.
pub fn find_duplicates() -> Vec<DuplicateCandidate> {
    builtin().find_duplicates()
}

/// Lint report for the bundled dataset.
pub fn lint() -> LintReport {
    builtin().lint()
}
