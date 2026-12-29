-- 0013_question_banks.down.sql
ALTER TABLE sessions
    DROP COLUMN IF EXISTS option_order,
    DROP COLUMN IF EXISTS question_order;
DROP TABLE IF EXISTS bank_questions;
DROP TABLE IF EXISTS question_banks;
