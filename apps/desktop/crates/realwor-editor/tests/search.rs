//! Integration tests for literal search/replace and `SearchSession`.

use realwor_editor::{
    find_all, find_next, find_previous, EditorDocument, SearchMatch, SearchOptions, SearchSession,
};

#[test]
fn find_all_is_literal_and_non_overlapping() {
    let text = "the cat sat on the mat";
    let options = SearchOptions::default();
    let all = find_all(text, "at", options);
    assert_eq!(
        all,
        vec![
            SearchMatch::new(5, 7),
            SearchMatch::new(9, 11),
            SearchMatch::new(20, 22)
        ]
    );
    assert_eq!(&text[all[0].range()], "at");
    assert_eq!(all[0].len(), 2);
    assert!(!all[0].is_empty());

    // Non-overlapping, left to right.
    assert_eq!(
        find_all("aaaa", "aa", options),
        vec![SearchMatch::new(0, 2), SearchMatch::new(2, 4)]
    );
    assert_eq!(
        find_all("aaaaa", "aa", options),
        vec![SearchMatch::new(0, 2), SearchMatch::new(2, 4)]
    );

    // An empty pattern never matches.
    assert!(find_all("abc", "", options).is_empty());
    assert!(find_next("abc", "", options, 0).is_none());
    assert!(find_previous("abc", "", options, 3).is_none());

    // Patterns are literal text, not regular expressions.
    assert_eq!(
        find_all("a.c abc a+c", "a.c", options),
        vec![SearchMatch::new(0, 3)]
    );
    assert_eq!(
        find_all("a.c abc a+c", "a+c", options),
        vec![SearchMatch::new(8, 11)]
    );
    assert!(find_all("abc", "a.c", options).is_empty()); // '.' is literal
                                                         // No regex anchors either.
    assert!(find_all("abc", "^abc$", options).is_empty());
}

#[test]
fn case_sensitive_and_case_insensitive() {
    let text = "Rust rust RUST";
    let sensitive = find_all(text, "rust", SearchOptions::default());
    assert_eq!(sensitive, vec![SearchMatch::new(5, 9)]);

    let insensitive = find_all(text, "rust", SearchOptions::case_insensitive());
    assert_eq!(
        insensitive,
        vec![
            SearchMatch::new(0, 4),
            SearchMatch::new(5, 9),
            SearchMatch::new(10, 14)
        ]
    );
    let pieces: Vec<&str> = insensitive.iter().map(|m| &text[m.range()]).collect();
    assert_eq!(pieces, vec!["Rust", "rust", "RUST"]);

    // Option builders.
    let options = SearchOptions::new()
        .with_case_sensitive(false)
        .with_whole_word(true)
        .with_wrap(false);
    assert!(!options.case_sensitive);
    assert!(options.whole_word);
    assert!(!options.wrap);
    let default = SearchOptions::default();
    assert!(default.case_sensitive);
    assert!(!default.whole_word);
    assert!(default.wrap);
    assert_eq!(default, SearchOptions::new());
}

#[test]
fn case_insensitive_matching_is_unicode_aware() {
    let text = "Äpfel und äpfel; Σίσυφος σίσυφος";
    let matches = find_all(text, "äPFEL", SearchOptions::case_insensitive());
    assert_eq!(matches.len(), 2);
    assert_eq!(&text[matches[0].range()], "Äpfel");
    assert_eq!(&text[matches[1].range()], "äpfel");

    // Unicode lowercase mapping for Greek capitals.
    let matches = find_all("ΣΊΣΥΦΟΣ", "σίσυφοσ", SearchOptions::case_insensitive());
    assert_eq!(matches.len(), 1);
    assert_eq!(&"ΣΊΣΥΦΟΣ"[matches[0].range()], "ΣΊΣΥΦΟΣ");

    // Not full case folding: ß does not match SS.
    assert!(find_all("Straße", "STRASSE", SearchOptions::case_insensitive()).is_empty());
    // ... but lowercase of a char to itself works.
    assert_eq!(
        find_all("Straße", "straße", SearchOptions::case_insensitive()).len(),
        1
    );

    // "İ" lowercases to two chars; a match never cuts the original character.
    let text = "İstanbul";
    let matches = find_all(text, "i", SearchOptions::case_insensitive());
    assert_eq!(matches, vec![SearchMatch::new(0, 2)]);
    assert_eq!(&text[matches[0].range()], "İ");
    let matches = find_all(text, "i\u{307}", SearchOptions::case_insensitive());
    assert_eq!(matches, vec![SearchMatch::new(0, 2)]);
}

