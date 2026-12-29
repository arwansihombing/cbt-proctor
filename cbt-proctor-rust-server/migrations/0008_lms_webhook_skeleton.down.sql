-- 0008_lms_webhook_skeleton.down.sql
ALTER TABLE schools DROP COLUMN IF EXISTS lms_webhook_secret_encrypted;
