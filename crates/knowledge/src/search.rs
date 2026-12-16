use crate::base::{builtin, KnowledgeBase};
use crate::entry::{Entry, Epistemic, KnowledgeError};
use std::collections::{HashMap, HashSet};

const K1: f64 = 1.2;
const B: f64 = 0.75;
/// Field weights: title, aliases, tags, summary, body.
const FIELD_WEIGHTS: [f64; 5] = [3.0, 2.0, 2.0, 1.0, 0.5];

/// A ranked search hit. `score` is the weighted BM25F score.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit<'a> {
    pub entry: &'a Entry,
    pub score: f64,
}

impl<'a> Hit<'a> {
    /// The matched entry id.
    pub fn id(&self) -> &'a str {
        &self.entry.id
    }
}

impl KnowledgeBase {
    /// Search with BM25 ranking. `epistemic` optionally restricts the corpus
    /// before scoring (so IDF reflects the filtered set).
    pub fn search(&self, query: &str, epistemic: Option<Epistemic>) -> Vec<&Entry> {
        self.search_ranked_filtered(query, None, epistemic)
            .into_iter()
            .map(|hit| hit.entry)
            .collect()
    }

    /// Search entries in one category.
    pub fn search_in_category(&self, query: &str, category: &str) -> Vec<&Entry> {
        self.search_ranked_filtered(query, Some(category), None)
            .into_iter()
            .map(|hit| hit.entry)
            .collect()
    }

    /// Search entries in one category within one epistemic layer.
    pub fn search_in_category_with_epistemic(
        &self,
        query: &str,
        category: &str,
        epistemic: Option<Epistemic>,
    ) -> Vec<&Entry> {
        self.search_ranked_filtered(query, Some(category), epistemic)
            .into_iter()
            .map(|hit| hit.entry)
            .collect()
    }

    /// Ranked search over all entries (backwards-compatible helper).
    pub fn search_ranked(&self, query: &str) -> Vec<Hit<'_>> {
        self.search_ranked_filtered(query, None, None)
    }

    /// Ranked search restricted by epistemic layer.
    pub fn search_ranked_with_epistemic(
        &self,
        query: &str,
        epistemic: Option<Epistemic>,
    ) -> Vec<Hit<'_>> {
        self.search_ranked_filtered(query, None, epistemic)
    }

    /// Internal general form: filter by category/epistemic, then BM25-rank.
    pub fn search_ranked_filtered(
        &self,
        query: &str,
        category: Option<&str>,
        epistemic: Option<Epistemic>,
    ) -> Vec<Hit<'_>> {
        self.search_ranked_full(query, category, None, None, epistemic, None)
    }

    /// Ranked search with category/domain/entry-type/epistemic filters.
    pub fn search_ranked_with_filters(
        &self,
        query: &str,
        category: Option<&str>,
        domain: Option<&str>,
        entry_type: Option<&str>,
        epistemic: Option<Epistemic>,
    ) -> Vec<Hit<'_>> {
        self.search_ranked_full(query, category, domain, entry_type, epistemic, None)
    }

    /// Full ranked search. `allowed_ids` optionally restricts candidates to an
    /// index result set (the SQLite FTS5 index uses this).
    pub fn search_ranked_full(
        &self,
        query: &str,
        category: Option<&str>,
        domain: Option<&str>,
        entry_type: Option<&str>,
        epistemic: Option<Epistemic>,
        allowed_ids: Option<&HashSet<String>>,
    ) -> Vec<Hit<'_>> {
        let entries: Vec<&Entry> = self
            .entries
            .iter()
            .filter(|entry| {
                category.is_none_or(|category| entry.in_category(category))
                    && domain.is_none_or(|domain| entry.domain.eq_ignore_ascii_case(domain.trim()))
                    && entry_type.is_none_or(|entry_type| {
                        entry.entry_type.eq_ignore_ascii_case(entry_type.trim())
                    })
                    && epistemic.is_none_or(|layer| entry.epistemic == layer)
            })
            .collect();
        let hits = rank(&entries, query);
        // Rank over the full filtered corpus (so IDF/min-score are stable) and
        // then use the FTS5 index result set as a candidate filter.
        if let Some(ids) = allowed_ids {
            hits.into_iter()
                .filter(|hit| ids.contains(&hit.entry.id))
                .collect()
        } else {
            hits
        }
    }

    /// Entries carrying `tag`, ranked through the same BM25 pipeline using the
    /// tag itself as the query.
    pub fn by_tag(&self, tag: &str) -> Vec<&Entry> {
        let wanted = tag.trim();
        let entries: Vec<&Entry> = self
            .entries
            .iter()
            .filter(|entry| entry.has_tag(wanted))
            .collect();
        rank(&entries, wanted)
            .into_iter()
            .map(|hit| hit.entry)
            .collect()
    }
}