#[test]
fn whole_word_matching() {
    let text = "foo food foo_bar (foo) foo.bar";
    let options = SearchOptions::default().with_whole_word(true);
    let found = find_all(text, "foo", options);
    let pieces: Vec<&str> = found.iter().map(|m| &text[m.range()]).collect();
    assert_eq!(pieces, vec!["foo", "foo", "foo"]);
    let starts: Vec<usize> = found.iter().map(|m| m.start).collect();
    assert_eq!(starts, vec![0, 18, 23]);

    // Whole word with non-word neighbours at both sides.
    assert_eq!(find_all("foo-foo", "foo", options).len(), 2);

    // Case-insensitive whole-word.
    let found = find_all(
        "FOO foo food",
        "foo",
        SearchOptions::case_insensitive().with_whole_word(true),
    );
    assert_eq!(found.len(), 2);
    assert!(find_all("foo", "foo", options.with_whole_word(false)).len() == 1);
    assert!(find_all("xfoo", "foo", options).is_empty());
    assert!(find_all("foox", "foo", options).is_empty());
}

#[test]
fn find_next_and_previous_with_and_without_wrap() {
    //                        0         1         2
    //                        0123456789012345678901
    let text = "one two one three one";
    let wrap = SearchOptions::default();
    assert!(wrap.wrap);
    assert_eq!(
        find_next(text, "one", wrap, 0),
        Some(SearchMatch::new(0, 3))
    );
    assert_eq!(
        find_next(text, "one", wrap, 3),
        Some(SearchMatch::new(8, 11))
    );
    assert_eq!(
        find_next(text, "one", wrap, 11),
        Some(SearchMatch::new(18, 21))
    );
    // Wraps back to the first match.
    assert_eq!(
        find_next(text, "one", wrap, 21),
        Some(SearchMatch::new(0, 3))
    );
    assert_eq!(find_next(text, "missing", wrap, 0), None);

    let no_wrap = wrap.with_wrap(false);
    assert_eq!(find_next(text, "one", no_wrap, 21), None);
    assert_eq!(find_next(text, "one", no_wrap, 1000), None);
    assert_eq!(
        find_next(text, "one", wrap, 1000),
        Some(SearchMatch::new(0, 3))
    );

    // find_previous selects the last match whose start is strictly before `from`.
    assert_eq!(
        find_previous(text, "one", no_wrap, 18),
        Some(SearchMatch::new(8, 11))
    );
    assert_eq!(
        find_previous(text, "one", no_wrap, 21),
        Some(SearchMatch::new(18, 21))
    );
    assert_eq!(find_previous(text, "one", no_wrap, 0), None);
    assert_eq!(
        find_previous(text, "one", wrap, 0),
        Some(SearchMatch::new(18, 21))
    );
    // A `from` inside a match still returns that match as previous.
    assert_eq!(
        find_previous(text, "one", wrap, 9),
        Some(SearchMatch::new(8, 11))
    );
}

#[test]
fn offsets_are_byte_offsets_and_from_is_rounded_down() {
    // a=1 byte, é=2 bytes each.
    let text = "aéé";
    let options = SearchOptions::default();
    assert_eq!(
        find_all(text, "é", options),
        vec![SearchMatch::new(1, 3), SearchMatch::new(3, 5)]
    );
    // from = 2 is inside the first 'é'; it rounds down to 1.
    assert_eq!(
        find_next(text, "é", options, 2),
        Some(SearchMatch::new(1, 3))
    );
    assert_eq!(
        find_next(text, "é", options, 3),
        Some(SearchMatch::new(3, 5))
    );
    assert_eq!(
        find_next(text, "é", options, 5),
        Some(SearchMatch::new(1, 3))
    );
    // A from beyond the text is clamped to the end; with wrap on it wraps.
    assert_eq!(find_next(text, "é", options.with_wrap(false), 99), None);
    // A from at the end of a match moves to the next match.
    assert_eq!(
        find_next(text, "é", options, 5),
        Some(SearchMatch::new(1, 3))
    );
    // Case-insensitive offsets are also byte offsets of the original text.
    let text = "İİ";
    let matches = find_all(text, "i", SearchOptions::case_insensitive());
    assert_eq!(
        matches,
        vec![SearchMatch::new(0, 2), SearchMatch::new(2, 4)]
    );
}

