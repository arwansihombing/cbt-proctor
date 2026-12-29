# CBT Proctor Suite v2.1.0 — Execution Plan (`PLAN.md`)

**Date:** 2026-12-29  
**Repo Root:** `C:\Users\Administrator\.gemini\antigravity\scratch`  
**Audit Prerequisite:** [`APK_AUDIT_REPORT.md`](APK_AUDIT_REPORT.md) (**APPROVED**)  
**Reference Specs:** [`docs/`](docs/) (9 files)

---

## 1. Approved Architecture Decisions (`D1–D5`)

| ID | Decision | Summary |
|---|---|---|
| **D1** | Face embedding model | 512-dim ArcFace MobileFaceNet TFLite bundled at `assets/models/mobilefacenet.tflite` (~5 MB, cosine ≥ `0.60`); automatic fallback to 128-dim Y-plane (`face_embedding_version = "legacy_128"`) on RAM < 3 GB or unavailable TFLite. No runtime download. |
| **D2** | Per-exam DEK distribution (`T2`) | `exams.dek_encrypted` wrapped by `CHUNK_KEK` (never leaves server). On `POST /api/v1/exam/session/start`, derive `session_dek = HKDF-SHA256(ikm=exam_dek, salt=session_id, info="chunk-v1")`, sent over TLS and held in memory only. Chunks encrypted with `session_dek` + `AAD = "{exam_id}:{chunk_index}:{session_id}"` + random 12-byte nonce per request. |
| **D3** | Face metric wire format (`T18`) | Plaintext float32 embedding base64 over TLS with session binding (`Authorization: Bearer` + `X-Session-Token`). APK wraps immediately with Android Keystore AES-GCM before persisting. Periodic re-verify every 5 min (configurable). |
| **D4** | Database (`T0`, `T0b`, `T4`) | Migrate `cbt-proctor-rust-server` from SQLite (`rusqlite`) to **PostgreSQL 16 (`sqlx`)** with **FORCE RLS** (`cbt_app` `NOBYPASSRLS` + `cbt_admin` `BYPASSRLS` strictly for auth lookup, host routing, and `SUPER_ADMIN` Dinas analytics). Initialize git before `T1` and commit per task. |
| **D5** | App Links hybrid (`T22`) | Static `autoVerify="true"` for `https://*.cbt.dinas.id/ujian/` + `/.well-known/assetlinks.json`, plus custom scheme `cbt://exam/<exam_id>?host=<tenant>&t=<token>` for dynamic custom domains (web redirects mobile → `cbt://`, fallback in-browser). |

### Scope Exclusions (v2.1.0)
- `T11` push webhook: **migration + SSRF URL validation + `501 Not Implemented` skeleton only** (full delivery deferred to v2.2).
- No O3–O8 (grade passback, LTI 1.3, SSO, billing/quota, Dapodik, similarity detection).
- No WA gateway, SPP, SIPATUH, Hubin, Perpustakaan, e-Rapor.
- `arwan-diskless/` and `*.zip` in `scratch/` are excluded in `.gitignore` and never modified or committed.
- APK rebuild runs **only after** server + UI `T1..T25` complete.

---

## 2. Task-by-Task Matrix (`T0`, `T0b`, `T1..T25`, `APK v2.1.0`)

