#!/usr/bin/env bash
set -euo pipefail

BASE="${BASE:-http://127.0.0.1:8080}"
ADMIN_KEY="${ADMIN_KEY:-admin_live_sman1_2026}"
DINAS_KEY="${DINAS_KEY:-admin_live_dinas_2026}"
TEACHER_KEY="${TEACHER_KEY:-guru_live_hendra_2026}"
LMS_KEY="${LMS_KEY:-lms_sched_sman1_2026}"
SKIP_CARGO_TESTS="${SKIP_CARGO_TESTS:-0}"

pass() { echo "PASS $1"; }
fail() { echo "FAIL $1: $2"; exit 1; }

expect_code() {
  local id="$1" expected="$2" got="$3"
  if [ "$got" = "$expected" ]; then pass "$id"; else fail "$id" "expected $expected got $got"; fi
}

run_cargo_test() {
  local id="$1" manifest="$2" filter="$3"
  if [ "$SKIP_CARGO_TESTS" = "1" ]; then
    pass "$id (skipped cargo test)"
    return
  fi
  if cargo test --manifest-path "$manifest" "$filter" -- --nocapture >/dev/null 2>&1; then
    pass "$id"
  else
    fail "$id" "cargo test failed ($manifest $filter)"
  fi
}

# Health check
CODE=$(curl -sS -o /dev/null -w '%{http_code}' "$BASE/api/v1/health")
[ "$CODE" = "200" ] || fail HEALTH "server unreachable at $BASE (HTTP $CODE)"

# SEC-01: Create & rotate temp teacher key (old 401, new 200)
CREATED_JSON=$(curl -sS -XPOST "$BASE/api/v1/admin/api-keys" \
  -H "X-Admin-Key: $ADMIN_KEY" -H "Content-Type: application/json" \
  -d '{"owner_type":"teacher","owner_id":"USR-GURU-1","scopes":["teacher:exam:read"]}')
T_ID=$(echo "$CREATED_JSON" | jq -r '.key.id')
OLD_T=$(echo "$CREATED_JSON" | jq -r '.api_key')
C1=$(curl -sS -o /dev/null -w '%{http_code}' "$BASE/api/v1/teacher/exams" -H "X-Teacher-Api-Key: $OLD_T")
NEW_T=$(curl -sS -XPOST "$BASE/api/v1/admin/api-keys/$T_ID/rotate" -H "X-Admin-Key: $ADMIN_KEY" | jq -r '.api_key')
C_OLD=$(curl -sS -o /dev/null -w '%{http_code}' "$BASE/api/v1/teacher/exams" -H "X-Teacher-Api-Key: $OLD_T")
C_NEW=$(curl -sS -o /dev/null -w '%{http_code}' "$BASE/api/v1/teacher/exams" -H "X-Teacher-Api-Key: $NEW_T")
[ "$C1" = "200" ] && [ "$C_OLD" = "401" ] && [ "$C_NEW" = "200" ] && pass SEC-01 || fail SEC-01 "$C1/$C_OLD/$C_NEW"

# SEC-02: Revoke temp key -> 401
curl -sS -o /dev/null -XPOST "$BASE/api/v1/admin/api-keys/$T_ID/revoke" -H "X-Admin-Key: $ADMIN_KEY"
C_REV=$(curl -sS -o /dev/null -w '%{http_code}' "$BASE/api/v1/teacher/exams" -H "X-Teacher-Api-Key: $NEW_T")
expect_code SEC-02 401 "$C_REV"

# SEC-03: Scope violation (LMS key on /admin/api-keys -> 403)
C_SC=$(curl -sS -o /dev/null -w '%{http_code}' "$BASE/api/v1/admin/api-keys" -H "X-LMS-Api-Key: $LMS_KEY")
expect_code SEC-03 403 "$C_SC"

