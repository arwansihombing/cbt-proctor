-- 0005_proctor_unlock.down.sql
DROP TABLE IF EXISTS admin_unlock_log;
ALTER TABLE sessions
    DROP COLUMN IF EXISTS unlocked_by,
    DROP COLUMN IF EXISTS unlocked_at,
    DROP COLUMN IF EXISTS reviewed,
    DROP COLUMN IF EXISTS permanent_lock;
