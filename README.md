# CBT Proctor Suite v2.1.0

Multi-tenant centralized CBT & Virtual Proctor platform (**Rust/axum + PostgreSQL 16 FORCE RLS + React/TypeScript/Tailwind + Android Kotlin/JNI**).

## Projects
- [`cbt-proctor-rust-server/`](cbt-proctor-rust-server/) — Axum + SQLx PostgreSQL 16 server (16 migrations, 33 unit/integration tests).
- [`cbt-proctor-aistudio-ui/`](cbt-proctor-aistudio-ui/) — React 18 + Vite + Tailwind CSS + Lucide RWD UI (bilingual ID/EN).
- [`proctor-exam-byod/`](proctor-exam-byod/) — Android BYOD Exam APK (Kotlin + Rust JNI `libproctor_core.so`, audit complete in [`APK_AUDIT_REPORT.md`](APK_AUDIT_REPORT.md)).
- [`docs/`](docs/) — Architecture, API key matrix, sync strategy, face verification, design system, security test plan.

## Key API Endpoints (v2.1.0)
| Method | Endpoint | Auth / Scope | Description |
|---|---|---|---|
| GET | `/api/v1/health` | public | Server health |
| POST | `/api/v1/auth/login` | NISN/user + password | JWT + session + `face_metric_b64` (D3) |
| POST/GET | `/api/v1/admin/api-keys` | `admin:api_keys:*` | Create/list argon2id API keys |
| POST | `/api/v1/admin/api-keys/:id/{rotate,revoke}` | `admin:api_keys:write` | Rotate or revoke key |
| POST | `/api/v1/exam/session/start` | public/student | HKDF `session_dek_b64` + scramble (D2, T21) |
| GET | `/api/v1/exam/chunk` | `X-Session-Token` | AES-256-GCM AAD chunk + `chunk_access_log` |
| POST | `/api/v1/admin/exams/:id/rotate-dek` | `admin:*` | Rotate per-exam DEK & invalidate sessions |
| GET | `/api/v1/exam/session/:session_id/face` | Bearer JWT + `X-Session-Token` | Face metric over TLS (D3) |
| GET | `/api/v1/exam/session/:session_id/lock-status` | session | Fast ≤2s unlock poll |
| POST | `/api/v1/admin/proctor/unlock/:session_id` | `proctor:unlock:*` | Unlock `PERMANENT_LOCK` preserving `violation_count` |
| GET | `/api/v1/lms/schedules` | `X-LMS-Api-Key` (`lms:schedule:read`) | Pull published schedules + deep link token |
| POST | `/api/v1/lms/deep-link/validate` | public | Validate HMAC deep link token |
| POST | `/api/v1/admin/schools/:id/push-schedules-to-lms` | — | HTTP `501` skeleton (v2.2.0) |
| GET/POST | `/api/v1/admin/schools/:id/lms-key{/rotate,/revoke}` | `admin:*` | Manage tenant LMS pull key |
| POST | `/api/v1/admin/schools/:id/lms/sync` | `admin:*` | Idempotent LMS import + `?dry_run=true` |
| GET/POST | `/api/v1/users{/import,/import/template.xlsx,/export-passwords.xlsx}` | `admin:*` | User hierarchy, XLSX import, 1x export |
| GET/POST | `/api/v1/dinas/{exams,analytics}` | `dinas:*` | Cross-school Dinas exams & analytics |
| GET/POST | `/api/v1/teacher/question-banks{/template.xlsx,/:id/import.xlsx,/:id/create-exam}` | `teacher:*` | Bank soal pool + scramble |
| GET/POST/DELETE | `/api/v1/teacher/ai-keys{/:id,/:id/test}` | `teacher:ai_keys:*` | BYOK AI keys (8 providers) |
| GET/PATCH | `/api/v1/admin/sync/{status,settings}` | `admin:*` | Sync state machine & per-entity toggle |
| GET/POST/DELETE | `/api/v1/admin/domain{/custom}` | `admin:*` | Custom CNAME + wildcard system subdomain |
| GET | `/api/v1/domain/allow` & `/.well-known/assetlinks.json` | public | Caddy `on_demand_tls` & App Links (D5) |
| PUT/POST/GET | `/api/v1/admin/backup/{config,run,restore/:id,list}` | `admin:*` | Google Drive backup (30d retention) |
| GET | `/api/v1/i18n/:lang` | public | UI strings (`id` / `en`) |

## Quick Verification
```bash
# Rust server
cd cbt-proctor-rust-server && DATABASE_URL=postgres://postgres:test@localhost:5432/cbt cargo test --all-features
# UI
npm --prefix cbt-proctor-aistudio-ui run build
# E2E security suite
BASE=http://127.0.0.1:8080 ./scripts/e2e-security.sh
```