#[test]
fn replace_all_is_literal_and_one_undo_step() {
    let mut doc = EditorDocument::new("one two one");
    assert_eq!(doc.undo_len(), 0);
    let replaced = doc
        .replace_all("one", SearchOptions::default(), "1")
        .unwrap();
    assert_eq!(replaced, 2);
    assert_eq!(doc.text(), "1 two 1");
    assert_eq!(doc.undo_len(), 1); // a single grouped step
    assert!(doc.is_dirty());
    assert!(doc.undo());
    assert_eq!(doc.text(), "one two one");
    assert!(!doc.is_dirty());
    assert!(!doc.can_undo());
    assert!(doc.redo());
    assert_eq!(doc.text(), "1 two 1");
    assert!(doc.undo());

    // Replacement is inserted literally and is never re-scanned.
    let mut doc = EditorDocument::new("a a");
    assert_eq!(
        doc.replace_all("a", SearchOptions::default(), "aa")
            .unwrap(),
        2
    );
    assert_eq!(doc.text(), "aa aa");
    // No capture expansion: "$1" is inserted as those two characters.
    let mut doc = EditorDocument::new("x x");
    assert_eq!(
        doc.replace_all("x", SearchOptions::default(), "$1")
            .unwrap(),
        2
    );
    assert_eq!(doc.text(), "$1 $1");

    // Case-insensitive replacement keeps the literal replacement text.
    let mut doc = EditorDocument::new("Foo foo FOO");
    assert_eq!(
        doc.replace_all("foo", SearchOptions::case_insensitive(), "bar")
            .unwrap(),
        3
    );
    assert_eq!(doc.text(), "bar bar bar");
    assert_eq!(doc.undo_len(), 1);

    // Whole-word replacement.
    let mut doc = EditorDocument::new("cat scatter cat");
    assert_eq!(
        doc.replace_all("cat", SearchOptions::default().with_whole_word(true), "dog")
            .unwrap(),
        2
    );
    assert_eq!(doc.text(), "dog scatter dog");
}

#[test]
fn replace_next_replaces_one_match_at_a_time() {
    let mut doc = EditorDocument::new("cat cat cat");
    let options = SearchOptions::default();
    let no_wrap = options.with_wrap(false);

    let first = doc.replace_next("cat", options, 0, "dog").unwrap().unwrap();
    assert_eq!(first, SearchMatch::new(0, 3));
    assert_eq!(doc.text(), "dog cat cat");
    assert_eq!(doc.undo_len(), 1);

    // Continue after the first match; `no_wrap` stops at the end instead of cycling.
    let second = doc.replace_next("cat", no_wrap, 4, "fox").unwrap().unwrap();
    assert_eq!(second, SearchMatch::new(4, 7));
    assert_eq!(doc.text(), "dog fox cat");
    let third = doc.replace_next("cat", no_wrap, 8, "fox").unwrap().unwrap();
    assert_eq!(third, SearchMatch::new(8, 11));
    assert_eq!(doc.text(), "dog fox fox");
    assert_eq!(doc.replace_next("cat", no_wrap, 11, "x").unwrap(), None);
    assert_eq!(doc.text(), "dog fox fox");

    // With wrap enabled, searching from the end wraps to the first remaining match.
    let wrapped = doc
        .replace_next("fox", options, 99, "cat")
        .unwrap()
        .unwrap();
    assert_eq!(wrapped, SearchMatch::new(4, 7));
    assert_eq!(doc.text(), "dog cat fox");
    assert_eq!(doc.undo_len(), 4);
    assert!(doc.undo());
    assert_eq!(doc.text(), "dog fox fox");

    // No match or an empty pattern records nothing.
    assert_eq!(doc.replace_next("missing", options, 0, "x").unwrap(), None);
    assert_eq!(doc.replace_next("", options, 0, "x").unwrap(), None);
    assert_eq!(doc.undo_len(), 3);

    // A replacement identical to the match is returned but is a no-op.
    let mut doc = EditorDocument::new("same");
    let same = doc
        .replace_next("same", options, 0, "same")
        .unwrap()
        .unwrap();
    assert_eq!(same, SearchMatch::new(0, 4));
    assert_eq!(doc.text(), "same");
    assert_eq!(doc.undo_len(), 0);
    assert!(!doc.is_dirty());
}

