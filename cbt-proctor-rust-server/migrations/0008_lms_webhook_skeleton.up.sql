-- 0008_lms_webhook_skeleton.up.sql
-- T11: Encrypted webhook secret column (WEBHOOK_KEK). Full push delivery deferred to v2.2.0.

ALTER TABLE schools
    ADD COLUMN IF NOT EXISTS lms_webhook_secret_encrypted BYTEA;