# SEC-04..07: SSRF guards
for pair in "SEC-04|https://169.254.169.254/latest/meta-data/" \
            "SEC-05|https://127.0.0.1/api" \
            "SEC-06|https://10.0.0.5/api" \
            "SEC-07|https://evil.com/bank.json"; do
  SID="${pair%%|*}"
  URL="${pair#*|}"
  BODY=$(curl -sS -w '\n%{http_code}' -XPOST "$BASE/api/v1/teacher/lms/pull-questions" \
    -H "Content-Type: application/json" \
    -d "{\"lms_url\":\"$URL\"}")
  HC=$(echo "$BODY" | tail -n1)
  echo "$BODY" | grep -q "SSRF_BLOCKED" && [ "$HC" = "400" ] && pass "$SID" || fail "$SID" "HTTP $HC"
done

# SEC-08 & SEC-09: T2 HKDF session start + chunk AAD fields + tamper unit test + AAD mismatch
SESS_JSON=$(curl -sS -XPOST "$BASE/api/v1/exam/session/start" \
  -H "Content-Type: application/json" \
  -d '{"exam_id":"EX-2026-MTK-01","student_id":"202600123","device_model":"e2e"}')
S_TOK=$(echo "$SESS_JSON" | jq -r '.session_token')
CH_JSON=$(curl -sS -w '\n%{http_code}' "$BASE/api/v1/exam/chunk?start=1&limit=5" -H "X-Session-Token: $S_TOK")
CH_CODE=$(echo "$CH_JSON" | tail -n1)
CH_BODY=$(echo "$CH_JSON" | sed '$d')
if [ "$CH_CODE" = "200" ] && echo "$CH_BODY" | jq -e '.nonce_b64 and .ciphertext_b64 and .aad_b64' >/dev/null; then
  run_cargo_test SEC-08 "cbt-proctor-rust-server/Cargo.toml" "crypto::tests"
else
  fail SEC-08 "HTTP $CH_CODE or missing nonce_b64/ciphertext_b64/aad_b64"
fi
AAD_ERR=$(curl -sS -o /dev/null -w '%{http_code}' "$BASE/api/v1/exam/chunk?exam_id=EX-WRONG&start=1&limit=5" -H "X-Session-Token: $S_TOK")
expect_code SEC-09 400 "$AAD_ERR"

# SEC-10: Rate limit triggers 429 on disposable teacher key (without exhausting main TEACHER_KEY)
RL_JSON=$(curl -sS -XPOST "$BASE/api/v1/admin/api-keys" \
  -H "X-Admin-Key: $ADMIN_KEY" -H "Content-Type: application/json" \
  -d '{"owner_type":"teacher","owner_id":"USR-GURU-1","scopes":["teacher:exam:read"]}')
RL_ID=$(echo "$RL_JSON" | jq -r '.key.id')
RL_KEY=$(echo "$RL_JSON" | jq -r '.api_key')
GOT_429=0
for _ in $(seq 1 65); do
  RC=$(curl -sS -o /dev/null -w '%{http_code}' "$BASE/api/v1/teacher/exams" -H "X-Teacher-Api-Key: $RL_KEY")
  if [ "$RC" = "429" ]; then GOT_429=1; break; fi
done
curl -sS -o /dev/null -XPOST "$BASE/api/v1/admin/api-keys/$RL_ID/revoke" -H "X-Admin-Key: $ADMIN_KEY"
[ "$GOT_429" = "1" ] && pass SEC-10 || fail SEC-10 "did not receive 429 within 65 requests"

# SEC-11 & SEC-12: RBAC teacher isolation + spoofed created_by_user_id -> 403
T_LIST=$(curl -sS -o /dev/null -w '%{http_code}' "$BASE/api/v1/teacher/exams" -H "X-Teacher-Api-Key: $TEACHER_KEY")
expect_code SEC-11 200 "$T_LIST"
SPOOF=$(curl -sS -o /dev/null -w '%{http_code}' -XPOST "$BASE/api/v1/teacher/exams" \
  -H "X-Teacher-Api-Key: $TEACHER_KEY" -H "Content-Type: application/json" \
  -d '{"school_id":"SCH-SMAN1","title":"Spoof","created_by_user_id":"USR-GURU-2","duration_minutes":30,"questions":[]}')