#[test]
fn replace_all_edge_cases() {
    // Non-overlapping matches are replaced from the end, so offsets stay valid.
    let mut doc = EditorDocument::new("aaa");
    assert_eq!(
        doc.replace_all("aa", SearchOptions::default(), "b")
            .unwrap(),
        1
    );
    assert_eq!(doc.text(), "ba");

    // Deleting matches.
    let mut doc = EditorDocument::new("a-b-c");
    assert_eq!(
        doc.replace_all("-", SearchOptions::default(), "").unwrap(),
        2
    );
    assert_eq!(doc.text(), "abc");

    // No matches: no history, no revision change, redo survives.
    let mut doc = EditorDocument::new("abc");
    doc.insert(3, "d").unwrap();
    assert!(doc.undo());
    assert_eq!(doc.text(), "abc");
    let revision = doc.revision();
    assert_eq!(doc.redo_len(), 1);
    assert_eq!(
        doc.replace_all("zzz", SearchOptions::default(), "x")
            .unwrap(),
        0
    );
    assert_eq!(doc.revision(), revision);
    assert_eq!(doc.undo_len(), 0);
    assert_eq!(doc.redo_len(), 1);
    assert!(doc.redo());
    assert_eq!(doc.text(), "abcd");

    // Empty pattern: nothing to replace.
    assert_eq!(
        doc.replace_all("", SearchOptions::default(), "x").unwrap(),
        0
    );
    assert_eq!(doc.text(), "abcd");

    // A replacement equal to the matched text counts but changes nothing.
    let mut doc = EditorDocument::new("keep keep");
    assert_eq!(
        doc.replace_all("keep", SearchOptions::default(), "keep")
            .unwrap(),
        2
    );
    assert_eq!(doc.text(), "keep keep");
    assert_eq!(doc.undo_len(), 0);
    assert!(!doc.is_dirty());

    // Replacing with a longer text and multi-byte characters.
    let mut doc = EditorDocument::new("éé");
    assert_eq!(
        doc.replace_all("é", SearchOptions::default(), "😀")
            .unwrap(),
        2
    );
    assert_eq!(doc.text(), "😀😀");
    assert!(doc.undo());
    assert_eq!(doc.text(), "éé");

    // Line breaks can be replaced too (LF or CRLF literal patterns).
    let mut doc = EditorDocument::new("a\r\nb\r\na");
    assert_eq!(
        doc.replace_all("\r\n", SearchOptions::default(), "\n")
            .unwrap(),
        2
    );
    assert_eq!(doc.text(), "a\nb\na");
    assert_eq!(doc.undo_len(), 1);
    assert!(doc.undo());
    assert_eq!(doc.text(), "a\r\nb\r\na");
}

#[test]
fn document_search_helpers() {
    let doc = EditorDocument::from("alpha beta ALPHA");
    assert_eq!(doc.search_all("alpha", SearchOptions::default()).len(), 1);
    assert_eq!(
        doc.search_all("alpha", SearchOptions::case_insensitive())
            .len(),
        2
    );
    assert_eq!(
        doc.find_next("alpha", SearchOptions::default(), 0),
        Some(SearchMatch::new(0, 5))
    );
    // Wrapping by default.
    assert_eq!(
        doc.find_next("alpha", SearchOptions::default(), 1),
        Some(SearchMatch::new(0, 5))
    );
    assert_eq!(
        doc.find_next("alpha", SearchOptions::default().with_wrap(false), 1),
        None
    );
    assert_eq!(
        doc.find_previous("alpha", SearchOptions::case_insensitive(), 100),
        Some(SearchMatch::new(11, 16))
    );
}

