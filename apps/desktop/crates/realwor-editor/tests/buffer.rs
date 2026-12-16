//! Integration tests for `TextBuffer`, positions and line endings.

use realwor_editor::{
    validate_offset, validate_range, EditError, LineEnding, LineEndingCounts, Position, TextBuffer,
};

#[test]
fn insert_delete_replace_and_errors() {
    let mut buffer = TextBuffer::from_text("hello world");
    buffer.insert(5, ",").unwrap();
    assert_eq!(buffer.text(), "hello, world");
    assert_eq!(buffer.delete(5..6).unwrap(), ",");
    assert_eq!(buffer.text(), "hello world");
    assert_eq!(buffer.replace(0..5, "HELLO").unwrap(), "hello");
    assert_eq!(buffer.text(), "HELLO world");

    // Empty insertions and empty deletions are no-ops.
    assert!(buffer.insert(0, "").is_ok());
    assert_eq!(buffer.delete(3..3).unwrap(), "");
    assert_eq!(buffer.replace(1..1, "").unwrap(), "");

    let len = buffer.len();
    assert_eq!(buffer.insert(len, "!").unwrap(), ());
    assert_eq!(buffer.text(), "HELLO world!");
    assert_eq!(
        buffer.insert(100, "x"),
        Err(EditError::OutOfBounds {
            offset: 100,
            len: len + 1
        })
    );
    assert!(buffer.delete(std::ops::Range { start: 5, end: 2 }).is_err());
    assert!(buffer.replace(0..100, "x").is_err());
    assert_eq!(buffer.text(), "HELLO world!");
}

#[test]
fn utf8_offsets_are_validated() {
    // a=1 byte, é=2 bytes, 😀=4 bytes, b=1 byte.
    let mut buffer = TextBuffer::from_text("aé😀b");
    assert_eq!(buffer.len(), 8);
    assert_eq!(
        buffer.insert(2, "X"),
        Err(EditError::NotCharBoundary { offset: 2 })
    );
    assert_eq!(
        buffer.delete(4..6),
        Err(EditError::NotCharBoundary { offset: 4 })
    );
    assert!(buffer.insert(1, "X").is_ok());
    assert_eq!(buffer.text(), "aXé😀b");
    assert_eq!(buffer.replace(2..4, "E").unwrap(), "é");
    assert_eq!(buffer.text(), "aXE😀b");
    assert_eq!(buffer.len(), 8);

    // Multi-byte deletion keeps the rest intact.
    assert_eq!(buffer.delete(3..7).unwrap(), "😀");
    assert_eq!(buffer.text(), "aXEb");
}

#[test]
fn line_col_mapping_with_unicode_and_clamping() {
    // Line 0 "ab" (0..2), CRLF (2..4); line 1 "c😀d" (4..10); line 2 "" (11..11);
    // line 3 "last" (12..16).
    let buffer = TextBuffer::from_text("ab\r\nc😀d\n\nlast");
    assert_eq!(buffer.line_count(), 4);
    assert_eq!(buffer.line(0), Some("ab"));
    assert_eq!(buffer.line(1), Some("c😀d"));
    assert_eq!(buffer.line(2), Some(""));
    assert_eq!(buffer.line(3), Some("last"));
    assert_eq!(buffer.line(4), None);
    assert_eq!(buffer.line_span(0), Some(0..2));
    assert_eq!(buffer.line_span(1), Some(4..10));
    assert_eq!(buffer.line_span(2), Some(11..11));
    assert_eq!(buffer.line_span(3), Some(12..16));

    assert_eq!(buffer.line_col(0).unwrap(), Position::new(0, 0));
    assert_eq!(buffer.line_col(2).unwrap(), Position::new(0, 2)); // at '\r'
    assert_eq!(
        buffer.line_col(3).unwrap_err(),
        EditError::SplitsLineBreak { offset: 3 }
    );
    assert_eq!(buffer.line_col(4).unwrap(), Position::new(1, 0));
    assert_eq!(buffer.line_col(9).unwrap(), Position::new(1, 2)); // before 'd', after 😀
    assert_eq!(buffer.line_col(10).unwrap(), Position::new(1, 3)); // at the LF
    assert_eq!(buffer.line_col(11).unwrap(), Position::new(2, 0));
    assert_eq!(buffer.line_col(12).unwrap(), Position::new(3, 0));
    assert_eq!(buffer.line_col(16).unwrap(), Position::new(3, 4));

    assert_eq!(buffer.offset_of(Position::new(0, 2)).unwrap(), 2);
    assert_eq!(buffer.offset_of(Position::new(1, 2)).unwrap(), 9);
    // Columns past the end of a line clamp to the end of that line's content.
    assert_eq!(buffer.offset_of(Position::new(1, 99)).unwrap(), 10);
    assert_eq!(buffer.offset_of(Position::new(3, 99)).unwrap(), 16);
    assert_eq!(buffer.offset_of(Position::new(0, 99)).unwrap(), 2);
    assert_eq!(
        buffer.offset_of(Position::new(9, 0)).unwrap_err(),
        EditError::InvalidLine { line: 9 }
    );
    assert_eq!(
        buffer.line_col(17).unwrap_err(),
        EditError::OutOfBounds {
            offset: 17,
            len: 16
        }
    );
    assert_eq!(
        buffer.line_col(6).unwrap_err(),
        EditError::NotCharBoundary { offset: 6 }
    );

    // Display is one-based.
    assert_eq!(Position::new(0, 4).to_string(), "1:5");
    assert_eq!(Position::ZERO, Position::new(0, 0));
}

