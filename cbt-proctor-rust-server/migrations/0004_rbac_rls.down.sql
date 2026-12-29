-- 0004_rbac_rls.down.sql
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
        EXECUTE format('DROP POLICY IF EXISTS tenant_isolation ON %I', tbl);
        EXECUTE format('ALTER TABLE %I NO FORCE ROW LEVEL SECURITY', tbl);
        EXECUTE format('ALTER TABLE %I DISABLE ROW LEVEL SECURITY', tbl);
    END LOOP;
END
$$;

ALTER TABLE chunk_access_log DROP COLUMN IF EXISTS tenant_id;
ALTER TABLE submissions      DROP COLUMN IF EXISTS tenant_id;
ALTER TABLE answers          DROP COLUMN IF EXISTS tenant_id;
ALTER TABLE alerts           DROP COLUMN IF EXISTS tenant_id;
ALTER TABLE sessions         DROP COLUMN IF EXISTS tenant_id;
ALTER TABLE exams            DROP COLUMN IF EXISTS tenant_id;
ALTER TABLE users            DROP COLUMN IF EXISTS tenant_id;
ALTER TABLE schools          DROP COLUMN IF EXISTS tenant_id;