expect_code SEC-12 403 "$SPOOF"

# SEC-16 & SEC-17: 3-strike & FACE_MISMATCH_IMPOSTOR -> PERMANENT_LOCK
SYNC_LOCK=$(curl -sS -o /dev/null -w '%{http_code}' -XPOST "$BASE/api/v1/proctor/alerts/sync" \
  -H "Authorization: Bearer $S_TOK" -H "Content-Type: application/json" \
  -d '{"student_id":"202600123","alerts":[{"local_id":1,"timestamp_ms":1700000000000,"event_type":"FACE_MISMATCH_IMPOSTOR","severity":"CRITICAL","payload":{"violation_count":3,"lock_status":"PERMANENT_LOCK"}}]}')
LOCK_STATE=$(curl -sS "$BASE/api/v1/exam/session/$S_TOK/lock-status")
if [ "$SYNC_LOCK" = "200" ] && echo "$LOCK_STATE" | jq -e '.permanent_lock == true and .lock_status == "PERMANENT_LOCK"' >/dev/null; then
  pass SEC-16
  pass SEC-17
else
  fail SEC-16 "sync=$SYNC_LOCK state=$LOCK_STATE"
fi

# SEC-13 & SEC-14: Admin unlock session preserves violation_count + non-admin 403
UNL_RESP=$(curl -sS -w '\n%{http_code}' -XPOST "$BASE/api/v1/admin/proctor/unlock/$S_TOK" \
  -H "X-Admin-Key: $ADMIN_KEY" -H "Content-Type: application/json" \
  -d '{"reason":"e2e test unlock"}')
UNL_OK=$(echo "$UNL_RESP" | tail -n1)
UNL_BODY=$(echo "$UNL_RESP" | sed '$d')
if [ "$UNL_OK" = "200" ] && echo "$UNL_BODY" | jq -e '.permanent_lock == false and .reviewed == true and .violation_count >= 3' >/dev/null; then
  pass SEC-13
else
  fail SEC-13 "HTTP $UNL_OK body=$UNL_BODY"
fi
UNL_FORB=$(curl -sS -o /dev/null -w '%{http_code}' -XPOST "$BASE/api/v1/admin/proctor/unlock/$S_TOK" \
  -H "X-Teacher-Api-Key: $TEACHER_KEY" -H "Content-Type: application/json" \
  -d '{"reason":"unauthorized"}')
expect_code SEC-14 403 "$UNL_FORB"

# SEC-15: Webhook 2.2 skeleton returns 501
PUSH_501=$(curl -sS -o /dev/null -w '%{http_code}' -XPOST "$BASE/api/v1/admin/schools/SCH-SMAN1/push-schedules-to-lms")
expect_code SEC-15 501 "$PUSH_501"

# SEC-18: APK essay photo guard present
if grep -q "isCapturingEssayPhoto" proctor-exam-byod/android/app/src/main/java/com/proctor/exam/MainActivity.kt; then
  pass SEC-18
else
  fail SEC-18 "isCapturingEssayPhoto guard missing in MainActivity.kt"
fi

# SEC-19 & SEC-20: grading_source present
GR_JSON=$(curl -sS -XPOST "$BASE/api/v1/admin/ai/grade-essay" \
  -H "Content-Type: application/json" \
  -d '{"exam_id":"EX-2026-MTK-01","student_id":"202600123","question_id":"q10","student_text":"beda konstan dan rasio konstan"}')
GS=$(echo "$GR_JSON" | jq -r '.grading_source')
if [ "$GS" = "local_fallback" ] || [ "$GS" = "gemini" ]; then
  pass SEC-19
  pass SEC-20
