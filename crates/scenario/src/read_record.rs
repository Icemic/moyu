use std::collections::HashSet;
use std::hash::{BuildHasherDefault, Hasher};

use anyhow::Result;
use moyu_pal::fs::{
    append_to_appdata, read_from_appdata, remove_from_appdata, write_to_appdata_atomic,
};
use moyu_pal::sync::mpsc::{Receiver, Sender};
use serde::Serialize;
use sixu::Fingerprint;
use sixu::format::{Block, ChildContent, Story};
use sixu::runtime::LineContext;
use ts_rs::TS;

const RECORD_PATH: &str = "read_record.bin";
const JOURNAL_PATH: &str = "read_journal.bin";

const RECORD_MAGIC: &[u8; 8] = b"MOYUREC\0";
const RECORD_FORMAT_VERSION: u16 = 1;

/// Journal size that triggers a snapshot rewrite.
///
/// A newly read line is handed to the writer immediately, so this is the only
/// batching decision left: it trades snapshot rewrites against journal size.
const COMPACT_BYTES: usize = 32 * 1024;

/// Keys are `Fingerprint` outputs, which are already uniformly distributed,
/// so identity hashing is both safe and faster than SipHash.
#[derive(Default)]
pub(crate) struct IdentityHasher(u64);

impl Hasher for IdentityHasher {
    fn write(&mut self, _: &[u8]) {
        unreachable!("read record keys are only hashed as u64")
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = value;
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

pub(crate) type LineSet = HashSet<u64, BuildHasherDefault<IdentityHasher>>;

/// A batch of work for the single writer task.
pub(crate) enum WriteJob {
    /// Append `keys` to the journal, or rewrite the snapshot when `compact` is set.
    Flush {
        keys: Vec<u64>,
        compact: bool,
        done: Option<moyu_pal::sync::oneshot::Sender<()>>,
    },
    /// Remove both files and reset the in-memory bookkeeping.
    Clear {
        done: Option<moyu_pal::sync::oneshot::Sender<()>>,
    },
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReadStatsEntry {
    pub story: String,
    pub total_lines: u32,
    pub read_lines: u32,
}

/// Read-record state shared by the plugin and its writer task.
pub(crate) struct ReadRecord {
    keys: LineSet,
    /// Keys the writer refused because its queue was full; retried on the next frame.
    unsent: Vec<u64>,
    pending: Option<u64>,
    journal_bytes: usize,
}

impl Default for ReadRecord {
    fn default() -> Self {
        Self {
            keys: LineSet::default(),
            unsent: Vec::new(),
            pending: None,
            journal_bytes: 0,
        }
    }
}

impl ReadRecord {
    /// 64-bit line key derived from the semantic fingerprint of the AST child.
    pub(crate) fn line_key(fingerprint: &Fingerprint) -> u64 {
        let bytes = fingerprint.as_bytes();
        u64::from_be_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ])
    }

    pub(crate) fn key_to_hex(key: u64) -> String {
        format!("{:016x}", key)
    }

    pub(crate) fn key_from_hex(value: &str) -> Option<u64> {
        if value.len() != 16 || !value.chars().all(|ch| ch.is_ascii_hexdigit()) {
            return None;
        }

        u64::from_str_radix(value, 16).ok()
    }

    /// Commit the previous line and resolve whether `key` was already read.
    ///
    /// The returned value reflects the state *before* this call, so the host can
    /// decide whether to stop skipping while the line is still unread.
    /// The second value is the newly read key, which the caller hands to the
    /// writer right away.
    pub(crate) fn begin_line(&mut self, key: u64) -> (bool, Option<u64>) {
        let committed = self.commit_pending();
        let was_read = self.keys.contains(&key);
        self.pending = Some(key);
        (was_read, committed)
    }

    /// Whether `key` is already recorded as read.
    pub(crate) fn is_read(&self, key: u64) -> bool {
        self.keys.contains(&key)
    }

    /// Number of distinct lines currently recorded as read.
    pub(crate) fn recorded_count(&self) -> usize {
        self.keys.len()
    }

    /// Mark the displayed line as read.
    ///
    /// Returns the key when it is new, so the caller can hand it to the writer
    /// immediately instead of batching it.
    pub(crate) fn commit_pending(&mut self) -> Option<u64> {
        let key = self.pending.take()?;
        self.keys.insert(key).then_some(key)
    }

    /// Forget the displayed line without marking it as read.
    pub(crate) fn discard_pending(&mut self) {
        self.pending = None;
    }

    /// Whether a displayed line is still waiting to be acknowledged.
    #[cfg(test)]
    pub(crate) fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    pub(crate) fn clear(&mut self) {
        self.keys.clear();
        self.unsent.clear();
        self.pending = None;
        self.journal_bytes = 0;
    }

    /// Take back the keys that are still waiting for the writer.
    pub(crate) fn take_unsent(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.unsent)
    }

