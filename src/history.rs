//! SQLite WAL transcription history database with automatic retention pruning,
//! starred protection, search, and storage optimization.

use crate::portable::PortablePaths;
use crate::settings::{AudioStorageMode, RetentionPolicy};
use crate::storage_audio;
use anyhow::Result;
use chrono::{Duration, Utc};
use parking_lot::Mutex;
use rusqlite::{Connection, params};
use std::fs;

#[derive(Clone, Debug)]
pub struct HistoryEntry {
    pub id: i64,
    pub timestamp: i64,
    pub duration_ms: u32,
    pub text: String,
    pub model_id: String,
    pub language: String,
    pub audio_file: Option<String>,
    pub audio_bytes: u64,
    pub latency_ms: u32,
    pub starred: bool,
}

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub struct StorageStats {
    pub total_entries: usize,
    pub starred_entries: usize,
    pub recordings_bytes: u64,
    pub models_bytes: u64,
    pub db_bytes: u64,
}

pub struct HistoryStore {
    paths: PortablePaths,
    conn: Mutex<Connection>,
}

impl HistoryStore {
    pub fn open(paths: PortablePaths) -> Result<Self> {
        let conn = Connection::open(&paths.db_path)?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = FULL;
            CREATE TABLE IF NOT EXISTS transcriptions (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                timestamp INTEGER NOT NULL,
                duration_ms INTEGER NOT NULL DEFAULT 0,
                text TEXT NOT NULL,
                model_id TEXT NOT NULL,
                language TEXT NOT NULL DEFAULT 'en',
                audio_file TEXT,
                audio_bytes INTEGER NOT NULL DEFAULT 0,
                latency_ms INTEGER NOT NULL DEFAULT 0,
                starred INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_transcriptions_ts ON transcriptions(timestamp DESC);
            ",
        )?;
        Ok(Self {
            paths,
            conn: Mutex::new(conn),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn insert(
        &self,
        text: &str,
        model_id: &str,
        language: &str,
        duration_ms: u32,
        latency_ms: u32,
        pcm: &[f32],
        audio_mode: AudioStorageMode,
        retention: RetentionPolicy,
    ) -> Result<HistoryEntry> {
        let now = Utc::now().timestamp();
        let (audio_file, audio_bytes) = if audio_mode == AudioStorageMode::CompactAdpcm && !pcm.is_empty()
        {
            let fname = format!("gv-{}-{}.wav", now, Utc::now().timestamp_subsec_millis());
            let full = self.paths.recordings_dir.join(&fname);
            match storage_audio::write_adpcm_wav(&full, pcm) {
                Ok(sz) => (Some(fname), sz),
                Err(e) => {
                    log::warn!("Failed to write compact ADPCM recording: {e}");
                    (None, 0)
                }
            }
        } else {
            (None, 0)
        };

        let id = {
            let conn = self.conn.lock();
            conn.execute(
                "INSERT INTO transcriptions
                    (timestamp, duration_ms, text, model_id, language, audio_file, audio_bytes, latency_ms, starred)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0)",
                params![
                    now,
                    duration_ms as i64,
                    text,
                    model_id,
                    language,
                    audio_file,
                    audio_bytes as i64,
                    latency_ms as i64
                ],
            )?;
            let row_id = conn.last_insert_rowid();
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
            row_id
        };

        let _ = self.apply_retention(retention);

        Ok(HistoryEntry {
            id,
            timestamp: now,
            duration_ms,
            text: text.to_string(),
            model_id: model_id.to_string(),
            language: language.to_string(),
            audio_file,
            audio_bytes,
            latency_ms,
            starred: false,
        })
    }

    pub fn list(&self, search: &str, starred_only: bool, limit: usize) -> Vec<HistoryEntry> {
        let conn = self.conn.lock();
        let q = search.trim();
        let mut out = Vec::new();
        let sql = if starred_only {
            "SELECT id, timestamp, duration_ms, text, model_id, language, audio_file, audio_bytes, latency_ms, starred
             FROM transcriptions WHERE starred = 1 ORDER BY timestamp DESC, id DESC LIMIT ?1"
        } else {
            "SELECT id, timestamp, duration_ms, text, model_id, language, audio_file, audio_bytes, latency_ms, starred
             FROM transcriptions ORDER BY timestamp DESC, id DESC LIMIT ?1"
        };

        let Ok(mut stmt) = conn.prepare(sql) else {
            return out;
        };
        let mapper = |row: &rusqlite::Row<'_>| -> rusqlite::Result<HistoryEntry> {
            Ok(HistoryEntry {
                id: row.get(0)?,
                timestamp: row.get(1)?,
                duration_ms: row.get::<_, i64>(2)?.max(0) as u32,
                text: row.get(3)?,
                model_id: row.get(4)?,
                language: row.get(5)?,
                audio_file: row.get(6)?,
                audio_bytes: row.get::<_, i64>(7)?.max(0) as u64,
                latency_ms: row.get::<_, i64>(8)?.max(0) as u32,
                starred: row.get::<_, i64>(9)? != 0,
            })
        };

        // When searching, scan up to `limit.max(4000)` recent rows in-memory so multi-word
        // queries AND 1-edit typo tolerance ("clothse" -> "clothes") work seamlessly!
        let fetch_limit = if q.is_empty() {
            limit
        } else {
            limit.max(4000)
        };
        if let Ok(iter) = stmt.query_map(params![fetch_limit as i64], mapper) {
            for item in iter.flatten() {
                if q.is_empty() || matches_history_query(&item.text, &item.model_id, q) {
                    out.push(item);
                    if out.len() >= limit {
                        break;
                    }
                }
            }
        }
        out
    }

    pub fn toggle_star(&self, id: i64) -> Result<bool> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE transcriptions SET starred = CASE WHEN starred = 0 THEN 1 ELSE 0 END WHERE id = ?1",
            params![id],
        )?;
        let val: i64 = conn.query_row(
            "SELECT starred FROM transcriptions WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )?;
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
        Ok(val != 0)
    }

