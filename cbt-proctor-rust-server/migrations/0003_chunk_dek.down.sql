-- 0003_chunk_dek.down.sql
DROP TABLE IF EXISTS chunk_access_log;
DROP INDEX IF EXISTS idx_sessions_session_id;
ALTER TABLE sessions
    DROP COLUMN IF EXISTS invalidated_at,
    DROP COLUMN IF EXISTS session_id;
ALTER TABLE exams
    DROP COLUMN IF EXISTS dek_rotated_at,
    DROP COLUMN IF EXISTS dek_encrypted;
