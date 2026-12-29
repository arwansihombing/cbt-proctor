# Sync Strategy — CBT ↔ LMS

## Per-entity table

| Entity | Direction | Mechanism | Frequency | Conflict resolution |
|---|---|---|---|---|
| Students | LMS → CBT | Webhook + polling 15 min | Realtime + fallback | LMS wins |
| Teachers | LMS → CBT | Webhook + polling 15 min | Realtime + fallback | LMS wins |
| Classes | LMS → CBT | Webhook + polling 15 min | Realtime + fallback | LMS wins |
| Subjects | LMS → CBT | Webhook + polling 15 min | Realtime + fallback | LMS wins |
| Question banks | LMS → CBT | Teacher pull on-demand | On-demand | Teacher decides |
| Schedules | CBT → LMS | LMS pull (`GET /api/v1/lms/schedules`) | On-demand / interval | CBT wins |
| Scores | CBT → LMS | Push webhook (2.2) | After exam | CBT wins |
| Face metrics | LMS → CBT | Included in student payload | On student sync | LMS wins |

## State machine
`pending → syncing → synced | conflict | failed`

## Idempotency
All sync payloads carry `X-Idempotency-Key: sha256(body)`. Receiver dedupes.

## Retry
Failed → exponential backoff (1s, 4s, 16s, 64s) max 4 attempts → status `failed`.

## Audit
Every sync logged to `sync_log(tenant_id, entity, direction, status, rows_affected, error, ts)`.

## Dry-run
`?dry_run=true` returns preview without writing.

## Per-entity toggle
`tenants.sync_settings JSONB { "students": true, "teachers": true, "question_banks": false }`.
