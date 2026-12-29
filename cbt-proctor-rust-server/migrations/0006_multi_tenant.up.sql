-- 0006_multi_tenant.up.sql
-- T12: Add scope (SCHOOL/DINAS), target_schools UUID[], status (draft/published/archived), language (id/en) to exams

ALTER TABLE exams
    ADD COLUMN IF NOT EXISTS scope TEXT NOT NULL DEFAULT 'SCHOOL' CHECK (scope IN ('SCHOOL', 'DINAS')),
    ADD COLUMN IF NOT EXISTS target_schools UUID[] NOT NULL DEFAULT ARRAY[]::UUID[],
    ADD COLUMN IF NOT EXISTS status TEXT NOT NULL DEFAULT 'published' CHECK (status IN ('draft', 'published', 'archived')),
    ADD COLUMN IF NOT EXISTS language TEXT NOT NULL DEFAULT 'id' CHECK (language IN ('id', 'en'));

CREATE INDEX IF NOT EXISTS idx_exams_scope_status ON exams (scope, status);
CREATE INDEX IF NOT EXISTS idx_exams_target_schools ON exams USING GIN (target_schools);
