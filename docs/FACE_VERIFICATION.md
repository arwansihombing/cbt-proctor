# Face Verification — Sync + APK Local Verify

## Storage
- CBT DB: `users.face_metric_encrypted BYTEA` (AES-GCM, `FACE_KEK`).
- APK local: Android Keystore-wrapped encrypted storage.

## Sync flow
1. LMS student payload includes `face_metric` (base64, 512-dim ArcFace embedding).
2. CBT pulls from LMS (T17) → encrypts with `FACE_KEK` → stores.
3. On login / exam start, APK calls `GET /api/v1/exam/session/:session_id/face` (over TLS).
4. CBT returns encrypted face metric.
5. APK decrypts + stores locally in Keystore-protected storage.

## Local verification
- On exam start: capture camera frame → compute embedding → cosine similarity vs stored metric.
- Threshold: ≥ 0.6 = match (configurable).
- Periodic re-verify: every 5 min (configurable).
- If mismatch → emit `FACE_MISMATCH_IMPOSTOR` to server → `PERMANENT_LOCK` (existing rule).
- If offline → verification still works locally; alerts queued, sent on reconnect.

## Login flow (APK)
1. Student enters NISN + password.
2. Server validates → returns session + face metric.
3. APK captures selfie → local verify vs metric.
4. Match → enter exam. Mismatch → alert + lock.
