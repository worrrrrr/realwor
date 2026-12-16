//! Internal undo/redo stacks. The public API lives on [`crate::EditorDocument`].

use std::collections::VecDeque;

use crate::selection::Selection;

/// One primitive replace operation: `removed` was replaced by `inserted` at byte `start`.
///
/// Applying the patch in reverse (`replace(start..start + inserted.len(), &removed)`)
/// undoes it; applying it forwards (`replace(start..start + removed.len(), &inserted)`)
/// redoes it. Grouped edits are sequences of patches whose offsets were valid at the time
/// each patch was applied; they are undone in reverse order and redone in forward order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EditPatch {
    pub start: usize,
    pub removed: String,
    pub inserted: String,
}

/// One undo step: a single edit or a group of edits, plus the document selections before
/// and after the step.
#[derive(Debug, Clone)]
pub(crate) struct HistoryEntry {
    pub patches: Vec<EditPatch>,
    pub selection_before: Vec<Selection>,
    pub selection_after: Vec<Selection>,
}

/// Bounded undo/redo stacks.
///
/// Invariant: `undo.len() + redo.len() <= limit` (unless `limit == 0`, in which case both
/// are empty).
#[derive(Debug, Clone)]
pub(crate) struct History {
    undo: VecDeque<HistoryEntry>,
    redo: Vec<HistoryEntry>,
    limit: usize,
}

impl History {
    pub(crate) fn new(limit: usize) -> Self {
        History {
            undo: VecDeque::new(),
            redo: Vec::new(),
            limit,
        }
    }

    pub(crate) fn limit(&self) -> usize {
        self.limit
    }

    pub(crate) fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
        self.trim();
    }

    /// Drops the oldest entries until both stacks fit the current limit.
    fn trim(&mut self) {
        while self.undo.len() > self.limit {
            self.undo.pop_front();
        }
        while self.redo.len() > self.limit {
            // The oldest redo entry is at the front; the most recent is at the back.
            self.redo.remove(0);
        }
        if self.limit == 0 {
            self.undo.clear();
            self.redo.clear();
        }
    }

    /// Records a new undo step. Any redo history is discarded.
    pub(crate) fn push(&mut self, entry: HistoryEntry) {
        self.redo.clear();
        if self.limit == 0 {
            return;
        }
        self.undo.push_back(entry);
        while self.undo.len() > self.limit {
            self.undo.pop_front();
        }
    }

    /// Moves the most recent undo step to the redo stack and returns a copy of it.
    ///
    /// Returns `None` when there is nothing to undo. The caller applies the inverse
    /// patches to the text.
    pub(crate) fn undo(&mut self) -> Option<HistoryEntry> {
        let entry = self.undo.pop_back()?;
        if self.limit == 0 {
            return None;
        }
        self.redo.push(entry.clone());
        Some(entry)
    }

    /// Moves the most recent redo step back to the undo stack and returns a copy of it.
    ///
    /// Returns `None` when there is nothing to redo. The caller applies the patches to the
    /// text.
    pub(crate) fn redo(&mut self) -> Option<HistoryEntry> {
        let entry = self.redo.pop()?;
        if self.limit == 0 {
            return None;
        }
        self.undo.push_back(entry.clone());
        while self.undo.len() > self.limit {
            self.undo.pop_front();
        }
        Some(entry)
    }

    pub(crate) fn undo_len(&self) -> usize {
        self.undo.len()
    }

    pub(crate) fn redo_len(&self) -> usize {
        self.redo.len()
    }

    pub(crate) fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
}
