-- 0010_lms_entities.down.sql
DROP TABLE IF EXISTS idempotency_keys;
DROP TABLE IF EXISTS subjects;
DROP TABLE IF EXISTS classes;
ALTER TABLE users DROP COLUMN IF EXISTS external_lms_id;