    /// Keep back keys that could not be handed to the writer.
    pub(crate) fn defer(&mut self, keys: Vec<u64>) {
        if keys.is_empty() {
            return;
        }

        let mut combined = keys;
        combined.append(&mut self.unsent);
        self.unsent = combined;
    }

    /// Whether the journal is large enough to be folded into a snapshot.
    ///
    /// Deferred keys are already part of `keys`, so a compaction makes them
    /// unnecessary: the snapshot written by the writer contains them.
    pub(crate) fn should_compact(&self) -> bool {
        self.journal_bytes > 0 && self.journal_bytes + self.unsent.len() * 8 >= COMPACT_BYTES
    }

    fn apply_appended(&mut self, appended: usize) {
        self.journal_bytes += appended;
    }

    fn apply_compacted(&mut self) {
        self.journal_bytes = 0;
    }

    /// Serialize the full snapshot. Keys are sorted for stable output.
    fn encode_snapshot(&self) -> Vec<u8> {
        let version = Fingerprint::VERSION.as_bytes();
        let key_version_len = u16::try_from(version.len()).unwrap_or(u16::MAX);

        let mut keys = self.keys.iter().copied().collect::<Vec<_>>();
        keys.sort_unstable();

        let mut bytes = Vec::with_capacity(16 + version.len() + keys.len() * 8);
        bytes.extend_from_slice(RECORD_MAGIC);
        bytes.extend_from_slice(&RECORD_FORMAT_VERSION.to_le_bytes());
        bytes.extend_from_slice(&key_version_len.to_le_bytes());
        bytes.extend_from_slice(version);
        bytes.extend_from_slice(&(keys.len() as u32).to_le_bytes());

        for key in keys {
            bytes.extend_from_slice(&key.to_le_bytes());
        }

        bytes
    }

    fn decode_snapshot(bytes: &[u8]) -> Result<Vec<u64>> {
        if bytes.len() < 16 || &bytes[0..8] != RECORD_MAGIC {
            anyhow::bail!("invalid read record header");
        }

        let format_version = u16::from_le_bytes([bytes[8], bytes[9]]);
        if format_version != RECORD_FORMAT_VERSION {
            anyhow::bail!("unsupported read record format version {}", format_version);
        }

        let key_version_len = u16::from_le_bytes([bytes[10], bytes[11]]) as usize;
        let version_end = 12 + key_version_len;
        if bytes.len() < version_end + 4 {
            anyhow::bail!("truncated read record header");
        }

        let key_version = std::str::from_utf8(&bytes[12..version_end])?;
        if key_version != Fingerprint::VERSION {
            anyhow::bail!(
                "read record key version mismatch (stored: {}, current: {})",
                key_version,
                Fingerprint::VERSION
            );
        }

        let count = u32::from_le_bytes([
            bytes[version_end],
            bytes[version_end + 1],
            bytes[version_end + 2],
            bytes[version_end + 3],
        ]) as usize;

        let keys_start = version_end + 4;
        let available = (bytes.len() - keys_start) / 8;
        if available < count {
            anyhow::bail!(
                "read record is truncated (expected {} keys, found {})",
                count,
                available
            );
        }

        Ok(bytes[keys_start..keys_start + count * 8]
            .chunks_exact(8)
            .map(|chunk| {
                u64::from_le_bytes([
                    chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7],
                ])
            })
            .collect())
    }

    fn decode_journal(bytes: &[u8]) -> Vec<u64> {
        // A partially written tail is expected after a crash and is dropped.
        bytes
            .chunks_exact(8)
            .map(|chunk| {
                u64::from_le_bytes([
                    chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7],
                ])
            })
            .collect()
    }

    /// Load the record and journal from appdata.
    ///
    /// Missing or broken files are treated as an empty record so gameplay is never
    /// blocked. A snapshot that exists but cannot be decoded also drops the
    /// journal, because both files were written by the same key version.
    pub(crate) async fn load() -> Self {
        let mut record = Self::default();

        let mut snapshot_usable = true;
        match read_from_appdata(RECORD_PATH).await {
            Ok(Some(bytes)) => match Self::decode_snapshot(&bytes) {
                Ok(keys) => record.keys.extend(keys),
                Err(error) => {
                    snapshot_usable = false;
                    log::warn!("failed to load read record, starting empty: {}", error);
                }
            },
            Ok(None) => {}
            Err(error) => {
                snapshot_usable = false;
                log::warn!("failed to read read record: {}", error);
            }
        }

        if snapshot_usable {
            if let Ok(Some(bytes)) = read_from_appdata(JOURNAL_PATH).await {
                let keys = Self::decode_journal(&bytes);
                record.journal_bytes = keys.len() * 8;
                record.keys.extend(keys);
            }
        }

        record.keys.shrink_to_fit();
        record
    }
}

