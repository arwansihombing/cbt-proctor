-- 0011_face_metrics.down.sql
ALTER TABLE users
    DROP COLUMN IF EXISTS face_dim,
    DROP COLUMN IF EXISTS face_version,
    DROP COLUMN IF EXISTS face_metric_encrypted;