    pub fn set_starred(&self, id: i64, starred: bool) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE transcriptions SET starred = ?1 WHERE id = ?2",
            params![if starred { 1i64 } else { 0i64 }, id],
        )?;
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
        Ok(())
    }

    /// Update only the transcript text (used by inline History editing & Quick Note edits)
    /// while preserving original model, language, duration, audio, and starred flag!
    pub fn update_user_text(&self, id: i64, new_text: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE transcriptions SET text = ?1 WHERE id = ?2",
            params![new_text, id],
        )?;
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
        Ok(())
    }

    pub fn update_text(&self, id: i64, new_text: &str, model_id: &str, language: &str, latency_ms: u32) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE transcriptions SET text = ?1, model_id = ?2, language = ?3, latency_ms = ?4 WHERE id = ?5",
            params![new_text, model_id, language, latency_ms as i64, id],
        )?;
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
        Ok(())
    }

    /// Count unstarred entries older than `days` (and their audio bytes) so the UI can show
    /// accurate smart cleanup recommendations without ever touching starred notes!
    pub fn count_unstarred_older_than_days(&self, days: u32) -> (usize, u64) {
        let cutoff = (Utc::now() - Duration::days(days as i64)).timestamp();
        let conn = self.conn.lock();
        let res: rusqlite::Result<(i64, i64)> = conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(audio_bytes), 0)
             FROM transcriptions
             WHERE starred = 0 AND timestamp < ?1",
            params![cutoff],
            |r| Ok((r.get(0)?, r.get(1)?)),
        );
        match res {
            Ok((c, b)) => (c.max(0) as usize, b.max(0) as u64),
            Err(_) => (0, 0),
        }
    }

    /// Flush SQLite WAL straight into the primary database file before process exit so
    /// starring, note edits, and history entries ALWAYS survive restarts!
    pub fn checkpoint(&self) {
        let conn = self.conn.lock();
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    }

    #[allow(dead_code)]
    pub fn delete(&self, id: i64) -> Result<()> {
        let audio: Option<String> = {
            let conn = self.conn.lock();
            let a = conn
                .query_row(
                    "SELECT audio_file FROM transcriptions WHERE id = ?1",
                    params![id],
                    |r| r.get::<_, Option<String>>(0),
                )
                .ok()
                .flatten();
            conn.execute("DELETE FROM transcriptions WHERE id = ?1", params![id])?;
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
            a
        };
        if let Some(fname) = audio {
            let _ = fs::remove_file(self.paths.recordings_dir.join(fname));
        }
        Ok(())
    }

    /// Delete a single entry from SQLite while keeping its audio file temporarily on disk
    /// so a 5-second Undo popup can restore it 100% losslessly! Call [`finalize_deleted_audio`]
    /// once the Undo window expires.
    pub fn delete_reversible(&self, id: i64) -> Result<Option<HistoryEntry>> {
        let conn = self.conn.lock();
        let entry = conn
            .query_row(
                "SELECT id, timestamp, duration_ms, text, model_id, language, audio_file, audio_bytes, latency_ms, starred
                 FROM transcriptions WHERE id = ?1",
                params![id],
                |row| {
                    Ok(HistoryEntry {
                        id: row.get(0)?,
                        timestamp: row.get(1)?,
                        duration_ms: row.get::<_, i64>(2)?.max(0) as u32,
                        text: row.get(3)?,
                        model_id: row.get(4)?,
                        language: row.get(5)?,
                        audio_file: row.get(6)?,
                        audio_bytes: row.get::<_, i64>(7)?.max(0) as u64,
                        latency_ms: row.get::<_, i64>(8)?.max(0) as u32,
                        starred: row.get::<_, i64>(9)? != 0,
                    })
                },
            )
            .ok();
        if entry.is_some() {
            conn.execute("DELETE FROM transcriptions WHERE id = ?1", params![id])?;
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
        }
        Ok(entry)
    }

    /// Delete ALL unstarred entries (`starred = 0`) at once while ALWAYS protecting starred
    /// entries (`starred = 1`) and holding audio files until the 5-second Undo window expires!
    pub fn delete_all_unstarred_reversible(&self) -> Result<Vec<HistoryEntry>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, timestamp, duration_ms, text, model_id, language, audio_file, audio_bytes, latency_ms, starred
             FROM transcriptions WHERE starred = 0 ORDER BY timestamp DESC, id DESC",
        )?;
        let entries: Vec<HistoryEntry> = stmt
            .query_map([], |row| {
                Ok(HistoryEntry {
                    id: row.get(0)?,
                    timestamp: row.get(1)?,
                    duration_ms: row.get::<_, i64>(2)?.max(0) as u32,
                    text: row.get(3)?,
                    model_id: row.get(4)?,
                    language: row.get(5)?,
                    audio_file: row.get(6)?,
                    audio_bytes: row.get::<_, i64>(7)?.max(0) as u64,
                    latency_ms: row.get::<_, i64>(8)?.max(0) as u32,
                    starred: row.get::<_, i64>(9)? != 0,
                })
            })?
            .flatten()
            .collect();
        drop(stmt);

        if !entries.is_empty() {
            conn.execute("DELETE FROM transcriptions WHERE starred = 0", [])?;
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
        }
        Ok(entries)
    }

    /// Losslessly restore previously removed entries (preserving original IDs, timestamps,
    /// audio filenames, and star flags) when the user clicks Undo within the 5-second window.
    pub fn restore_entries(&self, entries: &[HistoryEntry]) -> Result<usize> {
        if entries.is_empty() {
            return Ok(0);
        }
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        for e in entries {
            tx.execute(
                "INSERT OR REPLACE INTO transcriptions
                    (id, timestamp, duration_ms, text, model_id, language, audio_file, audio_bytes, latency_ms, starred)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    e.id,
                    e.timestamp,
                    e.duration_ms as i64,
                    e.text,
                    e.model_id,
                    e.language,
                    e.audio_file,
                    e.audio_bytes as i64,
                    e.latency_ms as i64,
                    if e.starred { 1i64 } else { 0i64 }
                ],
            )?;
        }
        tx.commit()?;
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
        Ok(entries.len())
    }

    /// Permanently delete audio files belonging to expired reversible deletions (safe against
    /// deleting any file still referenced in SQLite).
    pub fn finalize_deleted_audio(&self, entries: &[HistoryEntry]) {
        let candidates: Vec<&str> = entries
            .iter()
            .filter_map(|e| e.audio_file.as_deref())
            .collect();
        if candidates.is_empty() {
            return;
        }
        let still_referenced: std::collections::HashSet<String> = {
            let conn = self.conn.lock();
            conn.prepare("SELECT audio_file FROM transcriptions WHERE audio_file IS NOT NULL")
                .ok()
                .and_then(|mut st| {
                    st.query_map([], |r| r.get::<_, String>(0))
                        .ok()
                        .map(|rows| rows.flatten().collect())
                })
                .unwrap_or_default()
        };
        for fname in candidates {
            if !still_referenced.contains(fname) {
                let _ = fs::remove_file(self.paths.recordings_dir.join(fname));
            }
        }
    }

    /// Apply configured retention policy. Starred entries are ALWAYS protected.
    /// Returns number of deleted entries.
    pub fn apply_retention(&self, policy: RetentionPolicy) -> Result<usize> {
        let doomed: Vec<(i64, Option<String>)> = {
            let conn = self.conn.lock();
            match policy {
                RetentionPolicy::KeepForever => return Ok(0),
                RetentionPolicy::KeepLast(keep) => {
                    let mut stmt = conn.prepare(
                        "SELECT id, audio_file FROM transcriptions
                         WHERE starred = 0
                         ORDER BY timestamp DESC, id DESC
                         LIMIT -1 OFFSET ?1",
                    )?;
                    stmt.query_map(params![keep as i64], |r| Ok((r.get(0)?, r.get(1)?)))?
                        .flatten()
                        .collect()
                }
                RetentionPolicy::KeepDays(days) => {
                    let cutoff = (Utc::now() - Duration::days(days as i64)).timestamp();
                    let mut stmt = conn.prepare(
                        "SELECT id, audio_file FROM transcriptions
                         WHERE starred = 0 AND timestamp < ?1",
                    )?;
                    stmt.query_map(params![cutoff], |r| Ok((r.get(0)?, r.get(1)?)))?
                        .flatten()
                        .collect()
                }
            }
        };

        if doomed.is_empty() {
            return Ok(0);
        }

        {
            let conn = self.conn.lock();
            for (id, _) in &doomed {
                let _ = conn.execute("DELETE FROM transcriptions WHERE id = ?1", params![id]);
            }
        }
        for (_, audio) in &doomed {
            if let Some(fname) = audio {
                let _ = fs::remove_file(self.paths.recordings_dir.join(fname));
            }
        }
        Ok(doomed.len())
    }

    /// Apply retention, purge orphaned audio files, and VACUUM SQLite.
    pub fn prune_and_vacuum(&self, policy: RetentionPolicy) -> Result<usize> {
        let removed = self.apply_retention(policy)?;
        let known: std::collections::HashSet<String> = {
            let conn = self.conn.lock();
            let mut stmt = conn.prepare(
                "SELECT audio_file FROM transcriptions WHERE audio_file IS NOT NULL",
            )?;
            let set: std::collections::HashSet<String> = stmt
                .query_map([], |r| r.get::<_, String>(0))?
                .flatten()
                .collect();
            let _ = conn.execute_batch("VACUUM;");
            set
        };

        if let Ok(entries) = fs::read_dir(&self.paths.recordings_dir) {
            for e in entries.flatten() {
                if let Some(name) = e.file_name().to_str()
                    && !known.contains(name) {
                        let _ = fs::remove_file(e.path());
                    }
            }
        }
        Ok(removed)
    }

    pub fn stats(&self) -> StorageStats {
        let (total_entries, starred_entries) = {
            let conn = self.conn.lock();
            let t: i64 = conn
                .query_row("SELECT COUNT(*) FROM transcriptions", [], |r| r.get(0))
                .unwrap_or(0);
            let s: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM transcriptions WHERE starred = 1",
                    [],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            (t.max(0) as usize, s.max(0) as usize)
        };
        let recordings_bytes = PortablePaths::dir_size_bytes(&self.paths.recordings_dir);
        let models_bytes = PortablePaths::dir_size_bytes(&self.paths.models_dir);
        let db_bytes = self
            .paths
            .db_path
            .metadata()
            .map(|m| m.len())
            .unwrap_or(0);
        StorageStats {
            total_entries,
            starred_entries,
            recordings_bytes,
            models_bytes,
            db_bytes,
        }
    }

    pub fn audio_path(&self, filename: &str) -> std::path::PathBuf {
        self.paths.recordings_dir.join(filename)
    }
}

