use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Strict rolling log cap to keep storage tiny on low-RAM / low-storage BYOD devices.
pub const MAX_LOG_ROWS: i64 = 500;

const KV_LOCAL_FACE_KEY: &str = "local_face_key";
pub const KV_SUPERVISOR_SECRET_HASH: &str = "supervisor_secret_hash";
pub const KV_LOCK_STATE: &str = "lock_state";
pub const KV_SESSION_META: &str = "session_meta";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AlertRecord {
    pub id: i64,
    pub timestamp_ms: i64,
    pub event_type: String,
    pub severity: String,
    pub payload_json: String,
    pub synced: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AnswerRecord {
    pub question_id: String,
    pub answer_value: String,
    pub updated_at_ms: i64,
    pub synced: bool,
}

pub struct ProctorDb {
    conn: Connection,
}

impl ProctorDb {
    /// Opens a file-backed SQLite database tuned for Android devices with 2GB RAM.
    pub fn open(path: &str) -> Result<Self, String> {
        if let Some(parent) = Path::new(path).parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("failed to create db directory: {e}"))?;
            }
        }
        let conn = Connection::open(path).map_err(|e| format!("sqlite open failed: {e}"))?;
        let db = Self { conn };
        db.init_pragmas_and_schema()?;
        Ok(db)
    }

    /// Opens an in-memory SQLite database (used in unit tests).
    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory()
            .map_err(|e| format!("sqlite in-memory open failed: {e}"))?;
        let db = Self { conn };
        db.init_pragmas_and_schema()?;
        Ok(db)
    }

    fn init_pragmas_and_schema(&self) -> Result<(), String> {
        // Keep SQLite cache strictly small (~1 MB) for 2GB RAM stability.
        self.conn
            .execute_batch(
                "
                PRAGMA journal_mode = WAL;
                PRAGMA synchronous = NORMAL;
                PRAGMA cache_size = -1024;
                PRAGMA temp_store = MEMORY;
                PRAGMA busy_timeout = 3000;

                CREATE TABLE IF NOT EXISTS proctor_logs (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    timestamp_ms INTEGER NOT NULL,
                    event_type TEXT NOT NULL,
                    severity TEXT NOT NULL,
                    payload_json TEXT NOT NULL,
                    synced INTEGER NOT NULL DEFAULT 0
                );

                CREATE INDEX IF NOT EXISTS idx_proctor_logs_synced_id
                    ON proctor_logs (synced, id);

                CREATE TABLE IF NOT EXISTS kv_store (
                    key TEXT PRIMARY KEY,
                    value TEXT NOT NULL,
                    updated_at_ms INTEGER NOT NULL
                );

                CREATE TABLE IF NOT EXISTS exam_cache (
                    exam_id TEXT PRIMARY KEY,
                    encrypted_blob TEXT NOT NULL,
                    updated_at_ms INTEGER NOT NULL
                );

                CREATE TABLE IF NOT EXISTS exam_chunks (
                    exam_id TEXT NOT NULL,
                    chunk_index INTEGER NOT NULL,
                    encrypted_blob TEXT NOT NULL,
                    updated_at_ms INTEGER NOT NULL,
                    PRIMARY KEY (exam_id, chunk_index)
                );

                CREATE TABLE IF NOT EXISTS exam_answers (
                    question_id TEXT PRIMARY KEY,
                    answer_value TEXT NOT NULL,
                    updated_at_ms INTEGER NOT NULL,
                    synced INTEGER NOT NULL DEFAULT 0
                );
                ",
            )
            .map_err(|e| format!("sqlite schema init failed: {e}"))
    }

    /// Inserts an anomaly alert with `synced = 0` and enforces the 500-row rolling cap.
    ///
    /// Pruning priority when count > `MAX_LOG_ROWS`:
    /// 1. Oldest rows already marked `synced = 1`.
    /// 2. If still over cap (extended offline period), oldest `INFO`/`WARN` rows.
    /// 3. Finally oldest rows overall so storage never exceeds 500 rows.
    pub fn insert_alert(
        &self,
        timestamp_ms: i64,
        event_type: &str,
        severity: &str,
        payload_json: &str,
    ) -> Result<i64, String> {
        self.conn
            .execute(
                "INSERT INTO proctor_logs (timestamp_ms, event_type, severity, payload_json, synced)
                 VALUES (?1, ?2, ?3, ?4, 0)",
                params![timestamp_ms, event_type, severity, payload_json],
            )
            .map_err(|e| format!("insert_alert failed: {e}"))?;

        let row_id = self.conn.last_insert_rowid();
        self.prune_rolling_logs()?;
        Ok(row_id)
    }

    pub fn prune_rolling_logs(&self) -> Result<usize, String> {
        let mut total_deleted = 0usize;
        let mut count = self.count_logs()?;
        if count <= MAX_LOG_ROWS {
            return Ok(0);
        }

        let mut excess = count - MAX_LOG_ROWS;

        // Pass 1: Delete oldest synced rows.
        let deleted_synced = self
            .conn
            .execute(
                "DELETE FROM proctor_logs
                 WHERE id IN (
                     SELECT id FROM proctor_logs
                     WHERE synced = 1
                     ORDER BY id ASC
                     LIMIT ?1
                 )",
                params![excess],
            )
            .map_err(|e| format!("prune synced failed: {e}"))?;
        total_deleted += deleted_synced;

        count = self.count_logs()?;
        if count <= MAX_LOG_ROWS {
            return Ok(total_deleted);
        }

        // Pass 2: Delete oldest low-severity rows (INFO/WARN) if device stayed offline.
        excess = count - MAX_LOG_ROWS;
        let deleted_low = self
            .conn
            .execute(
                "DELETE FROM proctor_logs
                 WHERE id IN (
                     SELECT id FROM proctor_logs
                     WHERE severity IN ('INFO', 'WARN')
                     ORDER BY id ASC
                     LIMIT ?1
                 )",
                params![excess],
            )
            .map_err(|e| format!("prune low-severity failed: {e}"))?;
        total_deleted += deleted_low;

        count = self.count_logs()?;
        if count <= MAX_LOG_ROWS {
            return Ok(total_deleted);
        }

        // Pass 3: Absolute cap fallback — delete oldest rows overall.
        excess = count - MAX_LOG_ROWS;
        let deleted_oldest = self
            .conn
            .execute(
                "DELETE FROM proctor_logs
                 WHERE id IN (
                     SELECT id FROM proctor_logs
                     ORDER BY id ASC
                     LIMIT ?1
                 )",
                params![excess],
            )
            .map_err(|e| format!("prune oldest failed: {e}"))?;
        total_deleted += deleted_oldest;

        Ok(total_deleted)
    }

    pub fn count_logs(&self) -> Result<i64, String> {
        self.conn
            .query_row("SELECT COUNT(*) FROM proctor_logs", [], |row| row.get(0))
            .map_err(|e| format!("count_logs failed: {e}"))
    }

    pub fn get_unsynced_alerts(&self, limit: usize) -> Result<Vec<AlertRecord>, String> {
        let bounded = limit.clamp(1, MAX_LOG_ROWS as usize) as i64;
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, timestamp_ms, event_type, severity, payload_json, synced
                 FROM proctor_logs
                 WHERE synced = 0
                 ORDER BY id ASC
                 LIMIT ?1",
            )
            .map_err(|e| format!("prepare get_unsynced_alerts failed: {e}"))?;

        let rows = stmt
            .query_map(params![bounded], |row| {
                let synced_int: i64 = row.get(5)?;
                Ok(AlertRecord {
                    id: row.get(0)?,
                    timestamp_ms: row.get(1)?,
                    event_type: row.get(2)?,
                    severity: row.get(3)?,
                    payload_json: row.get(4)?,
                    synced: synced_int != 0,
                })
            })
            .map_err(|e| format!("query get_unsynced_alerts failed: {e}"))?;

        let mut records = Vec::new();
        for item in rows {
            records.push(item.map_err(|e| format!("row parse failed: {e}"))?);
        }
        Ok(records)
    }

    pub fn mark_alerts_synced(&self, ids: &[i64]) -> Result<usize, String> {
        if ids.is_empty() {
            return Ok(0);
        }
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| format!("begin tx failed: {e}"))?;
        let mut updated = 0usize;
        {
            let mut stmt = tx
                .prepare("UPDATE proctor_logs SET synced = 1 WHERE id = ?1")
                .map_err(|e| format!("prepare mark_alerts_synced failed: {e}"))?;
            for id in ids {
                updated += stmt
                    .execute(params![id])
                    .map_err(|e| format!("update synced id={id} failed: {e}"))?;
            }
        }
        tx.commit().map_err(|e| format!("commit tx failed: {e}"))?;
        Ok(updated)
    }

    pub fn set_kv(&self, key: &str, value: &str, updated_at_ms: i64) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO kv_store (key, value, updated_at_ms)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET
                     value = excluded.value,
                     updated_at_ms = excluded.updated_at_ms",
                params![key, value, updated_at_ms],
            )
            .map_err(|e| format!("set_kv failed: {e}"))?;
        Ok(())
    }

    pub fn get_kv(&self, key: &str) -> Result<Option<String>, String> {
        self.conn
            .query_row(
                "SELECT value FROM kv_store WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| format!("get_kv failed: {e}"))
    }

    pub fn save_local_face_key(&self, embedding: &[f32], updated_at_ms: i64) -> Result<(), String> {
        if embedding.len() < 16 {
            return Err("face embedding dimension must be at least 16".to_string());
        }
        if embedding.iter().any(|v| !v.is_finite()) {
            return Err("face embedding contains non-finite values".to_string());
        }
        let encoded =
            serde_json::to_string(embedding).map_err(|e| format!("encode face key failed: {e}"))?;
        self.set_kv(KV_LOCAL_FACE_KEY, &encoded, updated_at_ms)
    }

    pub fn load_local_face_key(&self) -> Result<Option<Vec<f32>>, String> {
        match self.get_kv(KV_LOCAL_FACE_KEY)? {
            Some(raw) => {
                let vec: Vec<f32> = serde_json::from_str(&raw)
                    .map_err(|e| format!("decode local_face_key failed: {e}"))?;
                Ok(Some(vec))
            }
            None => Ok(None),
        }
    }

    pub fn save_exam_blob(
        &self,
        exam_id: &str,
        encrypted_blob: &str,
        updated_at_ms: i64,
    ) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO exam_cache (exam_id, encrypted_blob, updated_at_ms)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(exam_id) DO UPDATE SET
                     encrypted_blob = excluded.encrypted_blob,
                     updated_at_ms = excluded.updated_at_ms",
                params![exam_id, encrypted_blob, updated_at_ms],
            )
            .map_err(|e| format!("save_exam_blob failed: {e}"))?;
        Ok(())
    }

    pub fn load_exam_blob(&self, exam_id: &str) -> Result<Option<String>, String> {
        self.conn
            .query_row(
                "SELECT encrypted_blob FROM exam_cache WHERE exam_id = ?1",
                params![exam_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| format!("load_exam_blob failed: {e}"))
    }

    pub fn save_exam_chunk_blob(
        &self,
        exam_id: &str,
        chunk_index: i64,
        encrypted_blob: &str,
        updated_at_ms: i64,
    ) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO exam_chunks (exam_id, chunk_index, encrypted_blob, updated_at_ms)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(exam_id, chunk_index) DO UPDATE SET
                     encrypted_blob = excluded.encrypted_blob,
                     updated_at_ms = excluded.updated_at_ms",
                params![exam_id, chunk_index, encrypted_blob, updated_at_ms],
            )
            .map_err(|e| format!("save_exam_chunk_blob failed: {e}"))?;
        Ok(())
    }

    pub fn load_exam_chunk_blob(
        &self,
        exam_id: &str,
        chunk_index: i64,
    ) -> Result<Option<String>, String> {
        self.conn
            .query_row(
                "SELECT encrypted_blob FROM exam_chunks WHERE exam_id = ?1 AND chunk_index = ?2",
                params![exam_id, chunk_index],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| format!("load_exam_chunk_blob failed: {e}"))
    }

    pub fn clear_exam_chunks(&self, exam_id: &str) -> Result<usize, String> {
        self.conn
            .execute(
                "DELETE FROM exam_chunks WHERE exam_id = ?1",
                params![exam_id],
            )
            .map_err(|e| format!("clear_exam_chunks failed: {e}"))
    }

    pub fn clear_exam_chunk(&self, exam_id: &str, chunk_index: i64) -> Result<usize, String> {
        self.conn
            .execute(
                "DELETE FROM exam_chunks WHERE exam_id = ?1 AND chunk_index = ?2",
                params![exam_id, chunk_index],
            )
            .map_err(|e| format!("clear_exam_chunk failed: {e}"))
    }

    pub fn save_answer(
        &self,
        question_id: &str,
        answer_value: &str,
        updated_at_ms: i64,
    ) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO exam_answers (question_id, answer_value, updated_at_ms, synced)
                 VALUES (?1, ?2, ?3, 0)
                 ON CONFLICT(question_id) DO UPDATE SET
                     answer_value = excluded.answer_value,
                     updated_at_ms = excluded.updated_at_ms,
                     synced = 0",
                params![question_id, answer_value, updated_at_ms],
            )
            .map_err(|e| format!("save_answer failed: {e}"))?;
        Ok(())
    }

    pub fn get_unsynced_answers(&self) -> Result<Vec<AnswerRecord>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT question_id, answer_value, updated_at_ms, synced
                 FROM exam_answers
                 WHERE synced = 0
                 ORDER BY updated_at_ms ASC",
            )
            .map_err(|e| format!("prepare get_unsynced_answers failed: {e}"))?;

        let rows = stmt
            .query_map([], |row| {
                let synced_int: i64 = row.get(3)?;
                Ok(AnswerRecord {
                    question_id: row.get(0)?,
                    answer_value: row.get(1)?,
                    updated_at_ms: row.get(2)?,
                    synced: synced_int != 0,
                })
            })
            .map_err(|e| format!("query get_unsynced_answers failed: {e}"))?;

        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(|e| format!("answer row parse failed: {e}"))?);
        }
        Ok(out)
    }

    pub fn mark_answers_synced(&self, question_ids: &[String]) -> Result<usize, String> {
        if question_ids.is_empty() {
            return Ok(0);
        }
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| format!("begin answer tx failed: {e}"))?;
        let mut updated = 0usize;
        {
            let mut stmt = tx
                .prepare("UPDATE exam_answers SET synced = 1 WHERE question_id = ?1")
                .map_err(|e| format!("prepare mark_answers_synced failed: {e}"))?;
            for qid in question_ids {
                updated += stmt
                    .execute(params![qid])
                    .map_err(|e| format!("mark answer synced failed qid={qid}: {e}"))?;
            }
        }
        tx.commit()
            .map_err(|e| format!("commit answer tx failed: {e}"))?;
        Ok(updated)
    }

    pub fn clear_session_data(&self) -> Result<(), String> {
        self.conn
            .execute_batch(
                "
                DELETE FROM proctor_logs;
                DELETE FROM kv_store;
                DELETE FROM exam_answers;
                ",
            )
            .map_err(|e| format!("clear_session_data failed: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rolling_log_prunes_synced_first_and_caps_at_500() {
        let db = ProctorDb::open_in_memory().unwrap();
        let mut synced_ids = Vec::new();
        for i in 0..100 {
            let id = db
                .insert_alert(1000 + i, "TEST_SYNCED", "CRITICAL", "{}")
                .unwrap();
            synced_ids.push(id);
        }
        assert_eq!(db.mark_alerts_synced(&synced_ids).unwrap(), 100);

        for i in 0..450 {
            db.insert_alert(2000 + i, "TEST_UNSYNCED", "CRITICAL", "{}")
                .unwrap();
        }

        // Total inserted = 550, cap = 500 -> 50 oldest synced rows pruned.
        assert_eq!(db.count_logs().unwrap(), MAX_LOG_ROWS);
        let unsynced = db.get_unsynced_alerts(500).unwrap();
        assert_eq!(unsynced.len(), 450);
    }

    #[test]
    fn rolling_log_never_exceeds_500_even_offline() {
        let db = ProctorDb::open_in_memory().unwrap();
        for i in 0..600 {
            let sev = if i % 2 == 0 { "WARN" } else { "CRITICAL" };
            db.insert_alert(i, "OFFLINE_EVENT", sev, "{}").unwrap();
        }
        assert_eq!(db.count_logs().unwrap(), MAX_LOG_ROWS);
    }

    #[test]
    fn face_key_and_answers_roundtrip() {
        let db = ProctorDb::open_in_memory().unwrap();
        let emb: Vec<f32> = (0..128).map(|i| (i as f32) / 128.0).collect();
        db.save_local_face_key(&emb, 12345).unwrap();
        let loaded = db.load_local_face_key().unwrap().unwrap();
        assert_eq!(loaded.len(), 128);
        assert!((loaded[10] - emb[10]).abs() < 1e-6);

        db.save_answer("q1", "A", 100).unwrap();
        db.save_answer("q1", "C", 200).unwrap();
        let unsynced = db.get_unsynced_answers().unwrap();
        assert_eq!(unsynced.len(), 1);
        assert_eq!(unsynced[0].answer_value, "C");

        assert_eq!(db.mark_answers_synced(&["q1".to_string()]).unwrap(), 1);
        assert!(db.get_unsynced_answers().unwrap().is_empty());
    }

    #[test]
    fn clear_exam_chunk_cache_works() {
        let db = ProctorDb::open_in_memory().unwrap();
        db.save_exam_chunk_blob("EX-1", 0, "blob0", 1).unwrap();
        db.save_exam_chunk_blob("EX-1", 1, "blob1", 2).unwrap();
        db.save_exam_chunk_blob("EX-2", 0, "blob2", 3).unwrap();

        assert_eq!(db.clear_exam_chunk("EX-1", 0).unwrap(), 1);
        assert!(db.load_exam_chunk_blob("EX-1", 0).unwrap().is_none());
        assert!(db.load_exam_chunk_blob("EX-1", 1).unwrap().is_some());

        assert_eq!(db.clear_exam_chunks("EX-1").unwrap(), 1);
        assert!(db.load_exam_chunk_blob("EX-1", 1).unwrap().is_none());
        assert!(db.load_exam_chunk_blob("EX-2", 0).unwrap().is_some());
    }
}