/// Search the bundled knowledge base, best matches first.
pub fn search(query: &str) -> Vec<&'static Entry> {
    builtin().search(query, None)
}

/// Search the bundled knowledge base restricted to one epistemic layer.
pub fn search_with_epistemic(query: &str, epistemic: Option<Epistemic>) -> Vec<&'static Entry> {
    builtin().search(query, epistemic)
}

/// Ranked search over the bundled knowledge base.
pub fn search_ranked(query: &str) -> Vec<Hit<'static>> {
    builtin().search_ranked(query)
}

/// Search the bundled knowledge base inside one category.
pub fn search_in_category(query: &str, category: &str) -> Vec<&'static Entry> {
    builtin().search_in_category(query, category)
}

/// Bundled entries carrying a tag, ranked by BM25.
pub fn by_tag(tag: &str) -> Vec<&'static Entry> {
    builtin().by_tag(tag)
}

/// Semantic search hook. Not implemented until an embedding provider exists.
pub fn search_semantic(_query: &str, _limit: usize) -> Result<Vec<Hit<'static>>, KnowledgeError> {
    Err(KnowledgeError::NotImplemented)
}

/// Semantic search hook on a knowledge base. Always returns
/// [`KnowledgeError::NotImplemented`] for now.
impl KnowledgeBase {
    pub fn search_semantic(
        &self,
        _query: &str,
        _limit: usize,
    ) -> Result<Vec<Hit<'_>>, KnowledgeError> {
        Err(KnowledgeError::NotImplemented)
    }
}

struct Doc<'a> {
    entry: &'a Entry,
    fields: [HashMap<String, u32>; 5],
    weighted_len: f64,
}

fn is_thai_char(ch: char) -> bool {
    ('\u{0E00}'..='\u{0E7F}').contains(&ch)
}

/// Build search terms from text: Latin/digit runs become lower-case tokens,
/// Thai runs become character bigrams (using `char` iteration, never bytes).
pub(crate) fn terms_from_text(text: &str) -> Vec<String> {
    let lower = text.to_lowercase();
    let mut terms = Vec::new();
    let mut run = String::new();
    let mut run_has_thai = false;

    fn flush(run: &mut String, run_has_thai: &mut bool, terms: &mut Vec<String>) {
        if run.is_empty() {
            return;
        }
        let chars: Vec<char> = run.chars().collect();
        if *run_has_thai {
            if chars.len() >= 2 {
                for window in chars.windows(2) {
                    terms.push(window.iter().collect());
                }
            }
        } else {
            terms.push(run.clone());
        }
        run.clear();
        *run_has_thai = false;
    }

    for ch in lower.chars() {
        if ch.is_alphanumeric() || is_thai_char(ch) {
            if is_thai_char(ch) {
                run_has_thai = true;
            }
            run.push(ch);
        } else {
            flush(&mut run, &mut run_has_thai, &mut terms);
        }
    }
    flush(&mut run, &mut run_has_thai, &mut terms);
    terms
}

pub(crate) fn query_terms(query: &str) -> Vec<String> {
    let mut terms = Vec::new();
    let mut seen = HashSet::new();
    for term in terms_from_text(query.trim()) {
        if seen.insert(term.clone()) {
            terms.push(term);
        }
    }
    terms
}

