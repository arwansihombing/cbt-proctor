# LMS Webhook Contract (v2.2 — reference)

## Receiver (LMS side) must:
1. Verify `X-CBT-Signature: hex(HMAC-SHA256(secret, timestamp + "." + body))`.
2. Reject if `|now - X-CBT-Timestamp| > 300s` (anti-replay).
3. Dedupe by `X-CBT-Idempotency-Key` (sha256 of body).
4. Return 200 within 5s.

## Events
- `schedules.pushed` — body: `{schema_version, school_id, schedules[]}`
- `scores.pushed` (v2.2) — body: `{schema_version, exam_id, scores[]}`