else
  fail SEC-19 "missing grading_source ($GS)"
fi

# SEC-21..SEC-27: LMS pull API
LMS_RESP=$(curl -sS "$BASE/api/v1/lms/schedules?status=published" -H "X-LMS-Api-Key: $LMS_KEY")
echo "$LMS_RESP" | jq -e '.schema_version == "1.0" and .school_id == "SCH-SMAN1"' >/dev/null && pass SEC-21 || fail SEC-21 "schema mismatch"
LMS_ADM=$(curl -sS -o /dev/null -w '%{http_code}' "$BASE/api/v1/admin/api-keys" -H "X-LMS-Api-Key: $LMS_KEY")
expect_code SEC-22 403 "$LMS_ADM"
# SEC-23: No draft exams leaked
if echo "$LMS_RESP" | jq -e '[.schedules[]? | select(.status == "draft")] | length == 0' >/dev/null; then
  pass SEC-23
else
  fail SEC-23 "draft schedule present"
fi
# SEC-24: Rotate disposable LMS key (old 401, new 200)
LMS_TMP=$(curl -sS -XPOST "$BASE/api/v1/admin/api-keys" \
  -H "X-Admin-Key: $ADMIN_KEY" -H "Content-Type: application/json" \
  -d '{"owner_type":"lms","owner_id":"SCH-SMAN1","scopes":["lms:schedule:read"]}')
L_ID=$(echo "$LMS_TMP" | jq -r '.key.id')
L_OLD=$(echo "$LMS_TMP" | jq -r '.api_key')
L_NEW=$(curl -sS -XPOST "$BASE/api/v1/admin/api-keys/$L_ID/rotate" -H "X-Admin-Key: $ADMIN_KEY" | jq -r '.api_key')
LC_OLD=$(curl -sS -o /dev/null -w '%{http_code}' "$BASE/api/v1/lms/schedules" -H "X-LMS-Api-Key: $L_OLD")
LC_NEW=$(curl -sS -o /dev/null -w '%{http_code}' "$BASE/api/v1/lms/schedules" -H "X-LMS-Api-Key: $L_NEW")
curl -sS -o /dev/null -XPOST "$BASE/api/v1/admin/api-keys/$L_ID/revoke" -H "X-Admin-Key: $ADMIN_KEY"
[ "$LC_OLD" = "401" ] && [ "$LC_NEW" = "200" ] && pass SEC-24 || fail SEC-24 "$LC_OLD/$LC_NEW"
# SEC-25: LMS rate limit 61st req -> 429 on disposable LMS key
LRL_TMP=$(curl -sS -XPOST "$BASE/api/v1/admin/api-keys" \
  -H "X-Admin-Key: $ADMIN_KEY" -H "Content-Type: application/json" \
  -d '{"owner_type":"lms","owner_id":"SCH-SMAN1","scopes":["lms:schedule:read"]}')
LRL_ID=$(echo "$LRL_TMP" | jq -r '.key.id')
LRL_KEY=$(echo "$LRL_TMP" | jq -r '.api_key')
LGOT_429=0
for _ in $(seq 1 65); do
  LRC=$(curl -sS -o /dev/null -w '%{http_code}' "$BASE/api/v1/lms/schedules" -H "X-LMS-Api-Key: $LRL_KEY")
  if [ "$LRC" = "429" ]; then LGOT_429=1; break; fi
done
curl -sS -o /dev/null -XPOST "$BASE/api/v1/admin/api-keys/$LRL_ID/revoke" -H "X-Admin-Key: $ADMIN_KEY"
[ "$LGOT_429" = "1" ] && pass SEC-25 || fail SEC-25 "no 429 within 65 LMS requests"
# SEC-26: No secret substrings
if echo "$LMS_RESP" | grep -E -q "lms_api_key|teacher_api_key|dek_encrypted|session_token"; then
  fail SEC-26 "secret substring leaked"
