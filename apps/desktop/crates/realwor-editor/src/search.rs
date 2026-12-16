//! Literal search and replace over UTF-8 text.
//!
//! # Semantics
//!
//! * Patterns are **literal strings**, never regular expressions. Replacement strings are
//!   literal too: there is no `$1` capture expansion.
//! * Matching is left-to-right and non-overlapping. An empty pattern matches nothing.
//! * `case_sensitive: false` uses Unicode lowercase mapping per character
//!   (`char::to_lowercase`), not full Unicode case folding: for example `ß` does not match
//!   `SS`, and no Turkish/Azerbaijani locale tailoring is applied. A match always covers
//!   whole original characters, even when a character lowercases to several characters.
//! * `whole_word: true` rejects matches whose neighbouring characters (in the original
//!   text) are alphanumeric or `_`.
//! * `wrap: true` lets [`find_next`] wrap from the end to the first match and
//!   [`find_previous`] wrap from the start to the last match. It has no effect on
//!   [`find_all`] or replacement.
//! * All positions are byte offsets into the searched text. Offsets inside a search result
//!   are always character boundaries.
//!
//! # Next/previous
//!
//! * [`find_next`] returns the first match whose `start >= from`.
//! * [`find_previous`] returns the last match whose `start < from`.
//! * A `from` that is out of bounds is clamped to the text length, and a `from` inside a
//!   multi-byte character is rounded down to the previous character boundary.
//!
//! # Results across edits
//!
//! Search results are offsets into a specific version of the text, so an edit can shift or
//! invalidate them. Two tools cover this:
//!
//! * The free functions and the `EditorDocument::{search_all, find_next, find_previous}`
//!   helpers always compute against the current text.
//! * [`SearchSession`] caches the matches together with the document revision they were
//!   computed for. After an edit, call [`SearchSession::refresh`] (or
//!   [`SearchSession::refresh_document`]); when the revision changed, the session
//!   recomputes all matches on the new text. Cached matches are never silently "shifted",
//!   so there is no risk of stale offsets being reported as current. Use
//!   [`SearchSession::recompute`] to force recomputation even when the revision looks
//!   unchanged (for example when searching a [`crate::TextBuffer`] that has no revision).

use std::ops::Range;

use crate::buffer::EditError;
use crate::document::EditorDocument;

/// Options controlling literal matching and navigation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchOptions {
    /// Match case exactly.
    pub case_sensitive: bool,
    /// Require the match not to be adjacent to an alphanumeric character or `_`.
    pub whole_word: bool,
    /// Wrap around at the ends of the text in [`find_next`] / [`find_previous`].
    pub wrap: bool,
}

impl Default for SearchOptions {
    /// Case-sensitive, not whole-word, wrapping navigation.
    fn default() -> Self {
        SearchOptions {
            case_sensitive: true,
            whole_word: false,
            wrap: true,
        }
    }
}

impl SearchOptions {
    /// Same as [`SearchOptions::default`]: case-sensitive, not whole-word, wrap on.
    pub const fn new() -> Self {
        SearchOptions {
            case_sensitive: true,
            whole_word: false,
            wrap: true,
        }
    }

    /// Case-insensitive matching with the remaining options at their defaults.
    pub const fn case_insensitive() -> Self {
        SearchOptions {
            case_sensitive: false,
            whole_word: false,
            wrap: true,
        }
    }

    /// Sets [`SearchOptions::case_sensitive`].
    pub const fn with_case_sensitive(mut self, case_sensitive: bool) -> Self {
        self.case_sensitive = case_sensitive;
        self
    }

    /// Sets [`SearchOptions::whole_word`].
    pub const fn with_whole_word(mut self, whole_word: bool) -> Self {
        self.whole_word = whole_word;
        self
    }

    /// Sets [`SearchOptions::wrap`].
    pub const fn with_wrap(mut self, wrap: bool) -> Self {
        self.wrap = wrap;
        self
    }
}

/// A match found by the search functions: a half-open byte range.
///
/// `start <= end`, both are byte offsets and both lie on UTF-8 character boundaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SearchMatch {
    /// Inclusive start byte offset.
    pub start: usize,
    /// Exclusive end byte offset.
    pub end: usize,
}

impl SearchMatch {
    /// Creates a match from explicit offsets.
    pub const fn new(start: usize, end: usize) -> Self {
        SearchMatch { start, end }
    }

    /// The half-open byte range of the match.
    pub fn range(&self) -> Range<usize> {
        self.start..self.end
    }

    /// Length of the match in bytes.
    pub fn len(&self) -> usize {
        self.end.saturating_sub(self.start)
    }