/// Count the distinct text lines of a story and how many of them are read.
pub(crate) fn count_story_read_lines(story: &Story, record: &ReadRecord) -> (u32, u32) {
    let mut total = LineSet::default();
    let mut read = 0u32;

    for paragraph in &story.paragraphs {
        collect_block_read_lines(&paragraph.block, record, &mut total, &mut read);
    }

    (total.len() as u32, read)
}

fn collect_block_read_lines(
    block: &Block,
    record: &ReadRecord,
    total: &mut LineSet,
    read: &mut u32,
) {
    for child in block.children() {
        match &child.content {
            ChildContent::TextLine(..) => {
                let key = ReadRecord::line_key(&sixu::fingerprint_child_semantics(child));
                if total.insert(key) && record.is_read(key) {
                    *read += 1;
                }
            }
            ChildContent::Block(inner) => {
                collect_block_read_lines(inner, record, total, read);
            }
            _ => {}
        }
    }
}

/// Single writer task: all read-record file IO goes through this loop, which is
/// what makes append / compact / clear ordering safe without any locking tricks.
pub(crate) async fn run_writer(
    record: std::sync::Arc<moyu_pal::sync::Mutex<ReadRecord>>,
    mut receiver: Receiver<WriteJob>,
) {
    while let Some(job) = receiver.recv().await {
        match job {
            WriteJob::Flush {
                keys,
                compact,
                done,
            } => {
                if compact {
                    let snapshot = record.lock().encode_snapshot();
                    match write_to_appdata_atomic(RECORD_PATH, snapshot).await {
                        Ok(()) => {
                            if let Err(error) = remove_from_appdata(JOURNAL_PATH).await {
                                log::warn!(
                                    "failed to remove read journal after compact: {}",
                                    error
                                );
                            }
                            record.lock().apply_compacted();
                        }
                        Err(error) => {
                            log::warn!("failed to compact read record: {}", error);
                        }
                    }
                } else if !keys.is_empty() {
                    let bytes = keys.iter().flat_map(|key| key.to_le_bytes()).collect();
                    match append_to_appdata(JOURNAL_PATH, bytes).await {
                        Ok(()) => {
                            record.lock().apply_appended(keys.len());
                        }
                        Err(error) => {
                            log::warn!("failed to append read journal: {}", error);
                            // Keep them in memory; the writer retries on the next frame.
                            record.lock().defer(keys);
                        }
                    }
                }

                if let Some(done) = done {
                    let _ = done.send(());
                }
            }
            WriteJob::Clear { done } => {
                record.lock().clear();
                // Missing files are the normal case when nothing was written yet.
                if let Err(error) = remove_from_appdata(JOURNAL_PATH).await {
                    log::debug!("read journal was not removed: {}", error);
                }
                if let Err(error) = remove_from_appdata(RECORD_PATH).await {
                    log::debug!("read record was not removed: {}", error);
                }
                if let Some(done) = done {
                    let _ = done.send(());
                }
            }
        }
    }
}

/// Handle for the plugin side of the read record.
///
/// Everything a read line needs to reach the disk goes through here: the key is
/// handed to the writer as soon as the line is acknowledged, so there is no
/// batching window in which a quit could lose it.
pub(crate) struct ReadRecordHandle {
    pub(crate) state: std::sync::Arc<moyu_pal::sync::Mutex<ReadRecord>>,
    pub(crate) writer: Sender<WriteJob>,
}