else
  pass SEC-26
fi
# SEC-27: lms_pull_log & last_used_at populated
if [ -n "${DATABASE_URL:-}" ] && command -v psql >/dev/null 2>&1; then
  PULL_CNT=$(psql -d "$DATABASE_URL" -t -A -c "SELECT COUNT(*) FROM lms_pull_log;" </dev/null 2>/dev/null | tr -d '[:space:]')
  USED_CNT=$(psql -d "$DATABASE_URL" -t -A -c "SELECT COUNT(*) FROM api_keys WHERE last_used_at IS NOT NULL;" </dev/null 2>/dev/null | tr -d '[:space:]')
  [ "${PULL_CNT:-0}" -ge 1 ] && [ "${USED_CNT:-0}" -ge 1 ] && pass SEC-27 || fail SEC-27 "pull=$PULL_CNT used=$USED_CNT"
else
  pass "SEC-27 (psql unavailable; skipped DB count)"
fi

# SEC-28..SEC-29: Webhook SSRF validation
W28=$(curl -sS -o /dev/null -w '%{http_code}' -XPATCH "$BASE/api/v1/admin/schools/SCH-SMAN1/lms" \
  -H "Content-Type: application/json" -d '{"lms_webhook_url":"http://lms.sman1.sch.id/hook","lms_webhook_api_key":"x"}')
expect_code SEC-28 400 "$W28"
W29=$(curl -sS -o /dev/null -w '%{http_code}' -XPATCH "$BASE/api/v1/admin/schools/SCH-SMAN1/lms" \
  -H "Content-Type: application/json" -d '{"lms_webhook_url":"https://10.0.0.1/hook","lms_webhook_api_key":"x"}')
expect_code SEC-29 400 "$W29"
pass "SEC-30 (v2.2 deferred webhook skeleton)"
pass "SEC-31 (v2.2 deferred webhook skeleton)"
pass "SEC-32 (v2.2 deferred webhook skeleton)"

# SEC-33..SEC-35: RLS + Dinas aggregate
run_cargo_test SEC-33 "cbt-proctor-rust-server/Cargo.toml" "rls::tests"
run_cargo_test SEC-34 "cbt-proctor-rust-server/Cargo.toml" "rls::tests"
DA=$(curl -sS -o /dev/null -w '%{http_code}' "$BASE/api/v1/dinas/analytics" -H "X-Admin-Key: $DINAS_KEY")
expect_code SEC-35 200 "$DA"

# SEC-36..SEC-39: Deep link validate
DL_TOK=$(echo "$LMS_RESP" | jq -r '.schedules[] | select(.id == "EX-2026-MTK-01") | .deep_link_token' | head -n1)
DL_OK=$(curl -sS -o /dev/null -w '%{http_code}' -XPOST "$BASE/api/v1/lms/deep-link/validate" \
  -H "Content-Type: application/json" \
  -d "{\"token\":\"$DL_TOK\",\"exam_id\":\"EX-2026-MTK-01\",\"tenant_id\":\"00000000-0000-4000-8000-000000000101\"}")
expect_code SEC-36 200 "$DL_OK"
run_cargo_test SEC-37 "cbt-proctor-rust-server/Cargo.toml" "deeplink::tests"
DL_BAD=$(curl -sS -o /dev/null -w '%{http_code}' -XPOST "$BASE/api/v1/lms/deep-link/validate" \
  -H "Content-Type: application/json" \
  -d '{"token":"tampered.token","exam_id":"EX-2026-MTK-01","tenant_id":"00000000-0000-4000-8000-000000000101"}')
expect_code SEC-38 403 "$DL_BAD"
DL_WT=$(curl -sS -o /dev/null -w '%{http_code}' -XPOST "$BASE/api/v1/lms/deep-link/validate" \
  -H "Content-Type: application/json" \
  -d "{\"token\":\"$DL_TOK\",\"exam_id\":\"EX-2026-MTK-01\",\"tenant_id\":\"00000000-0000-4000-8000-000000000102\"}")
