-- 0009_user_hierarchy.up.sql
-- T13: User hierarchy, NISN/NIP/NIK natural keys, one-time initial password export tracking

ALTER TABLE users
    ADD COLUMN IF NOT EXISTS username TEXT NOT NULL DEFAULT '',
    ADD COLUMN IF NOT EXISTS nisn TEXT NOT NULL DEFAULT '',
    ADD COLUMN IF NOT EXISTS nip TEXT NOT NULL DEFAULT '',
    ADD COLUMN IF NOT EXISTS nik TEXT NOT NULL DEFAULT '',
    ADD COLUMN IF NOT EXISTS display_name TEXT NOT NULL DEFAULT '',
    ADD COLUMN IF NOT EXISTS created_by UUID,
    ADD COLUMN IF NOT EXISTS can_create_users BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN IF NOT EXISTS initial_password_hash TEXT NOT NULL DEFAULT '',
    ADD COLUMN IF NOT EXISTS password_exported_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS must_change_password BOOLEAN NOT NULL DEFAULT TRUE;

UPDATE users SET display_name = full_name WHERE display_name = '';
UPDATE users SET username = user_code WHERE username = '';
UPDATE users SET nisn = user_code WHERE role = 'SISWA' AND nisn = '';
UPDATE users SET nip = user_code WHERE role IN ('GURU', 'PENGAWAS') AND nip = '';

CREATE UNIQUE INDEX IF NOT EXISTS idx_users_tenant_nisn ON users (tenant_id, nisn) WHERE nisn != '';
CREATE UNIQUE INDEX IF NOT EXISTS idx_users_tenant_nip ON users (tenant_id, nip) WHERE nip != '';
