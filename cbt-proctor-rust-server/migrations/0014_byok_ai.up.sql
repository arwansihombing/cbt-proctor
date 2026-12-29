-- 0014_byok_ai.up.sql
-- T23: Per-teacher BYOK AI keys (8 providers, encrypted with AI_KEY_KEK, FORCE RLS)

CREATE TABLE IF NOT EXISTS teacher_ai_keys (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    teacher_id TEXT NOT NULL,
    tenant_id UUID NOT NULL REFERENCES tenants(id),
    provider TEXT NOT NULL CHECK (provider IN (
        'gemini', 'groq', 'openai', 'anthropic', 'deepseek', 'mistral', 'openrouter', 'xai'
    )),
    key_encrypted BYTEA NOT NULL,
    prefix VARCHAR(12) NOT NULL,
    priority INT NOT NULL DEFAULT 10,
    last_used_at TIMESTAMPTZ,
    error_count INT NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_teacher_ai_keys_lookup ON teacher_ai_keys (tenant_id, teacher_id, priority ASC);

ALTER TABLE teacher_ai_keys ENABLE ROW LEVEL SECURITY;
ALTER TABLE teacher_ai_keys FORCE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS tenant_isolation ON teacher_ai_keys;
CREATE POLICY tenant_isolation ON teacher_ai_keys
    USING (tenant_id = NULLIF(current_setting('app.tenant_id', true), '')::uuid)
    WITH CHECK (tenant_id = NULLIF(current_setting('app.tenant_id', true), '')::uuid);