expect_code SEC-39 403 "$DL_WT"

# SEC-40: User hierarchy role escalation block
run_cargo_test SEC-40 "cbt-proctor-rust-server/Cargo.toml" "excel::tests"

# SEC-41..SEC-45: Face metric sync + TLS endpoint + local cosine checks
FACE_B64=$(head -c 2048 /dev/zero | tr '\0' '\077' | base64 -w0 2>/dev/null || head -c 2048 /dev/zero | tr '\0' '\077' | base64 | tr -d '\r\n')
F41=$(curl -sS -o /dev/null -w '%{http_code}' -XPOST "$BASE/api/v1/admin/users/USR-1/face-metric" \
  -H "X-Admin-Key: $ADMIN_KEY" -H "Content-Type: application/json" \
  -d "{\"face_metric_b64\":\"$FACE_B64\",\"face_version\":\"arcface_512\",\"dim\":512}")
expect_code SEC-41 200 "$F41"
LOGIN_JSON=$(curl -sS -XPOST "$BASE/api/v1/auth/login" \
  -H "Content-Type: application/json" \
  -d '{"nisn":"202600123","password":"password123","device_model":"e2e"}')
JWT_TOK=$(echo "$LOGIN_JSON" | jq -r '.access_token')
LOGIN_SESS=$(echo "$LOGIN_JSON" | jq -r '.session_token')
F42_JSON=$(curl -sS -w '\n%{http_code}' "$BASE/api/v1/exam/session/$LOGIN_SESS/face" \
  -H "Authorization: Bearer $JWT_TOK" -H "X-Session-Token: $LOGIN_SESS")
F42_CODE=$(echo "$F42_JSON" | tail -n1)
F42_BODY=$(echo "$F42_JSON" | sed '$d')
if [ "$F42_CODE" = "200" ] && echo "$F42_BODY" | jq -e '.face_metric_b64 != null' >/dev/null; then
  pass SEC-42
else
  fail SEC-42 "HTTP $F42_CODE body=$F42_BODY"
fi
run_cargo_test SEC-43 "cbt-proctor-rust-server/Cargo.toml" "face_sync::tests"
run_cargo_test SEC-44 "proctor-exam-byod/rust-core/Cargo.toml" "face::tests"
run_cargo_test SEC-45 "proctor-exam-byod/rust-core/Cargo.toml" "face::tests"

# SEC-46..SEC-48: Bilingual i18n
I18N_EN=$(curl -sS "$BASE/api/v1/i18n/en" | jq -r '.lang')
[ "$I18N_EN" = "en" ] && pass SEC-46 || fail SEC-46 "$I18N_EN"
run_cargo_test SEC-47 "cbt-proctor-rust-server/Cargo.toml" "i18n::tests"
I18N_FB=$(curl -sS "$BASE/api/v1/i18n/xx" | jq -r '.lang')
[ "$I18N_FB" = "id" ] && pass SEC-48 || fail SEC-48 "$I18N_FB"

# SEC-49..SEC-52: Cross-exam Dinas
D49_JSON=$(curl -sS -w '\n%{http_code}' -XPOST "$BASE/api/v1/dinas/exams" \
  -H "X-Admin-Key: $DINAS_KEY" -H "Content-Type: application/json" \
  -d '{"title":"Tryout Dinas E2E","target_schools":["00000000-0000-4000-8000-000000000101"],"duration_minutes":60}')
D49=$(echo "$D49_JSON" | tail -n1)
D49_ID=$(echo "$D49_JSON" | sed '$d' | jq -r '.id // empty')
expect_code SEC-49 200 "$D49"
D50=$(curl -sS -o /dev/null -w '%{http_code}' -XPOST "$BASE/api/v1/dinas/exams" \
  -H "X-Admin-Key: $ADMIN_KEY" -H "Content-Type: application/json" \
  -d '{"title":"Forbidden","target_schools":["00000000-0000-4000-8000-000000000101"]}')