    /// Whether the match is empty. Non-empty patterns never produce empty matches.
    pub fn is_empty(&self) -> bool {
        self.start >= self.end
    }
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// Whether the characters immediately outside `start..end` are both non-word characters.
fn has_word_boundaries(text: &str, start: usize, end: usize) -> bool {
    let before = text[..start].chars().next_back();
    let after = text[end..].chars().next();
    !before.is_some_and(is_word_char) && !after.is_some_and(is_word_char)
}

/// Lowercases each char of `pattern` into a sequence of folded chars.
fn fold_pattern(pattern: &str) -> Vec<char> {
    pattern.chars().flat_map(char::to_lowercase).collect()
}

/// Folds `text` char by char, remembering for every folded char which original byte range
/// produced it. A match in folded space maps back to whole original characters.
fn fold_with_offsets(text: &str) -> (Vec<char>, Vec<usize>, Vec<usize>) {
    let mut folded = Vec::new();
    let mut starts = Vec::new();
    let mut ends = Vec::new();
    for (index, ch) in text.char_indices() {
        let char_end = index + ch.len_utf8();
        for lowered in ch.to_lowercase() {
            folded.push(lowered);
            starts.push(index);
            ends.push(char_end);
        }
    }
    (folded, starts, ends)
}

/// Finds every non-overlapping literal occurrence of `pattern`.
///
/// An empty `pattern` yields no matches. See the [module documentation](self) for the
/// matching semantics.
///
/// ```
/// use realwor_editor::{find_all, SearchOptions};
/// let text = "Foo foo FOO food";
/// let matches = find_all(text, "foo", SearchOptions::case_insensitive());
/// assert_eq!(matches.len(), 4);
/// assert_eq!(&text[matches[0].range()], "Foo");
///
/// let whole = find_all(text, "foo", SearchOptions::case_insensitive().with_whole_word(true));
/// assert_eq!(whole.len(), 3);
/// ```
pub fn find_all(text: &str, pattern: &str, options: SearchOptions) -> Vec<SearchMatch> {
    if pattern.is_empty() {
        return Vec::new();
    }
    let mut matches = Vec::new();
    if options.case_sensitive {
        let mut from = 0usize;
        while from <= text.len() {
            let Some(relative) = text[from..].find(pattern) else {
                break;
            };
            let start = from + relative;
            let end = start + pattern.len();
            if !options.whole_word || has_word_boundaries(text, start, end) {
                matches.push(SearchMatch { start, end });
                from = end;
            } else {
                // Skip one character at the candidate's start so a later, valid match that
                // begins inside this rejected candidate can still be found.
                let ch = text[start..].chars().next().expect("non-empty match");
                from = start + ch.len_utf8();
            }
        }
    } else {
        let pattern_folded = fold_pattern(pattern);
        let (folded, starts, ends) = fold_with_offsets(text);
        let width = pattern_folded.len();
        if width > folded.len() {
            return matches;
        }
        let mut index = 0usize;
        while index + width <= folded.len() {
            if folded[index..index + width] == pattern_folded[..] {
                let start = starts[index];
                let end = ends[index + width - 1];
                if !options.whole_word || has_word_boundaries(text, start, end) {
                    matches.push(SearchMatch { start, end });
                    index += width;
                    // Never let the next match begin inside an original character that the
                    // previous match already covered (possible when one char lowercases to
                    // several folded chars).
                    while index < folded.len() && starts[index] < end {
                        index += 1;
                    }
                } else {
                    index += 1;
                }
            } else {
                index += 1;
            }
        }
    }
    matches
}

/// Rounds `index` down to a character boundary and clamps it to the text length.
fn floor_char_boundary(text: &str, mut index: usize) -> usize {
    if index >= text.len() {
        return text.len();
    }
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

/// Finds the first match whose `start >= from`, wrapping when [`SearchOptions::wrap`] is
/// set and no such match exists.
///
/// `from` is clamped to the text length and rounded down to a character boundary.
pub fn find_next(
    text: &str,
    pattern: &str,
    options: SearchOptions,
    from: usize,
) -> Option<SearchMatch> {
    let matches = find_all(text, pattern, options);
    let from = floor_char_boundary(text, from);
    match matches.iter().copied().find(|m| m.start >= from) {
        Some(found) => Some(found),
        None if options.wrap => matches.first().copied(),
        None => None,
    }
}

/// Finds the last match whose `start < from`, wrapping when [`SearchOptions::wrap`] is set
/// and no such match exists.
///
/// `from` is clamped to the text length and rounded down to a character boundary.
/// Note that a match is considered "before" based on its start offset; a `from` inside a
/// match therefore still returns that match.
pub fn find_previous(
    text: &str,
    pattern: &str,
    options: SearchOptions,
    from: usize,
) -> Option<SearchMatch> {
    let matches = find_all(text, pattern, options);
    let from = floor_char_boundary(text, from);
    match matches.iter().rev().copied().find(|m| m.start < from) {
        Some(found) => Some(found),
        None if options.wrap => matches.last().copied(),
        None => None,
    }
}

/// A reusable search over a changing document.
///
/// The session caches all matches and the document revision they were computed for.
/// [`SearchSession::refresh`] recomputes when the revision differs from the cached one, so
/// match offsets always refer to the current text after a refresh.
///
/// ```
/// use realwor_editor::{EditorDocument, SearchOptions, SearchSession};
///
/// let mut doc = EditorDocument::new("one two one");
/// let mut session = SearchSession::new("one", SearchOptions::default());
/// let matches = session.refresh_document(&doc);
/// assert_eq!(matches.len(), 2);
/// assert_eq!(matches[1].start, 8);
///
/// // An edit before the second match shifts it; refresh picks up the new revision.
/// doc.insert(0, "zero ").unwrap();
/// let matches = session.refresh_document(&doc);
/// assert_eq!(matches[1].start, 13);
///
/// // A changed pattern invalidates the cache immediately.
/// session.set_pattern("two");
/// assert!(!session.is_current(doc.revision()));
/// ```
#[derive(Debug, Clone)]
pub struct SearchSession {
    pattern: String,
    options: SearchOptions,
    matches: Vec<SearchMatch>,
    computed_revision: Option<u64>,
}

impl SearchSession {
    /// Creates a session with no computed matches yet. Call [`SearchSession::refresh`] or
    /// [`SearchSession::refresh_document`] before using [`SearchSession::matches`].
    pub fn new(pattern: impl Into<String>, options: SearchOptions) -> Self {
        SearchSession {
            pattern: pattern.into(),
            options,
            matches: Vec::new(),
            computed_revision: None,
        }
    }

    /// The current pattern.
    pub fn pattern(&self) -> &str {
        &self.pattern
    }

    /// The current options.
    pub fn options(&self) -> SearchOptions {
        self.options
    }

    /// Changes the pattern. Any cached matches are discarded and the session becomes stale.
    pub fn set_pattern(&mut self, pattern: impl Into<String>) {
        let pattern = pattern.into();
        if pattern != self.pattern {
            self.pattern = pattern;
            self.matches.clear();
            self.computed_revision = None;
        }
    }

    /// Changes the options. Any cached matches are discarded and the session becomes stale.
    pub fn set_options(&mut self, options: SearchOptions) {
        if options != self.options {
            self.options = options;
            self.matches.clear();
            self.computed_revision = None;
        }
    }

    /// The revision the cached matches were computed for, or `None` if the cache is
    /// invalid.
    pub fn computed_revision(&self) -> Option<u64> {
        self.computed_revision
    }

    /// Whether the cached matches were computed for `revision` and the current
    /// pattern/options.
    pub fn is_current(&self, revision: u64) -> bool {
        self.computed_revision == Some(revision)
    }

    /// The cached matches.
    ///
    /// These refer to the text at [`SearchSession::computed_revision`]. Call
    /// [`SearchSession::refresh`] with the current revision to be sure they are current.
    pub fn matches(&self) -> &[SearchMatch] {
        &self.matches
    }

    /// Recomputes the matches when `revision` differs from the revision the cache was
    /// computed for (or when nothing has been computed yet), then returns the matches.
    ///
    /// The `text` argument must be the text of the document at `revision`.
    pub fn refresh(&mut self, text: &str, revision: u64) -> &[SearchMatch] {
        if self.computed_revision != Some(revision) {
            self.matches = find_all(text, &self.pattern, self.options);
            self.computed_revision = Some(revision);
        }
        &self.matches
    }

    /// Recomputes the matches unconditionally for `text` at `revision`.
    ///
    /// Use this when the text changed without a revision change (for example a
    /// [`crate::TextBuffer`] edited outside a document).
    pub fn recompute(&mut self, text: &str, revision: u64) -> &[SearchMatch] {
        self.matches = find_all(text, &self.pattern, self.options);
        self.computed_revision = Some(revision);
        &self.matches
    }

    /// Refreshes from a document using its current text and revision.
    pub fn refresh_document(&mut self, document: &EditorDocument) -> &[SearchMatch] {
        self.refresh(document.text(), document.revision())
    }

    /// Marks the cache as stale without changing the pattern or options.
    pub fn invalidate(&mut self) {
        self.computed_revision = None;
    }

    /// The next cached match at or after `from` (by start offset), wrapping when
    /// [`SearchOptions::wrap`] is set.
    ///
    /// Uses the cached matches as-is; call [`SearchSession::refresh`] first when the text
    /// may have changed.
    pub fn next(&self, from: usize) -> Option<SearchMatch> {
        match self.matches.iter().copied().find(|m| m.start >= from) {
            Some(found) => Some(found),
            None if self.options.wrap => self.matches.first().copied(),
            None => None,
        }
    }

    /// The previous cached match before `from` (by start offset), wrapping when
    /// [`SearchOptions::wrap`] is set.
    ///
    /// Uses the cached matches as-is; call [`SearchSession::refresh`] first when the text
    /// may have changed.
    pub fn previous(&self, from: usize) -> Option<SearchMatch> {
        match self.matches.iter().rev().copied().find(|m| m.start < from) {
            Some(found) => Some(found),
            None if self.options.wrap => self.matches.last().copied(),
            None => None,
        }
    }

    /// Refreshes from `document` and returns the next match at or after `from`.
    pub fn find_next(&mut self, document: &EditorDocument, from: usize) -> Option<SearchMatch> {
        self.refresh(document.text(), document.revision());
        self.next(from)
    }

    /// Refreshes from `document` and returns the previous match before `from`.
    pub fn find_previous(&mut self, document: &EditorDocument, from: usize) -> Option<SearchMatch> {
        self.refresh(document.text(), document.revision());
        self.previous(from)
    }
}

impl EditorDocument {
    /// Finds every non-overlapping literal occurrence of `pattern` in the current text.
    ///
    /// An empty pattern yields no matches.
    pub fn search_all(&self, pattern: &str, options: SearchOptions) -> Vec<SearchMatch> {
        find_all(self.text(), pattern, options)
    }

    /// Finds the next match at or after `from` (see [`find_next`]).
    pub fn find_next(
        &self,
        pattern: &str,
        options: SearchOptions,
        from: usize,
    ) -> Option<SearchMatch> {
        find_next(self.text(), pattern, options, from)
    }

    /// Finds the previous match before `from` (see [`find_previous`]).
    pub fn find_previous(
        &self,
        pattern: &str,
        options: SearchOptions,
        from: usize,
    ) -> Option<SearchMatch> {
        find_previous(self.text(), pattern, options, from)
    }

    /// Replaces the next match at or after `from` (honouring [`SearchOptions::wrap`])
    /// with `replacement` and returns that match's range in the pre-edit text.
    ///
    /// Returns `Ok(None)` when there is no match (including for an empty pattern), in
    /// which case nothing is recorded. A match whose text already equals `replacement`
    /// makes no change and creates no history entry, but is still returned. The
    /// replacement is literal, like [`EditorDocument::replace_all`].
    ///
    /// To continue replacing forward, call again with `from` set to the returned match's
    /// `end` plus the change in length (or simply search again from after the inserted
    /// text).
    ///
    /// # Errors
    ///
    /// Returns an error only if the edit fails validation; the range comes from the
    /// current text, so in practice this cannot happen.
    pub fn replace_next(
        &mut self,
        pattern: &str,
        options: SearchOptions,
        from: usize,
        replacement: &str,
    ) -> Result<Option<SearchMatch>, EditError> {
        let Some(found) = find_next(self.text(), pattern, options, from) else {
            return Ok(None);
        };
        self.replace(found.start..found.end, replacement)?;
        Ok(Some(found))
    }

    /// Replaces every literal occurrence of `pattern` with `replacement` as **one**
    /// undoable edit, returning the number of matches replaced.
    ///
    /// Matches are computed on the original text and replacement is literal (no capture
    /// expansion). A match whose text already equals `replacement` is counted but makes no
    /// change. If there are no matches (including for an empty pattern), nothing is
    /// recorded.
    ///
    /// # Errors
    ///
    /// Returns an error only if an internal edit fails validation; the ranges come from
    /// the current text, so in practice this cannot happen.
    pub fn replace_all(
        &mut self,
        pattern: &str,
        options: SearchOptions,
        replacement: &str,
    ) -> Result<usize, EditError> {
        let matches = find_all(self.text(), pattern, options);
        if matches.is_empty() {
            return Ok(0);
        }
        self.begin_edit_group();
        let mut replaced = 0usize;
        let mut error = None;
        // Apply from the end so earlier match offsets stay valid.
        for matched in matches.iter().rev() {
            match self.replace(matched.start..matched.end, replacement) {
                Ok(_) => replaced += 1,
                Err(failure) => {
                    error = Some(failure);
                    break;
                }
            }
        }
        self.end_edit_group();
        match error {
            Some(failure) => Err(failure),
            None => Ok(replaced),
        }
    }
}
