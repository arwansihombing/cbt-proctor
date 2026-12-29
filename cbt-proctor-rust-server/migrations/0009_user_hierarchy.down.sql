-- 0009_user_hierarchy.down.sql
DROP INDEX IF EXISTS idx_users_tenant_nip;
DROP INDEX IF EXISTS idx_users_tenant_nisn;
ALTER TABLE users
    DROP COLUMN IF EXISTS must_change_password,
    DROP COLUMN IF EXISTS password_exported_at,
    DROP COLUMN IF EXISTS initial_password_hash,
    DROP COLUMN IF EXISTS can_create_users,
    DROP COLUMN IF EXISTS created_by,
    DROP COLUMN IF EXISTS display_name,
    DROP COLUMN IF EXISTS nik,
    DROP COLUMN IF EXISTS nip,
    DROP COLUMN IF EXISTS nisn,
    DROP COLUMN IF EXISTS username;
