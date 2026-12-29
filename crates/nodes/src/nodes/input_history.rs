use std::collections::VecDeque;

use moyu_pal::time::{Duration, Instant};

const MAX_ENTRIES: usize = 100;
const MAX_TOTAL_BYTES: usize = 256 * 1024;
const COALESCE_WINDOW: Duration = Duration::from_millis(800);

/// Committed document text and scalar selection range `(anchor, focus)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HistorySnapshot {
    pub text: String,
    pub selection: (i32, i32),
}

/// How an edit interacts with the previous undo entry during coalescing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditMergeKind {
    Insert { ends_with_whitespace: bool },
    DeleteBackward,
    DeleteForward,
    Atomic,
}

#[derive(Debug, Clone)]
struct HistoryEntry {
    before: HistorySnapshot,
    after: HistorySnapshot,
    timestamp: Instant,
    kind: EditMergeKind,
}

impl HistoryEntry {
    fn byte_len(&self) -> usize {
        self.before.text.len() + self.after.text.len()
    }
}

/// Full-text snapshot undo/redo stack with time and contiguity coalescing.
#[derive(Debug)]
pub(crate) struct EditHistory {
    undo_stack: VecDeque<HistoryEntry>,
    redo_stack: Vec<HistoryEntry>,
    undo_bytes: usize,
    merge_open: bool,
}

impl EditHistory {
    pub fn new() -> Self {
        Self {
            undo_stack: VecDeque::new(),
            redo_stack: Vec::new(),
            undo_bytes: 0,
            merge_open: false,
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn break_merge(&mut self) {
        self.merge_open = false;
    }

    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.undo_bytes = 0;
        self.merge_open = false;
    }

    pub fn record(&mut self, before: HistorySnapshot, after: HistorySnapshot, kind: EditMergeKind) {
        if before.text == after.text {
            return;
        }
        self.redo_stack.clear();

        let now = Instant::now();
        let coalesced = if self.merge_open && kind != EditMergeKind::Atomic {
            if let Some(last) = self.undo_stack.back_mut() {
                let within_window =
                    now.saturating_duration_since(last.timestamp) <= COALESCE_WINDOW;
                let contiguous = last.after.selection == before.selection;
                let mergeable = match (last.kind, kind) {
                    (
                        EditMergeKind::Insert {
                            ends_with_whitespace: prev_ws,
                        },
                        EditMergeKind::Insert {
                            ends_with_whitespace: cur_ws,
                        },
                    ) => !prev_ws || cur_ws,
                    (EditMergeKind::DeleteBackward, EditMergeKind::DeleteBackward) => true,
                    (EditMergeKind::DeleteForward, EditMergeKind::DeleteForward) => true,
                    _ => false,
                };
                if within_window && contiguous && mergeable {
                    let old_len = last.after.text.len();
                    let new_len = after.text.len();
                    self.undo_bytes = self
                        .undo_bytes
                        .saturating_sub(old_len)
                        .saturating_add(new_len);
                    last.after = after.clone();
                    last.timestamp = now;
                    last.kind = kind;
                    true
                } else {
                    false
                }
            } else {
                false
            }
        } else {
            false
        };

        if !coalesced {
            let entry = HistoryEntry {
                before,
                after,
                timestamp: now,
                kind,
            };
            self.undo_bytes = self.undo_bytes.saturating_add(entry.byte_len());
            self.undo_stack.push_back(entry);
            self.merge_open = !matches!(kind, EditMergeKind::Atomic);
        }

        while self.undo_stack.len() > MAX_ENTRIES
            || (self.undo_stack.len() > 1 && self.undo_bytes > MAX_TOTAL_BYTES)
        {
            if let Some(removed) = self.undo_stack.pop_front() {
                self.undo_bytes = self.undo_bytes.saturating_sub(removed.byte_len());
            }
        }
    }

    pub fn undo(&mut self) -> Option<HistorySnapshot> {
        self.merge_open = false;
        let entry = self.undo_stack.pop_back()?;
        self.undo_bytes = self.undo_bytes.saturating_sub(entry.byte_len());
        let snapshot = entry.before.clone();
        self.redo_stack.push(entry);
        Some(snapshot)
    }

    pub fn redo(&mut self) -> Option<HistorySnapshot> {
        self.merge_open = false;
        let entry = self.redo_stack.pop()?;
        self.undo_bytes = self.undo_bytes.saturating_add(entry.byte_len());
        let snapshot = entry.after.clone();
        self.undo_stack.push_back(entry);
        Some(snapshot)
    }
}

impl Default for EditHistory {
    fn default() -> Self {
        Self::new()
    }
}
