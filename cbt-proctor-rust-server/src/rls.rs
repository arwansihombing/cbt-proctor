use sqlx::{postgres::PgPoolOptions, PgPool, Postgres, Transaction};
use uuid::Uuid;

/// Opens a PostgreSQL transaction scoped to a single tenant via `SET LOCAL app.tenant_id`.
/// Automatically resets when the transaction commits or rolls back.
#[allow(dead_code)]
pub async fn begin_tenant_tx<'a>(
    app_pool: &'a PgPool,
    tenant_id: Uuid,
) -> Result<Transaction<'a, Postgres>, String> {
    let mut tx = app_pool
        .begin()
        .await
        .map_err(|e| format!("begin tx failed: {e}"))?;
    sqlx::query("SELECT set_config('app.tenant_id', $1, true)")
        .bind(tenant_id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("set app.tenant_id failed: {e}"))?;
    Ok(tx)
}

/// Connects to the RLS-enforced runtime role (`cbt_app`, `NOSUPERUSER NOBYPASSRLS`).
#[allow(dead_code)]
pub async fn connect_app_pool(base_url: &str) -> Result<PgPool, String> {
    let url = std::env::var("DATABASE_APP_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| replace_url_user(base_url, "cbt_app", "cbt_app_pass"));
    PgPoolOptions::new()
        .max_connections(16)
        .connect(&url)
        .await
        .map_err(|e| format!("connect cbt_app pool failed: {e}"))
}

/// Connects to the BYPASSRLS admin role (`cbt_admin`) used strictly for pre-auth lookup & Dinas analytics.
#[allow(dead_code)]
pub async fn connect_admin_pool(base_url: &str) -> Result<PgPool, String> {
    let url = std::env::var("DATABASE_ADMIN_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| replace_url_user(base_url, "cbt_admin", "cbt_admin_pass"));
    PgPoolOptions::new()
        .max_connections(8)
        .connect(&url)
        .await
        .map_err(|e| format!("connect cbt_admin pool failed: {e}"))
}

fn replace_url_user(base_url: &str, user: &str, pass: &str) -> String {
    if let Ok(mut parsed) = url::Url::parse(base_url) {
        let _ = parsed.set_username(user);
        let _ = parsed.set_password(Some(pass));
        return parsed.to_string();
    }
    base_url.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::{TENANT_SMAN1_ID, TENANT_SMKTEK_ID};
    use crate::db::ServerDb;

    async fn setup_pools() -> (PgPool, PgPool) {
        let base_url = std::env::var("DATABASE_URL")
            .unwrap_or_else(|_| "postgres://postgres:test@localhost:5432/cbt".to_string());
        // Ensure migrations + seed have run first
        let _ = ServerDb::connect(&base_url).await.unwrap();
        let app_pool = connect_app_pool(&base_url).await.expect("cbt_app pool");
        let admin_pool = connect_admin_pool(&base_url).await.expect("cbt_admin pool");
        (app_pool, admin_pool)
    }

    #[tokio::test]
    async fn sec33_sec34_sec35_postgresql_force_rls_isolation() {
        let (app_pool, admin_pool) = setup_pools().await;
        let sman1 = Uuid::parse_str(TENANT_SMAN1_ID).unwrap();
        let smktek = Uuid::parse_str(TENANT_SMKTEK_ID).unwrap();

        // 1. Unset app.tenant_id as cbt_app -> 0 rows (safe default)
        let unset_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM exams")
            .fetch_one(&app_pool)
            .await
            .unwrap();
        assert_eq!(unset_count, 0, "unset app.tenant_id must return 0 rows");

        // 2. Same tenant (SMAN1) sees EX-2026-MTK-01
        let mut tx_sman1 = begin_tenant_tx(&app_pool, sman1).await.unwrap();
        let sman1_count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM exams WHERE id = 'EX-2026-MTK-01'")
                .fetch_one(&mut *tx_sman1)
                .await
                .unwrap();
        assert_eq!(sman1_count, 1);
        tx_sman1.rollback().await.unwrap();

        // 3. SEC-33: Cross-tenant read (SMKTEK cannot see SMAN1's exam or users)
        let mut tx_smk = begin_tenant_tx(&app_pool, smktek).await.unwrap();
        let cross_exam: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM exams WHERE id = 'EX-2026-MTK-01'")
                .fetch_one(&mut *tx_smk)
                .await
                .unwrap();
        assert_eq!(cross_exam, 0, "SEC-33: cross-tenant exam read must be 0");
        let cross_users: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE school_id = 'SCH-SMAN1'")
                .fetch_one(&mut *tx_smk)
                .await
                .unwrap();
        assert_eq!(cross_users, 0, "SEC-33: cross-tenant user read must be 0");

        // 4. SEC-34: Cross-tenant write rejected by RLS WITH CHECK
        let bad_insert = sqlx::query(
            "INSERT INTO exams (id, school_id, tenant_id, title, subject, duration_minutes, is_active, questions_json, created_at_ms)
             VALUES ('EX-RLS-EVIL','SCH-SMAN1',$1,'Evil','Hack',30,TRUE,'[]',0)",
        )
        .bind(sman1)
        .execute(&mut *tx_smk)
        .await;
        assert!(
            bad_insert.is_err(),
            "SEC-34: cross-tenant INSERT must fail RLS WITH CHECK"
        );
        tx_smk.rollback().await.unwrap();

        // 5. SEC-35: cbt_admin (BYPASSRLS) sees BOTH schools for Dinas analytics
        let school_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM schools")
            .fetch_one(&admin_pool)
            .await
            .unwrap();
        assert!(
            school_count >= 2,
            "SEC-35: cbt_admin must see all target schools"
        );
    }
}
