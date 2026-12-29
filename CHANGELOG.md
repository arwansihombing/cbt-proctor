# Changelog

## [2.1.0] — 2026-12-29

### Added
- Migrated server database from SQLite (`rusqlite`) to **PostgreSQL 16 (`sqlx`)** with 16 reversible migrations (`0001`–`0016`).
- Multi-tenant hierarchy: `tenants`, `tenant_id` on all tenant tables, **FORCE ROW LEVEL SECURITY** (`cbt_app` `NOBYPASSRLS` + `cbt_admin` `BYPASSRLS`).
- API key lifecycle (`argon2id` hash + 12-char prefix + scopes + rate limit 60/600 rpm + rotate/revoke + append-only `audit_log`).
- Per-exam DEK wrapped with `CHUNK_KEK` + HKDF-SHA256 `session_dek` (D2) + AES-256-GCM AAD chunks logged to `chunk_access_log`.
- SSRF guard (`src/ssrf.rs`) on LMS URLs (`https://` only, `LMS_ALLOWLIST`, private/loopback/metadata IP block, DNS pinning, 5s timeout, 2MB cap, zero redirects).
- Admin `PERMANENT_LOCK` unlock endpoint preserving `violation_count` + `admin_unlock_log` + SSE `SESSION_UNLOCKED`.
- `grading_source: "gemini" | "local_fallback"` + token count logging on essay grading.
- Signed deep link (`HMAC-SHA256` with `LMS_SECRET`, 5-min TTL, tenant/exam binding).
- LMS Pull API (`GET /api/v1/lms/schedules`, v1.0 schema, `lms_pull_log`, `Cache-Control: no-store`).
- LMS Push Webhook skeleton (`501 Not Implemented`, `WEBHOOK_KEK`, `docs/LMS_WEBHOOK_CONTRACT.md`).
- User hierarchy (`created_by`, `SEC-40` role escalation block), CSV/XLSX import, template download, one-time argon2id password export.
- LMS data import (`classes`, `subjects`, `idempotency_keys`, `external_lms_id`, Excel fallback).
- Face metric sync encrypted at rest (`FACE_KEK`) + D3 TLS endpoint `GET /api/v1/exam/session/:session_id/face`.
- Bilingual exam (`exams.language` + `technical_terms` side-by-side) + independent UI i18n (`GET /api/v1/i18n/:lang`, ID/EN).
- Cross-exam Dinas (`scope='DINAS'`, `target_schools[]`, aggregate analytics via `cbt_admin`).
- Bank soal pool rule (`<1×` block, `1×–1.5×` warning, `≥1.5×` safe) + deterministic student-level scrambling + Excel import.
- Domain management (immediate custom CNAME activation w/o TXT, `*.cbt.dinas.id`, Caddy `on_demand_tls`, `/.well-known/assetlinks.json` per D5).
- BYOK AI multi-provider (8 providers: Gemini, Groq, OpenAI, Anthropic, DeepSeek, Mistral, OpenRouter, xAI) with `AI_KEY_KEK` encryption and priority fallback.
- Sync state machine (`pending→syncing→synced|conflict|failed`), retry backoff `[1,4,16,64]s`, dry-run, per-entity toggle.
- Google Drive backup (`BACKUP_KEK`, `pg_dump` + `.tar.gz`, 30-day retention, audited restore).
- Co-branding + design tokens (`tokens.css`) + Tailwind/Lucide RWD UI across all routes (`/`, `/login`, `/guru`, `/admin`, `/proktor`, `/ujian`).
- `scripts/e2e-security.sh` (`SEC-01..SEC-74`) and `.github/workflows/ci.yml`.

### Deferred to v2.2.0
- LMS push webhook delivery, grade passback CBT → LMS, Dapodik sync.

### Deferred to v2.3.0
- LTI 1.3, SSO sekolah, billing/quota, similarity detection.
