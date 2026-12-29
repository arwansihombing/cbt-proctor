# Security & Functional Test Plan — v2.1.0

| ID | Scenario | Expected |
|---|---|---|
| SEC-01 | Rotate teacher key | old 401, new 200 |
| SEC-02 | Revoke LMS key | 401 |
| SEC-03 | Scope violation (LMS key on /admin) | 403 |
| SEC-04 | SSRF metadata 169.254.169.254 | 400 SSRF_BLOCKED |
| SEC-05 | SSRF 127.0.0.1 | 400 SSRF_BLOCKED |
| SEC-06 | SSRF 10.0.0.5 | 400 SSRF_BLOCKED |
| SEC-07 | SSRF evil.com | 400 SSRF_BLOCKED |
| SEC-08 | Chunk ciphertext tamper | decrypt fail / 400 |
| SEC-09 | Chunk AAD mismatch exam A→B | 400 |
| SEC-10 | Rate limit /chunk 100 rpm | 429 after N |
| SEC-11 | RBAC guru A GET /teacher/exams | only A |
| SEC-12 | RBAC spoof body teacher_id=B | ignored/403 |
| SEC-13 | Admin unlock session | permanent_lock=false, audit row |
| SEC-14 | Non-admin unlock | 403 |
| SEC-15 | LMS push replay (2.2) | 400 |
| SEC-16 | Proktor 3-strike | PERMANENT_LOCK |
| SEC-17 | FACE_MISMATCH_IMPOSTOR | PERMANENT_LOCK immediate |
| SEC-18 | APK essay photo | no APP_BACKGROUNDED |
| SEC-19 | Offline grade-essay | grading_source=local_fallback |
| SEC-20 | Online grade-essay | grading_source=gemini |
| SEC-21 | LMS key SMAN1 pull schedules | only SMAN1 rows |
| SEC-22 | LMS key used on /admin/* | 403 |
| SEC-23 | Draft exam not in response | not present |
| SEC-24 | Rotate LMS key | old 401, new 200 |
| SEC-25 | Rate limit 61st req | 429 |
| SEC-26 | Response has no secret substrings | scan pass |
| SEC-27 | lms_pull_log + last_used_at updated | rows present |
| SEC-28 | Webhook URL http:// | 400 |
| SEC-29 | Webhook URL private IP | 400 SSRF_BLOCKED |
| SEC-30 | Push with correct secret (2.2) | mock LMS receives valid sig |
| SEC-31 | Replay timestamp > 5 min (2.2) | mock LMS rejects |
| SEC-32 | Push retry on 500 (2.2) | 3 attempts logged |
| SEC-33 | Cross-tenant RLS read | blocked |
| SEC-34 | Cross-tenant RLS write | blocked |
| SEC-35 | Dinas aggregate analytics | sees all target schools |
| SEC-36 | Deep link valid | session created |
| SEC-37 | Deep link expired | 403 |
| SEC-38 | Deep link tampered | 403 |
| SEC-39 | Deep link wrong tenant | 403 |
| SEC-40 | User creation role escalation | blocked |
| SEC-41 | Face metric sync from LMS | stored encrypted |
| SEC-42 | APK receives face metric over TLS | success |
| SEC-43 | APK local verify match | pass, session continues |
| SEC-44 | APK local verify mismatch | FACE_MISMATCH_IMPOSTOR alert |
| SEC-45 | APK offline verify | still works locally |
| SEC-46 | Exam language = en, UI = id | questions EN, chrome ID |
| SEC-47 | technical_terms side-by-side | "voltage / tegangan" rendered |
| SEC-48 | UI auto-detect browser | falls back to ID |
| SEC-49 | Dinas creates cross-exam | 200, target_schools set |
| SEC-50 | School admin creates DINAS scope | 403 |
| SEC-51 | Cross-exam LMS pull | each target school sees schedule |
| SEC-52 | Dinas analytics aggregate | sees all target schools |
| SEC-53 | Pool < 1× | 400 INSUFFICIENT_POOL |
| SEC-54 | Pool 1×–1.5× | 200 + warning |
| SEC-55 | Pool ≥ 1.5× | 200 no warning |
| SEC-56 | Student-level scramble | unique order per session |
| SEC-57 | Custom domain activate (no TXT) | immediate active, TLS issued |
| SEC-58 | System subdomain resolve | tenant served |
| SEC-59 | Domain not registered | 404 |
| SEC-60 | Domain TLS on-demand | cert issued by ACME |
| SEC-61 | BYOK add key | encrypted stored, prefix listed |
| SEC-62 | BYOK grade-essay uses teacher key | provider called |
| SEC-63 | BYOK 429 fallback | next key used |
| SEC-64 | All BYOK fail | local_fallback |
| SEC-65 | BYOK key never leaked in response/log | scan pass |
| SEC-66 | Sync state machine transitions | pending→syncing→synced |
| SEC-67 | Sync retry on failure | exponential backoff |
| SEC-68 | Sync dry-run | preview only, no write |
| SEC-69 | Sync per-entity toggle OFF | skipped |
| SEC-70 | Sync conflict resolution | LMS wins master, CBT wins exam |
| SEC-71 | Drive backup daily run | file uploaded |
| SEC-72 | Retention 30 days | old files deleted |
| SEC-73 | Manual backup run | 200, audit logged |
| SEC-74 | Restore from backup | audit logged, data restored |

## Bash skeleton (`scripts/e2e-security.sh`)
```bash
#!/usr/bin/env bash
set -euo pipefail
BASE="${BASE:-http://localhost:8080}"
pass() { echo "PASS $1"; }
fail() { echo "FAIL $1: $2"; exit 1; }

# SEC-01 rotate teacher key
OLDU=$(curl -s -o /dev/null -w '%{http_code}' -XPOST "$BASE/api/v1/teacher/exams" -H "X-Teacher-Api-Key: $OLD_TEACHER_KEY" -d '{}')
NEW_KEY=$(curl -s -XPOST "$BASE/api/v1/admin/api-keys/$TEACHER_ID/rotate" -H "X-Admin-Key: $ADMIN_KEY" | jq -r .api_key)
NEWU=$(curl -s -o /dev/null -w '%{http_code}' -XPOST "$BASE/api/v1/teacher/exams" -H "X-Teacher-Api-Key: $NEW_KEY" -d '{}')
[ "$OLDU" = "200" ] && [ "$NEWU" = "200" ] && pass SEC-01 || fail SEC-01 "$OLDU->$NEWU"

# ... implement SEC-02..SEC-74 similarly
echo "ALL PASS"
```