#[test]
fn search_session_recomputes_when_the_revision_changes() {
    let mut doc = EditorDocument::new("one two one");
    let mut session = SearchSession::new("one", SearchOptions::default());
    assert!(!session.is_current(doc.revision()));
    assert_eq!(session.computed_revision(), None);
    assert!(session.matches().is_empty());

    let matches = session.refresh_document(&doc).to_vec();
    assert_eq!(matches.len(), 2);
    assert_eq!(matches[1], SearchMatch::new(8, 11));
    assert_eq!(session.computed_revision(), Some(0));
    assert!(session.is_current(0));
    // Repeating with the same revision is a cache hit.
    let again = session.refresh_document(&doc).to_vec();
    assert_eq!(again, matches);
    assert_eq!(session.computed_revision(), Some(0));

    // An edit before the second match shifts it; refresh picks up the new revision.
    doc.insert(0, "zero ").unwrap();
    assert!(!session.is_current(doc.revision()));
    let shifted = session.refresh_document(&doc).to_vec();
    assert_eq!(shifted[0], SearchMatch::new(5, 8));
    assert_eq!(shifted[1], SearchMatch::new(13, 16));
    assert_eq!(session.computed_revision(), Some(doc.revision()));

    // An edit after every match leaves the match positions stable.
    doc.insert(doc.len(), " tail").unwrap();
    let revision = doc.revision();
    let stable = session.refresh_document(&doc).to_vec();
    assert_eq!(stable, shifted);
    assert_eq!(session.computed_revision(), Some(revision));

    // Deleting a match removes it from the recomputed result.
    let first = stable[0];
    doc.delete(first.start..first.end).unwrap();
    let remaining = session.refresh_document(&doc).to_vec();
    assert_eq!(remaining.len(), 1);
    assert_eq!(&doc.text()[remaining[0].range()], "one");
    assert_eq!(session.computed_revision(), Some(doc.revision()));

    // Undo bumps the revision too, so the session recomputes again.
    let before_undo = session.computed_revision();
    doc.undo();
    let restored = session.refresh_document(&doc).to_vec();
    assert_eq!(restored.len(), 2);
    assert_ne!(session.computed_revision(), before_undo);

    // Invalidate + recompute forces recomputation even for an apparently unchanged
    // revision.
    session.invalidate();
    assert!(!session.is_current(doc.revision()));
    assert_eq!(session.computed_revision(), None);
    let recomputed = session.recompute(doc.text(), doc.revision()).to_vec();
    assert_eq!(recomputed.len(), 2);
    assert!(session.is_current(doc.revision()));
}

#[test]
fn search_session_navigation_and_query_changes() {
    // 0 1 2 3 4 5 6 7 8
    // a _ b _ a _ b _ a
    let doc = EditorDocument::new("a b a b a");
    let mut session = SearchSession::new("a", SearchOptions::default());
    assert_eq!(session.find_next(&doc, 0), Some(SearchMatch::new(0, 1)));
    assert_eq!(session.find_next(&doc, 1), Some(SearchMatch::new(4, 5)));
    assert_eq!(session.find_previous(&doc, 4), Some(SearchMatch::new(0, 1)));
    // Wraps around.
    assert_eq!(session.find_previous(&doc, 0), Some(SearchMatch::new(8, 9)));
    assert_eq!(session.find_next(&doc, 9), Some(SearchMatch::new(0, 1)));
    // Cached navigation.
    assert_eq!(session.matches().len(), 3);
    assert_eq!(session.next(6), Some(SearchMatch::new(8, 9)));
    assert_eq!(session.previous(9), Some(SearchMatch::new(8, 9)));
    assert_eq!(session.previous(8), Some(SearchMatch::new(4, 5)));
    assert_eq!(session.next(99), Some(SearchMatch::new(0, 1)));

    // Changing the pattern invalidates and clears the cache.
    session.set_pattern("b");
    assert_eq!(session.pattern(), "b");
    assert!(!session.is_current(doc.revision()));
    assert!(session.matches().is_empty());
    assert_eq!(session.find_next(&doc, 0), Some(SearchMatch::new(2, 3)));
    assert_eq!(session.find_next(&doc, 3), Some(SearchMatch::new(6, 7)));
    // Setting the same pattern again keeps the cache.
    session.set_pattern("b");
    assert!(session.is_current(doc.revision()));
    // Changing options invalidates.
    session.set_options(SearchOptions::case_insensitive());
    assert_eq!(session.options(), SearchOptions::case_insensitive());
    assert!(!session.is_current(doc.revision()));

    // A pattern with no matches and wrap disabled.
    let mut none = SearchSession::new("z", SearchOptions::default().with_wrap(false));
    assert!(none.refresh_document(&doc).is_empty());
    assert_eq!(none.next(0), None);
    assert_eq!(none.previous(9), None);
}