| Task | Commit Scope | Key Files Created / Modified | Migration (up + down) | Est. LOC | Tests / SEC IDs |
|---|---|---|---|---:|---|
| **T-APK-AUDIT** | *(done)* | `APK_AUDIT_REPORT.md`, `docs/*.md` (9 files) | — | ~700 | Audit approved |
| **T0** | `chore(t0): tooling + git init` | `.gitignore`, `docker-compose.yml`, `Makefile`, `scripts/dev.sh`, `PLAN.md` | — | ~180 | Tool checks (`psql`, `jq`, `caddy`, `git`) |
| **T0b** | `chore(t0b): migrate sqlite → postgresql 16` | `cbt-proctor-rust-server/{Cargo.toml,.env.example,src/db.rs,src/main.rs,src/routes.rs}` | `0001_initial_schema` | ~1,900 | 6 existing server + 17 APK-rust tests |
| **T1** | `feat(t1): api key lifecycle + argon2id + audit log` | `src/auth.rs`, `src/routes.rs`, `src/db.rs`, `Cargo.toml` | `0002_api_keys_audit` (`tenants` stub, `api_keys`, `audit_log`) | ~550 | SEC-01, SEC-02, SEC-03, SEC-10 |
| **T2** | `feat(t2): hkdf session dek + aad chunk encryption` | `src/crypto.rs`, `src/routes.rs`, `src/db.rs`, `static/app.js` | `0003_chunk_dek` (`dek_encrypted`, `chunk_access_log`) | ~420 | SEC-08, SEC-09, SEC-10, HKDF/rotation tests |
| **T3** | `feat(t3): ssrf guard safe_fetch` | `src/ssrf.rs`, `src/routes.rs`, `Cargo.toml` | — | ~260 | SEC-04..SEC-07, SEC-28, SEC-29 |
| **T4** | `feat(t4): rbac + postgresql rls` | `src/db.rs`, `src/auth.rs`, `src/routes.rs`, `src/main.rs` | `0004_rbac_rls` (`tenant_id`, `cbt_app`/`cbt_admin`, RLS) | ~480 | SEC-11, SEC-12, SEC-33..SEC-35 |
| **T5** | `feat(t5): admin proctor unlock with audit + realtime` | `src/routes.rs`, `src/db.rs` | `0005_proctor_unlock` (`admin_unlock_log`) | ~240 | SEC-13, SEC-14, SEC-16, SEC-17 |
| **T6** | `feat(t6): grading_source + token logging` | `src/ai.rs`, `src/models.rs`, `src/routes.rs` | — | ~90 | SEC-19, SEC-20 |
| **T12** | `feat(t12): multi-tenant hierarchy + jwt + dinas scope` | `src/jwt.rs`, `src/auth.rs`, `src/routes.rs`, `src/db.rs` | `0006_multi_tenant` (`tenants` full, `exams.scope/target_schools/status/language`) | ~450 | SEC-33..SEC-35, JWT claims tests |
| **T10** | `feat(t10): lms pull api key + lms_pull_log` | `src/routes.rs`, `src/db.rs`, `src/models.rs` | `0007_lms_pull` (`lms_pull_log`) | ~320 | SEC-21..SEC-27 |
| **T11** | `feat(t11): lms push webhook skeleton (501)` | `src/routes.rs`, `src/db.rs` | `0008_lms_webhook_skeleton` (`lms_webhook_secret_encrypted`) | ~120 | SEC-28, SEC-29, HTTP 501 test |
| **T13** | `feat(t13): user hierarchy + excel import + password export` | `src/excel.rs`, `src/routes.rs`, `src/db.rs`, `Cargo.toml` | `0009_user_hierarchy` (`nisn/nip/nik/created_by/initial_password_hash`) | ~520 | SEC-40, CSV/XLSX import & 1x export |
| **T15** | `feat(t15): signed deep link hmac validation` | `src/deeplink.rs`, `src/routes.rs` | — | ~160 | SEC-36..SEC-39 |
| **T17** | `feat(t17): lms data import + external_id mapping` | `src/lms_sync.rs`, `src/routes.rs`, `src/excel.rs` | `0010_lms_entities` (`classes`, `subjects`, `idempotency_keys`) | ~380 | Sync mapping + Excel fallback tests |
| **T18** | `feat(t18): face metric sync + tls contract` | `src/face.rs`, `src/routes.rs`, `src/db.rs` | `0011_face_metrics` (`face_metric_encrypted`, `face_version`, `face_dim`) | ~280 | SEC-41..SEC-45 |
| **T19** | `feat(t19): bilingual exam + ui i18n endpoint` | `src/i18n.rs`, `src/models.rs`, `src/routes.rs` | `0012_bilingual` (`ui_language`) | ~220 | SEC-46..SEC-48 |
| **T20** | `feat(t20): cross-exam dinas + aggregate analytics` | `src/routes.rs`, `src/db.rs` | — | ~260 | SEC-49..SEC-52 |
| **T21** | `feat(t21): question bank pool + scramble + excel import` | `src/pool.rs`, `src/excel.rs`, `src/routes.rs`, `src/db.rs` | `0013_question_banks` (`question_banks`, `bank_questions`, `question_order`, `option_order`) | ~480 | SEC-53..SEC-56 |
| **T22** | `feat(t22): domain management + caddy on-demand tls` | `src/domain.rs`, `src/routes.rs`, `Caddyfile` | — | ~260 | SEC-57..SEC-60 |
| **T23** | `feat(t23): byok ai multi-provider (8 providers)` | `src/ai/providers/{mod,gemini,groq,openai,anthropic,deepseek,mistral,openrouter,xai}.rs`, `src/routes.rs` | `0014_byok_ai` (`teacher_ai_keys`) | ~820 | SEC-61..SEC-65 |
| **T24** | `feat(t24): sync state machine + retry + dry-run` | `src/lms_sync.rs`, `src/routes.rs`, `src/db.rs` | `0015_sync_engine` (`sync_state`, `sync_log`) | ~360 | SEC-66..SEC-70 |
| **T25** | `feat(t25): google drive backup + 30d retention` | `src/backup.rs`, `src/routes.rs` | `0016_drive_backup` (`backup_configs`, `backup_runs`) | ~420 | SEC-71..SEC-74 |
| **T14** | `feat(t14): co-branding + design tokens` | `cbt-proctor-aistudio-ui/src/styles/tokens.css`, Tailwind config, server branding injection + `/brand/*.svg` | — | ~240 | TS build + token check |
| **T7** | `feat(t7): admin api-keys, unlock, lms, domain, sync ui` | `cbt-proctor-aistudio-ui/src/pages/*` + `static/app.js` | — | ~950 | TS build + manual route checks |
| **T16** | `feat(t16): rwd layout + bilingual ui across all routes` | `cbt-proctor-aistudio-ui/src/{i18n/*,components/*,App.tsx}` | — | ~750 | TS build + 320..1440px RWD |
| **T8** | `test(t8): e2e security suite sec-01..74 + ci` | `scripts/e2e-security.sh`, `.github/workflows/ci.yml` | — | ~550 | SEC-01..SEC-74 (`ALL PASS`) |
| **T9** | `docs(t9): update changelog, readme, security, openapi` | `CHANGELOG.md`, `README.md`, `SECURITY.md`, `OPENAPI.yaml` | — | ~650 | Doc validation |
| **APK** | `feat(apk): v2.1.0 multi-tenant, dek-aad, mobilefacenet, bilingual, app-links` | `proctor-exam-byod/{rust-core,android}/*` | Local SQLite schema v2 | ~1,300 | Rust tests + JUnit + `assembleDebug` (0 warn) |