fn make_doc(entry: &Entry) -> Doc<'_> {
    let field_texts: [String; 5] = [
        format!("{} {}", entry.title_th, entry.title_en),
        entry.aliases.join(" "),
        entry.tags.join(" "),
        format!("{} {}", entry.summary_th, entry.summary_en),
        format!("{} {}", entry.body_th, entry.body_en),
    ];
    let fields: [HashMap<String, u32>; 5] = std::array::from_fn(|index| {
        let mut counts = HashMap::new();
        for term in terms_from_text(&field_texts[index]) {
            *counts.entry(term).or_insert(0u32) += 1;
        }
        counts
    });
    let weighted_len = fields
        .iter()
        .enumerate()
        .map(|(index, field)| {
            FIELD_WEIGHTS[index] * field.values().map(|count| *count as f64).sum::<f64>()
        })
        .sum();
    Doc {
        entry,
        fields,
        weighted_len,
    }
}

fn fallback_substring<'a>(entries: &[&'a Entry], query: &str) -> Vec<Hit<'a>> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    let compact: String = needle.chars().filter(|ch| !ch.is_whitespace()).collect();
    let mut hits = Vec::new();
    for entry in entries {
        let candidates: [(Vec<&str>, f64); 5] = [
            (vec![&entry.title_th, &entry.title_en], 10.0),
            (entry.aliases.iter().map(String::as_str).collect(), 7.0),
            (entry.tags.iter().map(String::as_str).collect(), 7.0),
            (vec![&entry.summary_th, &entry.summary_en], 4.0),
            (vec![&entry.body_th, &entry.body_en], 2.0),
        ];
        let mut best = 0.0f64;
        for (fields, weight) in candidates {
            for field in fields {
                let lower = field.to_lowercase();
                let field_compact: String =
                    lower.chars().filter(|ch| !ch.is_whitespace()).collect();
                if lower.contains(&needle) || field_compact.contains(&compact) {
                    best = best.max(weight);
                }
            }
        }
        if best > 0.0 {
            hits.push(Hit { entry, score: best });
        }
    }
    hits.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.entry.id.cmp(&b.entry.id))
    });
    hits
}

pub(crate) fn rank<'a>(entries: &[&'a Entry], query: &str) -> Vec<Hit<'a>> {
    if entries.is_empty() || query.trim().is_empty() {
        return Vec::new();
    }
    let terms = query_terms(query);
    if terms.is_empty() {
        return Vec::new();
    }
    let docs: Vec<Doc<'a>> = entries.iter().map(|entry| make_doc(entry)).collect();
    let n = docs.len() as f64;
    let total_len: f64 = docs.iter().map(|doc| doc.weighted_len).sum();
    let avgdl = if total_len > 0.0 { total_len / n } else { 1.0 };

    // Document frequency over all indexed terms (the bigram/token index).
    let mut df: HashMap<&str, usize> = HashMap::new();
    for doc in &docs {
        let mut seen: HashSet<&str> = HashSet::new();
        for field in &doc.fields {
            for term in field.keys() {
                if seen.insert(term.as_str()) {
                    *df.entry(term.as_str()).or_insert(0) += 1;
                }
            }
        }
    }

    let mut hits = Vec::with_capacity(docs.len());
    let thai_query = query.chars().any(is_thai_char);
    for doc in &docs {
        let mut score = 0.0f64;
        let mut matched_terms = 0usize;
        let norm = K1 * (1.0 - B + B * doc.weighted_len / avgdl);
        for term in &terms {
            let document_frequency = df.get(term.as_str()).copied().unwrap_or(0);
            if document_frequency == 0 {
                continue;
            }
            let idf = (1.0
                + (n - document_frequency as f64 + 0.5) / (document_frequency as f64 + 0.5))
                .ln();
            let mut weighted_tf = 0.0f64;
            for (index, field) in doc.fields.iter().enumerate() {
                if let Some(count) = field.get(term) {
                    weighted_tf += FIELD_WEIGHTS[index] * f64::from(*count);
                }
            }
            if weighted_tf > 0.0 {
                matched_terms += 1;
                score += idf * (weighted_tf * (K1 + 1.0)) / (weighted_tf + norm);
            }
        }
        // Require at least 80% of the query's Thai bigrams to match. Matching
        // any single bigram (the old behavior) returned nearly the whole corpus.
        let coverage_ok = !thai_query || matched_terms * 5 >= terms.len() * 4;
        if score > 0.0 && coverage_ok {
            hits.push(Hit {
                entry: doc.entry,
                score,
            });
        }
    }

    if hits.is_empty() {
        return fallback_substring(entries, query);
    }

    hits.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.entry.id.cmp(&b.entry.id))
    });
    hits
}
