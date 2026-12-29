-- 0012_bilingual.up.sql
-- T19: Separate UI language preference per user (independent from monolingual exam language)

ALTER TABLE users
    ADD COLUMN IF NOT EXISTS ui_language TEXT NOT NULL DEFAULT 'id' CHECK (ui_language IN ('id', 'en'));