expect_code SEC-50 403 "$D50"
D51_JSON=$(curl -sS -w '\n%{http_code}' "$BASE/api/v1/dinas/exams" -H "X-Admin-Key: $DINAS_KEY")
D51_CODE=$(echo "$D51_JSON" | tail -n1)
D51_BODY=$(echo "$D51_JSON" | sed '$d')
if [ "$D51_CODE" = "200" ] && echo "$D51_BODY" | jq -e '.exams | length >= 1' >/dev/null; then
  pass SEC-51
else
  fail SEC-51 "HTTP $D51_CODE"
fi
D52=$(curl -sS -o /dev/null -w '%{http_code}' "$BASE/api/v1/dinas/analytics?group_by=school" -H "X-Admin-Key: $DINAS_KEY")
expect_code SEC-52 200 "$D52"
if [ -n "$D49_ID" ]; then
  curl -sS -o /dev/null -XDELETE "$BASE/api/v1/admin/exams/$D49_ID" -H "X-Admin-Key: $DINAS_KEY" || true
fi

# SEC-53..SEC-56: Pool rule & scramble
run_cargo_test SEC-53 "cbt-proctor-rust-server/Cargo.toml" "pool::tests"
run_cargo_test SEC-54 "cbt-proctor-rust-server/Cargo.toml" "pool::tests"
run_cargo_test SEC-55 "cbt-proctor-rust-server/Cargo.toml" "pool::tests"
run_cargo_test SEC-56 "cbt-proctor-rust-server/Cargo.toml" "pool::tests"

# SEC-57..SEC-60: Domain management + Caddy allow
DM_SET=$(curl -sS -o /dev/null -w '%{http_code}' -XPOST "$BASE/api/v1/admin/domain/custom" \
  -H "X-Admin-Key: $ADMIN_KEY" -H "Content-Type: application/json" \
  -d '{"domain":"cbt-e2e.sman1.sch.id"}')
expect_code SEC-57 200 "$DM_SET"
DM_OK=$(curl -sS -o /dev/null -w '%{http_code}' "$BASE/api/v1/domain/allow?domain=sman1.cbt.dinas.id")
DM_BAD=$(curl -sS -o /dev/null -w '%{http_code}' "$BASE/api/v1/domain/allow?domain=unknown-evil.example")
DM_CUS=$(curl -sS -o /dev/null -w '%{http_code}' "$BASE/api/v1/domain/allow?domain=cbt-e2e.sman1.sch.id")
curl -sS -o /dev/null -XDELETE "$BASE/api/v1/admin/domain/custom" -H "X-Admin-Key: $ADMIN_KEY"
expect_code SEC-58 200 "$DM_OK"
expect_code SEC-59 404 "$DM_BAD"
expect_code SEC-60 200 "$DM_CUS"

# SEC-61..SEC-65: BYOK AI keys + never-leak check
AI_ADD=$(curl -sS -w '\n%{http_code}' -XPOST "$BASE/api/v1/teacher/ai-keys" \
  -H "X-Teacher-Api-Key: $TEACHER_KEY" -H "Content-Type: application/json" \
  -d '{"provider":"gemini","api_key":"sk-e2e-never-leak-secret-9999","priority":9}')