/// Optimal String Alignment (Damerau-Levenshtein) distance ≤ 1 check on ASCII slices:
/// returns `true` if `a` and `b` differ by at most 1 substitution, insertion, deletion,
/// or adjacent transposition (e.g. `"clothse"` ↔ `"clothes"`, `"metaprolol"` ↔ `"metoprolol"`).
fn is_within_one_edit_ascii(a: &[u8], b: &[u8]) -> bool {
    if a == b {
        return true;
    }
    let la = a.len();
    let lb = b.len();
    if la.abs_diff(lb) > 1 {
        return false;
    }
    // Find first differing index
    let mut i = 0usize;
    while i < la && i < lb && a[i] == b[i] {
        i += 1;
    }
    if la == lb {
        // 1 substitution OR 1 adjacent transposition
        if a[i + 1..] == b[i + 1..] {
            return true;
        }
        if i + 1 < la && a[i] == b[i + 1] && a[i + 1] == b[i] && a[i + 2..] == b[i + 2..] {
            return true;
        }
        return false;
    }
    // 1 insertion or deletion
    if la + 1 == lb {
        a[i..] == b[i + 1..]
    } else {
        a[i + 1..] == b[i..]
    }
}

/// Returns `true` if a history entry's text or model_id matches a search query
/// (case-insensitive substring OR all whitespace tokens matching with 1-edit typo tolerance
/// on ASCII words ≥ 4 characters).
pub fn matches_history_query(text: &str, model_id: &str, query: &str) -> bool {
    let q = query.trim();
    if q.is_empty() {
        return true;
    }
    let q_low = q.to_lowercase();
    if model_id.to_lowercase().contains(&q_low) {
        return true;
    }
    if text.to_lowercase().contains(&q_low) {
        return true;
    }
    let tokens: Vec<String> = q
        .split_whitespace()
        .map(|t| {
            t.trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
        })
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.is_empty() {
        return false;
    }
    let text_low = text.to_lowercase();
    tokens.iter().all(|tok| {
        if text_low.contains(tok.as_str()) {
            return true;
        }
        if tok.is_ascii() && tok.len() >= 4 {
            let tb = tok.as_bytes();
            text.split(|c: char| !c.is_alphanumeric()).any(|word| {
                if !word.is_ascii() || word.len().abs_diff(tb.len()) > 1 {
                    return false;
                }
                let wl = word.to_ascii_lowercase();
                is_within_one_edit_ascii(wl.as_bytes(), tb)
            })
        } else {
            false
        }
    })
}