#[test]
fn crlf_pairs_are_atomic_for_edits_and_positions() {
    let mut buffer = TextBuffer::from_text("a\r\nb");
    assert_eq!(buffer.len(), 4);
    assert_eq!(buffer.line_span(0), Some(0..1));
    assert_eq!(buffer.line_span(1), Some(3..4));
    assert_eq!(buffer.line_ending(), LineEnding::CrLf);
    assert_eq!(
        buffer.line_ending_counts(),
        LineEndingCounts {
            lf: 0,
            crlf: 1,
            lone_cr: 0
        }
    );

    assert_eq!(
        validate_offset("a\r\nb", 2),
        Err(EditError::SplitsLineBreak { offset: 2 })
    );
    assert!(validate_offset("a\r\nb", 1).is_ok());
    assert!(validate_offset("a\r\nb", 2).is_err());
    assert!(buffer.insert(2, "X").is_err());
    // Removing only one half of the pair would leave a lone CR or LF behind.
    assert!(buffer.delete(1..2).is_err());
    assert!(buffer.delete(2..3).is_err());
    assert!(buffer.replace(1..2, "Z").is_err());
    assert!(buffer.replace(2..3, "Z").is_err());
    assert_eq!(buffer.text(), "a\r\nb");

    // Deleting the whole pair at once is fine.
    let mut copy = buffer.clone();
    assert_eq!(copy.delete(1..3).unwrap(), "\r\n");
    assert_eq!(copy.text(), "ab");

    // Insertions before and after the pair leave it intact.
    buffer.insert(1, "X").unwrap();
    assert_eq!(buffer.text(), "aX\r\nb");
    buffer.insert(4, "Z").unwrap();
    assert_eq!(buffer.text(), "aX\r\nZb");
    buffer.insert(2, "Y").unwrap();
    assert_eq!(buffer.text(), "aXY\r\nZb");
    assert_eq!(buffer.line_ending_counts().crlf, 1);
    assert_eq!(buffer.line_col(6).unwrap(), Position::new(1, 1));
}

#[test]
fn only_lf_and_crlf_are_line_breaks() {
    let buffer = TextBuffer::from_text("a\rb");
    assert_eq!(buffer.line_count(), 1);
    assert_eq!(buffer.line(0), Some("a\rb"));
    assert_eq!(buffer.line_ending(), LineEnding::Lf);
    assert_eq!(buffer.line_ending_counts().lone_cr, 1);
    assert_eq!(LineEnding::detect("a\rb"), None);

    // A trailing lone CR is content, not a line terminator.
    let trailing = TextBuffer::from_text("ab\r");
    assert_eq!(trailing.line_count(), 1);
    assert_eq!(trailing.line(0), Some("ab\r"));
    assert_eq!(trailing.line_span(0), Some(0..3));

    // The first line break decides the detected ending.
    assert_eq!(LineEnding::detect("a\r\nb\nc"), Some(LineEnding::CrLf));
    assert_eq!(LineEnding::detect("a\nb\r\nc"), Some(LineEnding::Lf));
    assert_eq!(LineEnding::detect("no breaks"), None);

    let mixed = TextBuffer::from_text("a\r\nb\nc\rd\r\n");
    assert_eq!(
        mixed.line_ending_counts(),
        LineEndingCounts {
            lf: 1,
            crlf: 2,
            lone_cr: 1
        }
    );
    assert_eq!(mixed.line_count(), 4);
    assert_eq!(mixed.line(0), Some("a"));
    assert_eq!(mixed.line(1), Some("b"));
    assert_eq!(mixed.line(2), Some("c\rd"));
    assert_eq!(mixed.line(3), Some(""));
    assert_eq!(mixed.line(4), None);
}

