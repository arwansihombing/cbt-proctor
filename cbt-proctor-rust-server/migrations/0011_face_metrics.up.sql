-- 0011_face_metrics.up.sql
-- T18 / D3: Encrypted face metric vector (FACE_KEK) + version (arcface_512 / legacy_128)

ALTER TABLE users
    ADD COLUMN IF NOT EXISTS face_metric_encrypted BYTEA,
    ADD COLUMN IF NOT EXISTS face_version TEXT NOT NULL DEFAULT 'arcface_512',
    ADD COLUMN IF NOT EXISTS face_dim INT NOT NULL DEFAULT 512;