/// Find sorted, merged `(start_byte, end_byte)` highlight spans inside `text` matching `query`.
///
/// Highlights:
/// 1. Exact case-insensitive substring occurrences of each query token (works for English,
///    Arabic, and all Unicode scripts using char-aligned byte offsets).
/// 2. 1-edit fuzzy word matches for ASCII query tokens ≥ 4 chars (e.g. searching `"clothse"`
///    highlights `"clothes"`!).
pub fn find_search_match_ranges(text: &str, query: &str) -> Vec<(usize, usize)> {
    let q = query.trim();
    if q.is_empty() || text.is_empty() {
        return Vec::new();
    }
    let tokens: Vec<String> = q
        .split_whitespace()
        .map(|t| {
            t.trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
        })
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.is_empty() {
        return Vec::new();
    }

    let mut ranges: Vec<(usize, usize)> = Vec::new();

    // Precompute char-by-char lowercase mapping preserving exact UTF-8 byte offsets in `text`
    let mut lower_buf = String::with_capacity(text.len());
    let mut low_to_orig: Vec<(usize, usize)> = Vec::with_capacity(text.len());
    for (orig_b, ch) in text.char_indices() {
        let orig_end = orig_b + ch.len_utf8();
        for lch in ch.to_lowercase() {
            let lb = lower_buf.len();
            lower_buf.push(lch);
            for _ in lb..lower_buf.len() {
                low_to_orig.push((orig_b, orig_end));
            }
        }
    }

    for tok in &tokens {
        // 1. Exact case-insensitive substring hits
        let mut off = 0usize;
        while off < lower_buf.len() {
            let Some(rel) = lower_buf[off..].find(tok.as_str()) else {
                break;
            };
            let s_low = off + rel;
            let e_low = s_low + tok.len();
            if let (Some(&(s_orig, _)), Some(&(_, e_orig))) =
                (low_to_orig.get(s_low), low_to_orig.get(e_low.saturating_sub(1)))
                && s_orig < e_orig
                && text.is_char_boundary(s_orig)
                && text.is_char_boundary(e_orig)
            {
                ranges.push((s_orig, e_orig));
            }
            off = e_low.max(off + 1);
        }

        // 2. 1-edit Damerau-Levenshtein fuzzy word hits for ASCII tokens >= 4 chars
        if tok.is_ascii() && tok.len() >= 4 {
            let tb = tok.as_bytes();
            let mut in_word = false;
            let mut w_start = 0usize;
            for (idx, ch) in text.char_indices() {
                let is_alnum = ch.is_alphanumeric();
                if is_alnum && !in_word {
                    in_word = true;
                    w_start = idx;
                } else if !is_alnum && in_word {
                    let word = &text[w_start..idx];
                    if word.is_ascii() && word.len().abs_diff(tb.len()) <= 1 {
                        let wl = word.to_ascii_lowercase();
                        if is_within_one_edit_ascii(wl.as_bytes(), tb) {
                            ranges.push((w_start, idx));
                        }
                    }
                    in_word = false;
                }
            }
            if in_word {
                let word = &text[w_start..];
                if word.is_ascii() && word.len().abs_diff(tb.len()) <= 1 {
                    let wl = word.to_ascii_lowercase();
                    if is_within_one_edit_ascii(wl.as_bytes(), tb) {
                        ranges.push((w_start, text.len()));
                    }
                }
            }
        }
    }

    if ranges.is_empty() {
        return ranges;
    }
    ranges.sort_unstable_by_key(|&(s, e)| (s, e));
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (s, e) in ranges {
        if let Some(last) = merged.last_mut()
            && s <= last.1
        {
            last.1 = last.1.max(e);
            continue;
        }
        merged.push((s, e));
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_search_and_highlight_handles_transposition_and_exact_hits() {
        let text = "Remember to pick up the clean clothes and metoprolol prescription.";
        assert!(matches_history_query(text, "tinyasr-en", "clothse"));
        let spans = find_search_match_ranges(text, "clothse");
        assert_eq!(spans.len(), 1);
        assert_eq!(&text[spans[0].0..spans[0].1], "clothes");

        let multi = find_search_match_ranges(text, "clothse metaprolol");
        assert_eq!(multi.len(), 2);
        assert_eq!(&text[multi[0].0..multi[0].1], "clothes");
        assert_eq!(&text[multi[1].0..multi[1].1], "metoprolol");

        // Arabic Unicode substring highlight
        let ar = "مرحبا بالعالم اليوم";
        let ar_spans = find_search_match_ranges(ar, "بالعالم");
        assert_eq!(ar_spans.len(), 1);
        assert_eq!(&ar[ar_spans[0].0..ar_spans[0].1], "بالعالم");
    }

    #[test]
    fn retention_protects_starred_entries() {
        let tmp = std::env::temp_dir().join(format!("murmur_hist_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let paths = PortablePaths::from_data_dir(tmp.clone(), tmp.join("Data")).unwrap();
        let store = HistoryStore::open(paths).unwrap();

        let e1 = store
            .insert(
                "important note",
                "tinyasr-en",
                "en",
                1200,
                60,
                &[],
                AudioStorageMode::TextOnly,
                RetentionPolicy::KeepForever,
            )
            .unwrap();
        store.toggle_star(e1.id).unwrap();

        for i in 0..5 {
            store
                .insert(
                    &format!("entry {i}"),
                    "tinyasr-en",
                    "en",
                    1000,
                    50,
                    &[],
                    AudioStorageMode::TextOnly,
                    RetentionPolicy::KeepLast(2),
                )
                .unwrap();
        }

        let all = store.list("", false, 50);
        // 1 starred + 2 unstarred = 3 entries total
        assert_eq!(all.len(), 3);
        assert!(all.iter().any(|e| e.id == e1.id && e.starred));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn star_and_text_edits_survive_db_restart_and_30d_cleanup_protects_starred() {
        let tmp = std::env::temp_dir().join(format!("murmur_persist_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let paths = PortablePaths::from_data_dir(tmp.clone(), tmp.join("Data")).unwrap();

        let (starred_id, old_unstarred_id) = {
            let store = HistoryStore::open(paths.clone()).unwrap();
            let e_star = store
                .insert(
                    "original clinical note",
                    "tinyasr-en",
                    "en",
                    2400,
                    90,
                    &[],
                    AudioStorageMode::TextOnly,
                    RetentionPolicy::KeepForever,
                )
                .unwrap();
            let e_old = store
                .insert(
                    "old scratch entry",
                    "tinyasr-en",
                    "en",
                    1100,
                    40,
                    &[],
                    AudioStorageMode::TextOnly,
                    RetentionPolicy::KeepForever,
                )
                .unwrap();
            assert!(store.toggle_star(e_star.id).unwrap());
            store
                .update_user_text(e_star.id, "edited clinical note with Ctrl+Z")
                .unwrap();

            // Backdate BOTH entries by 45 days to test 30-day cleanup protection
            let old_ts = (Utc::now() - Duration::days(45)).timestamp();
            {
                let conn = store.conn.lock();
                conn.execute(
                    "UPDATE transcriptions SET timestamp = ?1 WHERE id IN (?2, ?3)",
                    params![old_ts, e_star.id, e_old.id],
                )
                .unwrap();
            }
            store.checkpoint();
            (e_star.id, e_old.id)
        };

        // Reopen completely fresh SQLite connection (simulating full app restart!)
        let reopened = HistoryStore::open(paths).unwrap();
        let before = reopened.list("", false, 50);
        let found_star = before.iter().find(|e| e.id == starred_id).unwrap();
        assert!(found_star.starred, "star flag must survive restart");
        assert_eq!(found_star.text, "edited clinical note with Ctrl+Z");

        let (older_cnt, _) = reopened.count_unstarred_older_than_days(30);
        assert_eq!(older_cnt, 1);

        let pruned = reopened
            .prune_and_vacuum(RetentionPolicy::KeepDays(30))
            .unwrap();
        assert_eq!(pruned, 1);

        let after = reopened.list("", false, 50);
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].id, starred_id);
        assert!(after[0].starred);
        assert!(!after.iter().any(|e| e.id == old_unstarred_id));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn reversible_delete_all_protects_starred_and_restores_losslessly() {
        let tmp = std::env::temp_dir().join(format!("murmur_undo_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let paths = PortablePaths::from_data_dir(tmp.clone(), tmp.join("Data")).unwrap();
        let store = HistoryStore::open(paths).unwrap();

        let pcm = vec![0.1f32; 1600];
        let starred = store
            .insert(
                "keep this starred note",
                "tinyasr-en",
                "en",
                1000,
                40,
                &pcm,
                AudioStorageMode::CompactAdpcm,
                RetentionPolicy::KeepForever,
            )
            .unwrap();
        store.toggle_star(starred.id).unwrap();

        let u1 = store
            .insert(
                "unstarred one",
                "tinyasr-en",
                "en",
                1000,
                40,
                &pcm,
                AudioStorageMode::CompactAdpcm,
                RetentionPolicy::KeepForever,
            )
            .unwrap();
        let u2 = store
            .insert(
                "unstarred two",
                "tinyasr-en",
                "en",
                1000,
                40,
                &[],
                AudioStorageMode::TextOnly,
                RetentionPolicy::KeepForever,
            )
            .unwrap();

        let removed = store.delete_all_unstarred_reversible().unwrap();
        assert_eq!(removed.len(), 2);
        // Starred entry remains completely intact
        let mid = store.list("", false, 50);
        assert_eq!(mid.len(), 1);
        assert_eq!(mid[0].id, starred.id);
        // Audio file of deleted entry is STILL preserved on disk during the Undo window!
        let u1_audio = store.audio_path(u1.audio_file.as_deref().unwrap());
        assert!(u1_audio.exists());

        // Clicking Undo restores both unstarred entries losslessly
        assert_eq!(store.restore_entries(&removed).unwrap(), 2);
        let restored = store.list("", false, 50);
        assert_eq!(restored.len(), 3);
        assert!(restored.iter().any(|e| e.id == u1.id && e.text == "unstarred one"));
        assert!(restored.iter().any(|e| e.id == u2.id && e.text == "unstarred two"));

        // Deleting again and letting Undo expire removes the audio file on finalize
        let removed2 = store.delete_all_unstarred_reversible().unwrap();
        store.finalize_deleted_audio(&removed2);
        assert!(!u1_audio.exists());
        assert!(store.audio_path(starred.audio_file.as_deref().unwrap()).exists());
        let _ = fs::remove_dir_all(&tmp);
    }
}
