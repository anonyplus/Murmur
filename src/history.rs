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
        let sql = match (q.is_empty(), starred_only) {
            (true, false) => {
                "SELECT id, timestamp, duration_ms, text, model_id, language, audio_file, audio_bytes, latency_ms, starred
                 FROM transcriptions ORDER BY timestamp DESC, id DESC LIMIT ?1"
            }
            (true, true) => {
                "SELECT id, timestamp, duration_ms, text, model_id, language, audio_file, audio_bytes, latency_ms, starred
                 FROM transcriptions WHERE starred = 1 ORDER BY timestamp DESC, id DESC LIMIT ?1"
            }
            (false, false) => {
                "SELECT id, timestamp, duration_ms, text, model_id, language, audio_file, audio_bytes, latency_ms, starred
                 FROM transcriptions WHERE text LIKE ?2 OR model_id LIKE ?2 ORDER BY timestamp DESC, id DESC LIMIT ?1"
            }
            (false, true) => {
                "SELECT id, timestamp, duration_ms, text, model_id, language, audio_file, audio_bytes, latency_ms, starred
                 FROM transcriptions WHERE starred = 1 AND (text LIKE ?2 OR model_id LIKE ?2) ORDER BY timestamp DESC, id DESC LIMIT ?1"
            }
        };

        let Ok(mut stmt) = conn.prepare(sql) else {
            return out;
        };
        let like = format!("%{q}%");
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

        let rows = if q.is_empty() {
            stmt.query_map(params![limit as i64], mapper)
        } else {
            stmt.query_map(params![limit as i64, like], mapper)
        };
        if let Ok(iter) = rows {
            for item in iter.flatten() {
                out.push(item);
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
