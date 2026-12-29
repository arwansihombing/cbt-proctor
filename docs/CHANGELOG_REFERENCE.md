## [2.1.0] — TBD

### Added
- Multi-tenant: `tenants`, `tenant_id` on all tables, PostgreSQL RLS
- User hierarchy: `created_by`, Excel import + password export, template always available
- LMS pull API key (`X-LMS-Api-Key`) + admin rotate/revoke + `lms_pull_log`
- LMS data import: CBT pull siswa/guru/kelas + Excel fallback + external_id mapping
- 4-direction API key matrix (LMS→CBT, CBT→LMS, Teacher→CBT, Teacher→LMS)
- Face metric sync from LMS + APK local verification (offline-capable)
- Bilingual exam (monolingual model B) + UI language switcher + technical_terms side-by-side
- Cross-exam Dinas (`scope=DINAS`, `target_schools[]`, one simultaneous schedule)
- Bank soal pool + student-level scramble + Excel import + template
- Domain management: custom CNAME (immediate active, no TXT) + wildcard system subdomain + on-demand TLS
- BYOK AI multi-provider (8 providers) for grade-essay + OCR
- Sync state machine + audit + dashboard + retry + dry-run + per-entity toggle
- Google Drive backup (DB dump + assets, retention 30 days)
- Signed deep link ("Mulai Ujian" from LMS) with TTL + tenant binding
- Co-branding per tenant (logo Dinas + Sekolah, primary color)
- RWD design system: tokens, breakpoints, header/sidebar/bottom-nav, /ujian fullscreen
- `grading_source` on grade-essay
- Admin UI: API keys, unlocked sessions, LMS panel, domain panel, sync dashboard
- `audit_log`, `chunk_access_log`, `lms_pull_log`, `sync_state`, `sync_log`

### Security
- API key lifecycle: argon2id, prefix, scope, rate limit, rotate/revoke
- Chunk DEK per exam + AAD
- SSRF guard on LMS URLs
- RBAC + RLS isolation
- Unlock flow + audit
- Deep link HMAC validation
- Face metric encrypted at rest (`FACE_KEK`)

### Deferred to v2.2
- LMS push webhook (full implementation; skeleton + contract in 2.1)
- Grade passback CBT → LMS
- Dapodik sync

### Deferred to v2.3
- LTI 1.3, SSO sekolah, billing/quota, similarity detection

### Tests
- SEC-01..SEC-74 automated
- CI: rust / android / ui / e2e
