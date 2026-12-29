-- 0006_multi_tenant.down.sql
DROP INDEX IF EXISTS idx_exams_target_schools;
DROP INDEX IF EXISTS idx_exams_scope_status;
ALTER TABLE exams
    DROP COLUMN IF EXISTS language,
    DROP COLUMN IF EXISTS status,
    DROP COLUMN IF EXISTS target_schools,
    DROP COLUMN IF EXISTS scope;