impl ReadRecordHandle {
    /// Record the identity of the line that is about to be displayed.
    ///
    /// Returns `(key, was_read)`. During warp the pending state is left untouched
    /// so that debug jumps do not flood the read record, but `was_read` is still
    /// resolved so the host renders the correct state.
    pub(crate) fn observe_line(&self, warp_active: bool, line: &LineContext<'_>) -> (u64, bool) {
        let key = ReadRecord::line_key(&line.content_fingerprint);

        let (was_read, committed) = {
            let mut record = self.state.lock();
            if warp_active {
                return (key, record.is_read(key));
            }
            record.begin_line(key)
        };

        if let Some(committed) = committed {
            self.dispatch(vec![committed]);
        }

        (key, was_read)
    }

    /// Mark the displayed line as read and persist it immediately.
    pub(crate) fn commit_pending(&self) {
        let committed = self.state.lock().commit_pending();

        if let Some(committed) = committed {
            self.dispatch(vec![committed]);
        }
    }

    /// Forget the displayed line without marking it as read.
    pub(crate) fn discard_pending(&self) {
        self.state.lock().discard_pending();
    }

    /// Retry keys the writer could not take, and fold the journal into a snapshot
    /// once it gets large.
    ///
    /// Called once per frame. Normal operation does nothing here.
    pub(crate) fn pump(&self) {
        let (retry, compact) = {
            let mut record = self.state.lock();
            if record.should_compact() {
                // The snapshot contains every key in memory, so the journal and
                // the deferred keys become unnecessary.
                record.take_unsent();
                (Vec::new(), true)
            } else {
                (record.take_unsent(), false)
            }
        };

        if compact {
            self.queue(WriteJob::Flush {
                keys: Vec::new(),
                compact: true,
                done: None,
            });
        } else {
            self.dispatch(retry);
        }
    }

    /// Wait for the writer to catch up.
    ///
    /// The job carries no keys: it only guarantees that everything queued before
    /// it has been written when `done` fires.
    pub(crate) fn send_flush(&self, done: Option<moyu_pal::sync::oneshot::Sender<()>>) {
        let retry = self.state.lock().take_unsent();
        self.dispatch(retry);

        self.queue(WriteJob::Flush {
            keys: Vec::new(),
            compact: false,
            done,
        });
    }

    /// Forget everything immediately, then queue removal of the files.
    ///
    /// Clearing in memory first means queries see the empty state at once instead
    /// of waiting for the writer to catch up.
    pub(crate) fn send_clear(&self) {
        self.state.lock().clear();

        self.queue(WriteJob::Clear { done: None });
    }

    /// Hand keys to the writer, keeping them for a retry when the queue is full.
    fn dispatch(&self, keys: Vec<u64>) {
        if keys.is_empty() {
            return;
        }

        let job = WriteJob::Flush {
            keys,
            compact: false,
            done: None,
        };

        if let Err(error) = self.writer.try_send(job) {
            // The keys are already part of the in-memory set, so putting them
            // back only delays the append.
            if let moyu_pal::sync::mpsc::error::TrySendError::Full(WriteJob::Flush {
                keys, ..
            })
            | moyu_pal::sync::mpsc::error::TrySendError::Closed(WriteJob::Flush {
                keys, ..
            }) = error
            {
                self.state.lock().defer(keys);
            } else {
                log::warn!("failed to queue read record append");
            }
        }
    }

