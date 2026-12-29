-- 0004_rbac_rls.up.sql
-- T4: Add tenant_id to all tenant tables, create cbt_app (NOBYPASSRLS) & cbt_admin (BYPASSRLS) roles,
-- enable FORCE ROW LEVEL SECURITY with tenant_isolation policies.

DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'cbt_app') THEN
        CREATE ROLE cbt_app LOGIN NOSUPERUSER NOBYPASSRLS NOCREATEDB NOCREATEROLE PASSWORD 'cbt_app_pass';
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'cbt_admin') THEN
        CREATE ROLE cbt_admin LOGIN NOSUPERUSER BYPASSRLS NOCREATEDB NOCREATEROLE PASSWORD 'cbt_admin_pass';
    END IF;
END
$$;

-- Add tenant_id columns (nullable first for backfill)
ALTER TABLE schools          ADD COLUMN IF NOT EXISTS tenant_id UUID;
ALTER TABLE users            ADD COLUMN IF NOT EXISTS tenant_id UUID;
ALTER TABLE exams            ADD COLUMN IF NOT EXISTS tenant_id UUID;
ALTER TABLE sessions         ADD COLUMN IF NOT EXISTS tenant_id UUID;
ALTER TABLE alerts           ADD COLUMN IF NOT EXISTS tenant_id UUID;
ALTER TABLE answers          ADD COLUMN IF NOT EXISTS tenant_id UUID;
ALTER TABLE submissions      ADD COLUMN IF NOT EXISTS tenant_id UUID;
ALTER TABLE chunk_access_log ADD COLUMN IF NOT EXISTS tenant_id UUID;

-- Backfill from tenants table via school code (fallback to SMAN1 default tenant UUID)
UPDATE schools s
   SET tenant_id = COALESCE((SELECT t.id FROM tenants t WHERE t.code = s.id), '00000000-0000-4000-8000-000000000101'::uuid)
 WHERE s.tenant_id IS NULL;

UPDATE users u
   SET tenant_id = COALESCE((SELECT t.id FROM tenants t WHERE t.code = u.school_id), '00000000-0000-4000-8000-000000000101'::uuid)
 WHERE u.tenant_id IS NULL;

UPDATE exams e
   SET tenant_id = COALESCE((SELECT t.id FROM tenants t WHERE t.code = e.school_id), '00000000-0000-4000-8000-000000000101'::uuid)
 WHERE e.tenant_id IS NULL;

UPDATE sessions s
   SET tenant_id = COALESCE((SELECT t.id FROM tenants t WHERE t.code = s.school_id), '00000000-0000-4000-8000-000000000101'::uuid)
 WHERE s.tenant_id IS NULL;

UPDATE alerts a
   SET tenant_id = COALESCE((SELECT t.id FROM tenants t WHERE t.code = a.school_id), '00000000-0000-4000-8000-000000000101'::uuid)
 WHERE a.tenant_id IS NULL;

UPDATE answers ans
   SET tenant_id = COALESCE((SELECT e.tenant_id FROM exams e WHERE e.id = ans.exam_id), '00000000-0000-4000-8000-000000000101'::uuid)
 WHERE ans.tenant_id IS NULL;

UPDATE submissions sub
   SET tenant_id = COALESCE((SELECT e.tenant_id FROM exams e WHERE e.id = sub.exam_id), '00000000-0000-4000-8000-000000000101'::uuid)
 WHERE sub.tenant_id IS NULL;

UPDATE chunk_access_log cal
   SET tenant_id = COALESCE((SELECT e.tenant_id FROM exams e WHERE e.id = cal.exam_id), '00000000-0000-4000-8000-000000000101'::uuid)
 WHERE cal.tenant_id IS NULL;

-- Enforce NOT NULL and index tenant_id (default SMAN1 only kept OFF so missing tenant_id fails closed)
ALTER TABLE schools          ALTER COLUMN tenant_id SET NOT NULL;
ALTER TABLE users            ALTER COLUMN tenant_id SET NOT NULL;
ALTER TABLE exams            ALTER COLUMN tenant_id SET NOT NULL;
ALTER TABLE sessions         ALTER COLUMN tenant_id SET NOT NULL;
ALTER TABLE alerts           ALTER COLUMN tenant_id SET NOT NULL;
ALTER TABLE answers          ALTER COLUMN tenant_id SET NOT NULL;
ALTER TABLE submissions      ALTER COLUMN tenant_id SET NOT NULL;
ALTER TABLE chunk_access_log ALTER COLUMN tenant_id SET NOT NULL;

-- Also add foreign keys idempotently
CREATE INDEX IF NOT EXISTS idx_users_tenant       ON users (tenant_id);
CREATE INDEX IF NOT EXISTS idx_exams_tenant       ON exams (tenant_id);
CREATE INDEX IF NOT EXISTS idx_sessions_tenant    ON sessions (tenant_id);
CREATE INDEX IF NOT EXISTS idx_alerts_tenant      ON alerts (tenant_id);
CREATE INDEX IF NOT EXISTS idx_answers_tenant     ON answers (tenant_id);
CREATE INDEX IF NOT EXISTS idx_submissions_tenant ON submissions (tenant_id);

-- Grant privileges to non-superuser runtime roles
GRANT USAGE ON SCHEMA public TO cbt_app, cbt_admin;
GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO cbt_app, cbt_admin;
GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA public TO cbt_app, cbt_admin;
ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO cbt_app, cbt_admin;
ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT USAGE, SELECT ON SEQUENCES TO cbt_app, cbt_admin;

-- Enable & FORCE RLS on all tenant-scoped tables
DO $$
DECLARE
    tbl TEXT;
BEGIN
    FOREACH tbl IN ARRAY ARRAY[
        'schools',
        'users',
        'exams',
        'sessions',
        'alerts',
        'answers',
        'submissions',
        'api_keys',
        'audit_log',
        'chunk_access_log'
    ]
    LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', tbl);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', tbl);
        EXECUTE format('DROP POLICY IF EXISTS tenant_isolation ON %I', tbl);
        EXECUTE format(
            'CREATE POLICY tenant_isolation ON %I
             USING (tenant_id = NULLIF(current_setting(''app.tenant_id'', true), '''')::uuid)
             WITH CHECK (tenant_id = NULLIF(current_setting(''app.tenant_id'', true), '''')::uuid)',
            tbl
        );
    END LOOP;
END
$$;
