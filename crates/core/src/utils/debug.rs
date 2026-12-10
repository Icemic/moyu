//! Helpers for the debug-facing summaries nodes report.
//!
//! These live in the core crate so that every node crate, including third-party ones,
//! can build the same shape of one-line summary without duplicating the rules.

/// Longest summary [`summarize_text`] returns, in characters.
const SUMMARY_LIMIT: usize = 256;

/// Collapse runs of whitespace into single spaces and cap the length.
///
/// Node types report what they show through `Node::debug_content`, which is called for
/// every node of a tree listing; a dialog line or a backlog can be large, so the summary
/// is capped here instead of at the display site.
pub fn summarize_text(text: &str) -> String {
    let mut summary = String::new();
    let mut length = 0;
    let mut last_was_space = false;

    for ch in text.chars() {
        if length >= SUMMARY_LIMIT {
            break;
        }

        let ch = if ch.is_whitespace() { ' ' } else { ch };

        if ch == ' ' {
            if last_was_space {
                continue;
            }
            last_was_space = true;
        } else {
            last_was_space = false;
        }

        summary.push(ch);
        length += 1;
    }

    summary.trim().to_string()
}
