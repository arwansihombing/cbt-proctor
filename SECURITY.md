# Security Architecture — CBT Proctor Suite v2.1.0

## Controls Implemented
1. **Multi-Tenant Isolation (PostgreSQL `FORCE RLS`):** All tenant-scoped tables enable and force Row Level Security using `NULLIF(current_setting('app.tenant_id', true), '')::uuid`. Runtime connections use `cbt_app` (`NOSUPERUSER NOBYPASSRLS`); `cbt_admin` (`BYPASSRLS`) is restricted to pre-auth lookup, host resolution, and `SUPER_ADMIN` Dinas analytics.
2. **API Key Lifecycle:** Stored solely as `argon2id` PHC hash + 12-char prefix. Enforces per-route scopes (`403` on mismatch), revocation/rotation (`401`), sliding-window rate limits (`60 rpm` default, `600 rpm` on `/api/v1/proctor/*`), and append-only `audit_log`.
3. **Chunk Encryption (Decision D2):** Per-exam 32-byte DEK wrapped under `CHUNK_KEK`. On session start, server derives `session_dek = HKDF-SHA256(ikm=exam_dek, salt=session_id, info="chunk-v1")`. Chunks are encrypted with AES-256-GCM + `AAD = "{exam_id}:{chunk_index}:{session_id}"` + random 12-byte nonce per request.
4. **SSRF Guard:** `src/ssrf.rs` requires `https://`, checks `LMS_ALLOWLIST`, resolves DNS, blocks RFC1918/loopback/link-local/metadata IPv4 & IPv6, pins validated IP, disables redirects, enforces 5s timeout and 2MB cap.
5. **Biometrics at Rest (Decision D3):** `users.face_metric_encrypted` encrypted with `FACE_KEK`. Returned strictly over TLS with JWT + `X-Session-Token` binding (`Cache-Control: no-store`).
6. **BYOK AI Keys & Secrets:** Encrypted with `AI_KEY_KEK` / `WEBHOOK_KEK` / `BACKUP_KEK`. Plaintext keys, DEKs, KEKs, session tokens, and face metrics are never logged or returned after creation.
7. **Deep Links:** `HMAC-SHA256(tenant_id|exam_id|student_hint|exp, LMS_SECRET)` with 5-minute TTL and constant-time comparison.
8. **RBAC:** Teacher endpoints bind to authenticated owner and tenant; spoofed `created_by_user_id` returns `403`. `SCHOOL_ADMIN` cannot create `SCHOOL_ADMIN`/`SUPER_ADMIN` or `DINAS` exams.
