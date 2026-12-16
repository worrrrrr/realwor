//! Cursor and selection ranges over byte offsets.

use std::ops::Range;

/// A selection with an `anchor` (where the selection started) and a `head` (where the
/// caret currently is). A caret is a selection with `anchor == head`.
///
/// Offsets are byte offsets into the associated text. The selection is *not* clamped or
/// validated by this type; [`crate::EditorDocument`] validates selections stored in a
/// document and keeps them up to date across edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Selection {
    /// Fixed end of the selection.
    pub anchor: usize,
    /// Moving end (the caret position).
    pub head: usize,
}

impl Selection {
    /// Creates a selection from explicit anchor and head offsets.
    pub const fn new(anchor: usize, head: usize) -> Self {
        Selection { anchor, head }
    }

    /// Creates an empty selection (a caret) at `offset`.
    pub const fn caret(offset: usize) -> Self {
        Selection {
            anchor: offset,
            head: offset,
        }
    }

    /// The smaller of `anchor` and `head`.
    pub fn start(&self) -> usize {
        self.anchor.min(self.head)
    }

    /// The larger of `anchor` and `head`.
    pub fn end(&self) -> usize {
        self.anchor.max(self.head)
    }

    /// The selected half-open byte range.
    pub fn range(&self) -> Range<usize> {
        self.start()..self.end()
    }

    /// Whether the selection is empty (a caret).
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    /// Whether the head is before the anchor (the selection was extended backwards).
    pub fn is_reversed(&self) -> bool {
        self.anchor > self.head
    }

    /// Returns an equivalent selection with the anchor at [`Selection::start`] and the head
    /// at [`Selection::end`].
    pub fn normalized(&self) -> Selection {
        Selection {
            anchor: self.start(),
            head: self.end(),
        }
    }

    /// Adjusts the selection for an insertion of `inserted_len` bytes at `offset`.
    ///
    /// Endpoints at or after the insertion point move forward; a caret exactly at the
    /// insertion point ends up after the inserted text.
    pub fn after_insert(self, offset: usize, inserted_len: usize) -> Selection {
        let shift = |position: usize| {
            if position < offset {
                position
            } else {
                position + inserted_len
            }
        };
        Selection {
            anchor: shift(self.anchor),
            head: shift(self.head),
        }
    }

    /// Adjusts the selection for deleting `range`.
    ///
    /// Endpoints inside or at the edges of the deleted range collapse to `range.start`;
    /// endpoints after it move back by the deleted length.
    pub fn after_delete(self, range: Range<usize>) -> Selection {
        let deleted = range.end.saturating_sub(range.start);
        let adjust = |position: usize| {
            if position <= range.start {
                position
            } else if position < range.end {
                range.start
            } else {
                position - deleted
            }
        };
        Selection {
            anchor: adjust(self.anchor),
            head: adjust(self.head),
        }
    }

    /// Adjusts the selection for replacing `range` with `inserted_len` bytes.
    ///
    /// Implemented as deletion of `range` followed by insertion at `range.start`.
    /// Endpoints at, inside or at the end of the replaced range collapse to the end of the
    /// inserted text (a selection covering the replaced range becomes a caret after the
    /// replacement, as in common editors).
    pub fn after_replace(self, range: Range<usize>, inserted_len: usize) -> Selection {
        self.after_delete(range.clone())
            .after_insert(range.start, inserted_len)
    }
}