---

## 3. PostgreSQL RLS Role Design (`T4`)

- **`cbt_app`** (`NOSUPERUSER NOBYPASSRLS`): Used by all normal tenant requests via `begin_tenant_tx(&app_pool, tenant_id)` which executes `SELECT set_config('app.tenant_id', $1, true)` inside a `sqlx::Transaction`.
- **`cbt_admin`** (`NOSUPERUSER BYPASSRLS`): Used strictly for:
  1. Pre-auth lookup (API key prefix lookup, JWT login user lookup, `Host` header tenant resolution, Caddy `/api/v1/domain/allow`).
  2. `SUPER_ADMIN` cross-tenant Dinas endpoints (`GET /api/v1/dinas/analytics`, `GET /api/v1/dinas/exams`, `POST /api/v1/dinas/exams`).
- **Policy template (applied with `ENABLE` + `FORCE ROW LEVEL SECURITY` on every tenant table):**
  ```sql
  CREATE POLICY tenant_isolation ON <table>
    USING (tenant_id = NULLIF(current_setting('app.tenant_id', true), '')::uuid)
    WITH CHECK (tenant_id = NULLIF(current_setting('app.tenant_id', true), '')::uuid);
  ```

---

## 4. Verification Commands & Acceptance Criteria

```bash
# Rust server
cd cbt-proctor-rust-server
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --all-features

# UI build
npm --prefix cbt-proctor-aistudio-ui run build
npx --prefix cbt-proctor-aistudio-ui tsc --noEmit

# E2E security suite (SEC-01..SEC-74)
./scripts/e2e-security.sh

# Android APK (final step only)
cd proctor-exam-byod/rust-core && cargo test && cargo ndk -t arm64-v8a -t armeabi-v7a -o ../android/app/src/main/jniLibs build --release
cd ../android && ./gradlew :app:testDebugUnitTest :app:assembleDebug
```