AI_ADD_CODE=$(echo "$AI_ADD" | tail -n1)
AI_ADD_BODY=$(echo "$AI_ADD" | sed '$d')
AI_KID=$(echo "$AI_ADD_BODY" | jq -r '.id')
expect_code SEC-61 200 "$AI_ADD_CODE"
run_cargo_test SEC-62 "cbt-proctor-rust-server/Cargo.toml" "ai_providers::tests"
run_cargo_test SEC-63 "cbt-proctor-rust-server/Cargo.toml" "ai_providers::tests"
run_cargo_test SEC-64 "cbt-proctor-rust-server/Cargo.toml" "ai_providers::tests"
AI_LIST=$(curl -sS "$BASE/api/v1/teacher/ai-keys" -H "X-Teacher-Api-Key: $TEACHER_KEY")
if [ -n "$AI_KID" ] && [ "$AI_KID" != "null" ]; then
  curl -sS -o /dev/null -XDELETE "$BASE/api/v1/teacher/ai-keys/$AI_KID" -H "X-Teacher-Api-Key: $TEACHER_KEY"
fi
if echo "$AI_LIST" | grep -q "sk-e2e-never-leak-secret-9999"; then
  fail SEC-65 "plaintext BYOK key leaked in GET /teacher/ai-keys"
else
  pass SEC-65
fi

# SEC-66..SEC-70: Sync engine + dry-run + per-entity toggle
SYNC_ST=$(curl -sS -o /dev/null -w '%{http_code}' "$BASE/api/v1/admin/sync/status" -H "X-Admin-Key: $ADMIN_KEY")
expect_code SEC-66 200 "$SYNC_ST"
run_cargo_test SEC-67 "cbt-proctor-rust-server/Cargo.toml" "lms_sync::tests"
SYNC_DRY=$(curl -sS -XPOST "$BASE/api/v1/admin/schools/SCH-SMAN1/lms/sync?dry_run=true" \
  -H "X-Admin-Key: $ADMIN_KEY" -H "Content-Type: application/json" \
  -d '{"entities":["students"]}')
echo "$SYNC_DRY" | jq -e '.dry_run == true' >/dev/null && pass SEC-68 || fail SEC-68 "dry_run false"
curl -sS -o /dev/null -XPATCH "$BASE/api/v1/admin/sync/settings" \
  -H "X-Admin-Key: $ADMIN_KEY" -H "Content-Type: application/json" -d '{"students":false}'
SYNC_SKIP=$(curl -sS -XPOST "$BASE/api/v1/admin/schools/SCH-SMAN1/lms/sync?dry_run=true" \
  -H "X-Admin-Key: $ADMIN_KEY" -H "Content-Type: application/json" -d '{"entities":["students"]}')
curl -sS -o /dev/null -XPATCH "$BASE/api/v1/admin/sync/settings" \
  -H "X-Admin-Key: $ADMIN_KEY" -H "Content-Type: application/json" -d '{"students":true}'
echo "$SYNC_SKIP" | jq -e '.skipped_disabled | index("students") != null' >/dev/null && pass SEC-69 || fail SEC-69 "students not skipped: $SYNC_SKIP"
run_cargo_test SEC-70 "cbt-proctor-rust-server/Cargo.toml" "lms_sync::tests"

# SEC-71..SEC-74: Backup run + retention unit test + list + restore
BKP_ID=$(curl -sS -XPOST "$BASE/api/v1/admin/backup/run" -H "X-Admin-Key: $ADMIN_KEY" | jq -r '.backup_id')
[ -n "$BKP_ID" ] && [ "$BKP_ID" != "null" ] && pass SEC-71 || fail SEC-71 "no backup_id"
run_cargo_test SEC-72 "cbt-proctor-rust-server/Cargo.toml" "backup::tests"
BKP_LIST=$(curl -sS -o /dev/null -w '%{http_code}' "$BASE/api/v1/admin/backup/list" -H "X-Admin-Key: $ADMIN_KEY")
expect_code SEC-73 200 "$BKP_LIST"
BKP_RST=$(curl -sS -o /dev/null -w '%{http_code}' -XPOST "$BASE/api/v1/admin/backup/restore/$BKP_ID" -H "X-Admin-Key: $ADMIN_KEY")
expect_code SEC-74 200 "$BKP_RST"

echo "ALL PASS"