#[test]
fn normalize_line_endings_in_place_and_pure() {
    let mut buffer = TextBuffer::from_text("a\r\nb\nc\rd\r\n");
    // Pure conversions do not mutate the buffer.
    assert_eq!(buffer.normalized_text(LineEnding::Lf), "a\nb\nc\rd\n");
    assert_eq!(
        buffer.normalized_text(LineEnding::CrLf),
        "a\r\nb\r\nc\rd\r\n"
    );
    assert_eq!(buffer.text(), "a\r\nb\nc\rd\r\n");

    // In-place: two CRLF pairs change to LF; the lone CR stays.
    assert_eq!(buffer.normalize_line_endings(LineEnding::Lf), 2);
    assert_eq!(buffer.text(), "a\nb\nc\rd\n");
    assert_eq!(buffer.normalize_line_endings(LineEnding::Lf), 0);
    // Three LFs change to CRLF.
    assert_eq!(buffer.normalize_line_endings(LineEnding::CrLf), 3);
    assert_eq!(buffer.text(), "a\r\nb\r\nc\rd\r\n");
    assert_eq!(buffer.normalize_line_endings(LineEnding::CrLf), 0);

    // Free function and constants.
    assert_eq!(LineEnding::normalize("", LineEnding::CrLf), "");
    assert_eq!(
        LineEnding::normalize("no breaks", LineEnding::CrLf),
        "no breaks"
    );
    assert_eq!(LineEnding::Lf.as_str(), "\n");
    assert_eq!(LineEnding::CrLf.as_str(), "\r\n");
    assert_eq!(LineEnding::Lf.to_string(), "\n");
    assert_eq!(LineEnding::CrLf.to_string(), "\r\n");
}

#[test]
fn empty_and_trailing_line_cases() {
    let empty = TextBuffer::new();
    assert!(empty.is_empty());
    assert_eq!(empty.len(), 0);
    assert_eq!(empty.line_count(), 1);
    assert_eq!(empty.line(0), Some(""));
    assert_eq!(empty.line_col(0).unwrap(), Position::ZERO);
    assert_eq!(empty.offset_of(Position::new(0, 5)).unwrap(), 0);
    assert_eq!(empty.line_ending(), LineEnding::Lf);
    assert_eq!(LineEnding::detect(""), None);
    assert_eq!(LineEnding::normalize("", LineEnding::CrLf), "");

    // A trailing newline starts an empty final line.
    let mut trailing = TextBuffer::from_text("a\n");
    assert_eq!(trailing.line_count(), 2);
    assert_eq!(trailing.line(0), Some("a"));
    assert_eq!(trailing.line(1), Some(""));
    assert_eq!(trailing.line_span(1), Some(2..2));
    trailing.insert(2, "b").unwrap();
    assert_eq!(trailing.text(), "a\nb");

    let mut no_trailing = TextBuffer::from_text("a");
    assert_eq!(no_trailing.line_count(), 1);
    assert_eq!(no_trailing.offset_of(Position::new(0, 10)).unwrap(), 1);
    assert_eq!(no_trailing.replace(0..1, "").unwrap(), "a");
    assert_eq!(no_trailing.text(), "");
    assert_eq!(no_trailing, TextBuffer::default());
}

#[test]
fn range_validation_and_misc_api() {
    let text = "héllo"; // h(1) é(2) l l o => 6 bytes
    assert_eq!(validate_range(text, &(0..1)), Ok(()));
    assert_eq!(
        validate_range(text, &std::ops::Range { start: 2, end: 1 }),
        Err(EditError::RangeInverted { start: 2, end: 1 })
    );
    assert_eq!(
        validate_range(text, &(0..2)),
        Err(EditError::NotCharBoundary { offset: 2 })
    );
    assert!(validate_range(text, &(0..6)).is_ok());
    assert_eq!(
        validate_range(text, &(0..7)),
        Err(EditError::OutOfBounds { offset: 7, len: 6 })
    );

    // Error messages are human-readable.
    assert!(EditError::OutOfBounds { offset: 3, len: 2 }
        .to_string()
        .contains("out of bounds"));
    assert!(EditError::SplitsLineBreak { offset: 1 }
        .to_string()
        .contains("CRLF"));
    let error: &dyn std::error::Error = &EditError::EmptySelections;
    assert!(error.to_string().contains("selection"));

    let mut buffer = TextBuffer::from_text("x");
    buffer.set_text("hello");
    assert_eq!(buffer.text(), "hello");
    assert_eq!(buffer.to_string(), "hello");
    assert_eq!(buffer.as_ref(), "hello");
    assert_eq!(buffer.clone().into_string(), "hello");

    let converted: TextBuffer = "abc".into();
    assert_eq!(converted.text(), "abc");
    let owned: TextBuffer = String::from("def").into();
    assert_eq!(owned.text(), "def");
    assert_eq!(TextBuffer::from("g").text(), "g");
}