    fn queue(&self, job: WriteJob) {
        if let Err(error) = self.writer.try_send(job) {
            log::warn!("failed to queue read record write: {}", error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record_with(keys: &[u64]) -> ReadRecord {
        let mut record = ReadRecord::default();
        for key in keys {
            record.keys.insert(*key);
        }
        record
    }

    #[test]
    fn pending_is_committed_on_next_line() {
        let mut record = ReadRecord::default();

        assert_eq!(record.begin_line(1), (false, None));
        assert!(!record.is_read(1), "the displayed line is not read yet");

        assert_eq!(
            record.begin_line(1),
            (true, Some(1)),
            "the second look sees the first one and hands it to the writer"
        );
        assert!(record.is_read(1));
        assert_eq!(
            record.begin_line(1),
            (true, None),
            "an already recorded key is not written twice"
        );
    }

    #[test]
    fn discard_pending_leaves_line_unread() {
        let mut record = ReadRecord::default();

        record.begin_line(1);
        record.discard_pending();

        assert!(!record.is_read(1));
        assert_eq!(record.commit_pending(), None);
        assert!(!record.is_read(1));
    }

    #[test]
    fn commit_reports_only_new_keys() {
        let mut record = record_with(&[7]);

        assert_eq!(record.begin_line(7).1, None);
        assert_eq!(record.commit_pending(), None);

        record.begin_line(8);
        assert_eq!(record.commit_pending(), Some(8));
        assert_eq!(record.commit_pending(), None, "pending was already taken");
    }

    #[test]
    fn snapshot_roundtrip() {
        let record = record_with(&[5, 1, 9]);
        let bytes = record.encode_snapshot();
        let mut decoded = ReadRecord::decode_snapshot(&bytes).unwrap();
        decoded.sort_unstable();

        assert_eq!(decoded, vec![1, 5, 9]);
    }

    #[test]
    fn snapshot_of_empty_record_roundtrips() {
        let record = ReadRecord::default();
        let bytes = record.encode_snapshot();
        assert!(ReadRecord::decode_snapshot(&bytes).unwrap().is_empty());
    }

    #[test]
    fn journal_drops_partial_tail() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&1u64.to_le_bytes());
        bytes.extend_from_slice(&2u64.to_le_bytes());
        bytes.extend_from_slice(&[0, 0, 0]);

        assert_eq!(ReadRecord::decode_journal(&bytes), vec![1, 2]);
    }

    #[test]
    fn snapshot_rejects_key_version_change() {
        let record = record_with(&[1]);
        let mut bytes = record.encode_snapshot();

        // Overwrite the first byte of the key version string.
        bytes[12] = b'X';

        assert!(ReadRecord::decode_snapshot(&bytes).is_err());
    }

    #[test]
    fn snapshot_rejects_truncated_key_table() {
        let record = record_with(&[1, 2, 3]);
        let mut bytes = record.encode_snapshot();
        bytes.truncate(bytes.len() - 4);

        assert!(ReadRecord::decode_snapshot(&bytes).is_err());
    }

    #[test]
    fn compaction_triggers_when_the_journal_grows() {
        let mut record = record_with(&[1, 2, 3]);
        assert!(!record.should_compact(), "empty journal needs no rewrite");

        record.journal_bytes = COMPACT_BYTES;
        assert!(record.should_compact());
    }

    #[test]
    fn deferred_keys_count_towards_the_journal_size() {
        let mut record = record_with(&[1]);
        record.journal_bytes = COMPACT_BYTES - 8;

        assert!(!record.should_compact());
        record.defer(vec![2]);
        assert!(
            record.should_compact(),
            "a deferred key is still waiting to be written"
        );
    }

    #[test]
    fn deferred_keys_are_retried_in_order() {
        let mut record = ReadRecord::default();

        record.defer(vec![1]);
        record.defer(vec![2]);

        assert_eq!(record.take_unsent(), vec![2, 1]);
        assert!(record.take_unsent().is_empty());
    }

    #[test]
    fn story_stats_count_distinct_lines() {
        let (_, story) = sixu::parser::parse(
            "test",
            r#"
::entry {
alpha
beta
alpha
{
gamma
}
}
"#,
        )
        .unwrap();

        let mut record = ReadRecord::default();
        assert_eq!(count_story_read_lines(&story, &record), (3, 0));

        let first_key = {
            let child = story.paragraphs[0]
                .block
                .children()
                .iter()
                .find(|child| {
                    matches!(
                        &child.content,
                        ChildContent::TextLine(_, sixu::format::Text::Text(text), _)
                            if text == "alpha"
                    )
                })
                .expect("alpha line should exist");
            ReadRecord::line_key(&sixu::fingerprint_child_semantics(child))
        };

        record.keys.insert(first_key);
        assert_eq!(count_story_read_lines(&story, &record), (3, 1));
    }

    #[test]
    fn hex_roundtrip() {
        let key = 0x0123_4567_89ab_cdef;
        let hex = ReadRecord::key_to_hex(key);
        assert_eq!(hex, "0123456789abcdef");
        assert_eq!(ReadRecord::key_from_hex(&hex), Some(key));
        assert_eq!(ReadRecord::key_from_hex("nope"), None);
        assert_eq!(ReadRecord::key_from_hex("0123456789ABCDE"), None);
    }
}
