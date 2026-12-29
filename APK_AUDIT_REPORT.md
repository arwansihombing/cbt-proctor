# APK Audit Report (`T-APK-AUDIT`) — CBT Proctor Suite v2.1.0

**Date:** 2026-12-29  
**Target Project:** [`proctor-exam-byod/`](file:///C:/Users/Administrator/.gemini/antigravity/scratch/proctor-exam-byod)  
**Scope:** Audit existing Android APK (Kotlin Shell + Rust JNI `libproctor_core.so`) against v2.1.0 requirements before any APK modification or rebuild.  
**Build Status:** No APK code was edited and **no rebuild was performed**, per T-APK-AUDIT rules.

---

## 1. Executive Summary & Current APK Baseline

The existing APK compiles cleanly (`versionCode = 1`, `versionName = "1.0.0"`, debug APK ~20.73 MB) with zero warnings and passes all **17/17** Rust unit tests in `proctor-exam-byod/rust-core`. However, it was built for **v1.0.0 / v2.0 single-school API-key & Link Mode** and lacks key **v2.1.0** capabilities: multi-tenant branding, DINAS cross-exam metadata, bilingual UI/exam support, deep links/App Links, password-based login, Android Keystore wrapping of face metrics, periodic 5-minute offline face re-verification, remote admin unlock (T5), student-level scrambling (T21), and per-exam DEK+AAD chunk encryption (T2).

| Component | Current Version / Spec | Evidence |
|---|---|---|
| Package / App ID | `com.proctor.exam` | `android/app/build.gradle.kts:7-11` |
| Android SDK | `minSdk = 24`, `compileSdk = 35`, `targetSdk = 35`, Java 17 | `android/app/build.gradle.kts:8-47` |
| ABIs | `arm64-v8a`, `armeabi-v7a` (`useLegacyPackaging = true`) | `android/app/build.gradle.kts:17-54` |
| Gradle / Kotlin | `AGP 8.7.3`, `Kotlin 2.0.21`, `Gradle 8.11.1` | `android/build.gradle.kts`, `gradle-wrapper.properties` |
| Core Android Deps | `core-ktx:1.15.0`, `appcompat:1.7.0`, `material:1.12.0`, `lifecycle-runtime-ktx:2.8.7`, `kotlinx-coroutines-android:1.9.0` | `android/app/build.gradle.kts:59-63` |
| Camera / ML | `CameraX 1.4.0` (`core`, `camera2`, `lifecycle`), `com.google.mlkit:face-detection:16.1.7` | `android/app/build.gradle.kts:66-72` |
| Unit Tests | **0 Kotlin unit tests** (no `junit` dep); **17/17 Rust tests passing** | `android/app/build.gradle.kts` |
| Rust Core (`libproctor_core.so`) | `proctor_core 0.1.0` (`edition = 2021`, `opt-level = "z"`, `lto = true`, `panic = "abort"`) | `rust-core/Cargo.toml:1-26` |
| Rust Crates | `jni 0.21`, `rusqlite 0.32 (bundled)`, `serde 1`, `serde_json 1`, `strsim 0.11`, `once_cell 1`, `aes-gcm 0.10`, `sha2 0.10`, `base64 0.22` | `rust-core/Cargo.toml:10-19` |
| JNI Surface | **22 `external fun`** in `ProctorBridge.kt` matched 1:1 to **22 `Java_com_proctor_exam_ProctorBridge_*`** exports in `rust-core/src/lib.rs` | Verified via static match |
| Security / Keystore | **None** (no `AndroidKeyStore` wrapper, no `security-crypto`, no TFLite) | `android/app/build.gradle.kts`, `rust-core/src/db.rs` |
| Networking | Zero-dependency `HttpURLConnection` (`CONNECT_TIMEOUT_MS = 10_000`, `READ_TIMEOUT_MS = 15_000`), `usesCleartextTraffic="false"` | `NetworkSyncClient.kt:55-97`, `AndroidManifest.xml:20` |
| Local DB | SQLite (`proctor_logs` 500-row cap, `kv_store`, `exam_cache`, `exam_chunks`, `exam_answers`) | `rust-core/src/db.rs:60-100` |

---

## 2. Requirement × Current Status × Recommendation

Status values: `supported` | `partial` | `missing` | `needs-rebuild`  
Recommendation values: `keep` | `update` | `rebuild`

### A. T-APK-AUDIT Core Requirements (13 Items)

| # | Requirement | Status | Recommendation | Current Code Evidence & Gap |
|---|---|---|---|---|
| 1 | **Multi-tenant branding** (logo, primary color from tenant) | `missing` | `update` | Static `colors.xml` / `themes.xml` and hardcoded `app_name = "Ujian Aman BYOD"` (`strings.xml:2`). No tenant branding fetch/cache (`logo_url`, `logo_dark_url`, `primary_color`, `dinas_logo_url`) or dynamic `colorPrimary` / header logo rendering. |
| 2 | **Cross-exam Dinas** (`target_schools` filtering) | `missing` | `update` | `ExamManifest` in `NetworkSyncClient.kt:187-195` only carries `examId`, `title`, `subject`, `durationMinutes`, `totalQuestions`, `chunkSize`, `questionStubs`. No `scope` (`SCHOOL`/`DINAS`), `target_schools`, or `tenant_id` field/filter. |
| 3 | **Bilingual UI** (ID/EN switcher, i18n strings) | `missing` | `rebuild` | `strings.xml` has only 2 entries (`app_name`, `confession_phrase`); no `values-en/`. Indonesian strings are hardcoded in `activity_main.xml`, Kotlin UI/toasts, `ProctorDecision`/`UnlockDecision` messages (`proctor.rs`), and `SpeechRecognizer` (`id-ID`). No `GET /api/v1/i18n/:lang` sync or UI switcher. |
| 4 | **Bilingual exam content** (monolingual per exam; `technical_terms` side-by-side) | `missing` | `rebuild` | `ExamQuestion` (`rust-core/src/exam.rs:26-43`) has no `language` (`id`/`en`) or `technical_terms: Vec<{term_en, term_id}>`. `ExamManifest` has no `language` field. Question renderer does not display side-by-side technical terms (e.g. `voltage / tegangan`). |
| 5 | **Deep link** (`cbt://exam/<id>?t=<token>` or universal link) | `missing` | `update` | `AndroidManifest.xml:22-34` defines only `ACTION_MAIN` / `CATEGORY_LAUNCHER`. No `<intent-filter>` for `cbt://exam/<id>`, no `onNewIntent()` token parsing, and no `POST /api/v1/lms/deep-link/validate` handling. |
| 6 | **Face verification local** (offline-capable, no round-trip during exam) | `partial` | `rebuild` | Offline cosine similarity works (`face.rs:16-71`, `DEFAULT_SIMILARITY_THRESHOLD = 0.72` vs v2.1.0 spec `≥ 0.60`), and `extract_y_plane_descriptor` (`face.rs:82-120`) produces a **128-dim Y-plane intensity+gradient descriptor** (not 512-dim ArcFace). Gaps: (a) `local_face_key` is stored as **plaintext JSON** in `kv_store` (`db.rs:8,83-87`), not Android Keystore-wrapped; (b) **no periodic 5-min re-verification timer** during the exam; (c) mismatch/threshold alignment needed (0.72 vs 0.60). |
| 7 | **Face metric receiving from server (T18)** | `partial` | `rebuild` | Currently `POST /api/v1/proctor/verify-face` (`NetworkSyncClient.kt:122-140`) returns `local_face_key` as plaintext float array in JSON. Missing `GET /api/v1/exam/session/:session_id/face` (T18), encrypted-payload handling, and Android Keystore wrap on save. |
| 8 | **Chunk lazy-loading 5-soal** (existing) | `needs-rebuild` | `rebuild` | Lazy 5-question chunking exists (`exam_chunks` table in `db.rs:94-100`, `fetchEncryptedChunk` in `NetworkSyncClient.kt:200-245`), **but T2 breaks the wire protocol**: currently sends `X-School-Api-Key` (not `X-Session-Token` + `X-Api-Key`), derives AES key from `SHA-256(api_key + ":" + salt)` (`exam.rs:63-69`), uses **no AAD** (`{exam_id}:{chunk_index}:{session_id}`), and has no "clear cached chunk + refetch once" retry on decrypt failure. |
| 9 | **OCR essay** (existing) | `partial` | `update` | `ocrEssayPhoto` (`NetworkSyncClient.kt:247-285`) and `isCapturingEssayPhoto` camera-guard in `MainActivity.kt` exist and work. Gaps: missing T1 auth headers (`X-Api-Key` / `X-Session-Token`), `exam_answers` table lacks `answer_image_b64` / `ocr_text` columns for robust offline persistence, and error messages are hardcoded Indonesian. |
| 10 | **3-strike proctor** (existing) | `partial` | `rebuild` | `ProctorStateMachine` in `proctor.rs:50-75` enforces `no_face_ms=3000`, `multi_face_ms=1500`, `head_turn_deg=25.0`, `head_turn_ms=2500`, `lens_covered_ms=2000`, `audio_speech_ms=2000`, `max_biometric_unlocks=2`, `normal_interval_ms=650`, `elevated_interval_ms=220`, and immediate `PermanentLock` on `FACE_MISMATCH_IMPOSTOR`. **Gap for T5:** no remote admin unlock listener (polling/SSE) to clear `PermanentLock` within 2s while **preserving `violation_count`**, and alert strings are hardcoded Indonesian. |
| 11 | **Student-level scrambling** (question + option order per session) | `missing` | `update` | `ExamManifest` and `NativeExamController` render questions and options in server order only. No `question_order` or `option_order` map consumption/persistence per session (T21). |
| 12 | **Login flow: NISN + password + face verify** | `missing` | `rebuild` | Current login UI accepts API Key or Exam URL + Student ID (`student_id`) and triggers server-side JPEG face verification (`verifyInitialFace`). No password input, no NISN/NIP auth endpoint returning `{session_token, tenant_branding, face_metric}`, and no `must_change_password` handling. |
| 13 | **System subdomain + custom domain resolution** (App Links / universal links) | `missing` | `update` | No `android:autoVerify="true"` App Links `<intent-filter>` for `*.cbt.dinas.id` or custom tenant domains, and no dynamic base-URL binding from deep link / tenant resolver. |

### B. Cross-Cutting v2.1.0 Server-Side Impacts on APK

| Task | Impact on APK | Status | Recommendation |
|---|---|---|---|
| **T1 — API key lifecycle** | Replace `X-School-Api-Key` header (`NetworkSyncClient.kt:170,213,294`) with `X-Api-Key` + handle `401`/`429` cleanly. | `needs-rebuild` | `rebuild` |
| **T2 — Chunk DEK + AAD** | Update `exam.rs` decryption to take per-exam DEK + `aad = "{exam_id}:{chunk_index}:{session_id}"`; handle `invalidate_client_cache` and single-retry refetch. | `needs-rebuild` | `rebuild` |
| **T5 — Remote Admin Unlock** | Add lightweight background check/SSE while in `PERMANENT_LOCK` overlay to dismiss within ≤ 2s on admin unlock without resetting `violation_count`. | `missing` | `rebuild` |

---

## 3. Dependency, Kotlin, Gradle & JNI Export Updates Needed

### Gradle (`android/app/build.gradle.kts`)
- **Add:** `testImplementation("junit:junit:4.13.2")` — required so `./gradlew :app:testDebugUnitTest :app:assembleDebug` (from `docs/CI_REFERENCE.md`) executes real Kotlin unit tests.
- **Avoid alpha `androidx.security:security-crypto`:** Implement a small zero-dependency `KeystoreCipher.kt` wrapper directly on `android.security.keystore.KeyGenParameterSpec` (`AES/GCM/NoPadding`, hardware-backed where available) to wrap `local_face_key` and session tokens with zero extra APK bloat on 2GB RAM devices.
- **Optional (pending Blocker #1 decision):** `implementation("org.tensorflow:tensorflow-lite:2.16.1")` (+ bundled MobileFaceNet/ArcFace quantized `.tflite` model ~2–4 MB) if upgrading on-device embedding from 128-dim Y-plane descriptor to 512-dim ArcFace.
- **Keep:** `CameraX 1.4.0`, `mlkit:face-detection:16.1.7`, `core-ktx:1.15.0`, `appcompat:1.7.0`, `material:1.12.0`, `lifecycle-runtime-ktx:2.8.7`, `kotlinx-coroutines-android:1.9.0`.

### Rust Core (`rust-core/Cargo.toml`)
- **No new heavy crates needed:** `aes-gcm 0.10` already supports `Payload { msg, aad }` for T2 AAD chunk encryption/decryption; `sha2 0.10`, `base64 0.22`, `rusqlite 0.32 (bundled)`, `strsim 0.11`, `serde_json 1` remain sufficient.
- **Code updates planned:** `src/exam.rs` (DEK+AAD decryptor, `language`, `technical_terms`, `scope`, `target_schools`), `src/db.rs` (schema migration for `answer_image_b64`/`ocr_text`, `question_order`/`option_order`, encrypted `local_face_key` blob), `src/proctor.rs` (i18n error/event codes instead of hardcoded Indonesian prose, `apply_remote_unlock` preserving `violation_count`), `src/face.rs` (configurable threshold defaulting to `0.60` when ArcFace embeddings are present, keep `0.72` option for 128-dim Y-plane).

### JNI Exports (`ProctorBridge.kt` ↔ `rust-core/src/lib.rs`)
- **Keep all 22 existing JNI exports** unchanged for backwards compatibility.
- **Plan 4–5 new JNI exports** (only after approval):
  1. `nativeStoreEncryptedChunkV2(examId, chunkIndex, ciphertextB64, nonceB64, aadB64, dekB64): Boolean`
  2. `nativeClearExamChunkCache(examId): Boolean`
  3. `nativeVerifyPeriodicFace(candidateEmbeddingJson, threshold): String` (returns JSON verdict + emits `FACE_MISMATCH_IMPOSTOR` into rolling log on mismatch)
  4. `nativeApplyRemoteAdminUnlock(reason, actorId): String` (clears `PERMANENT_LOCK` while **keeping `violation_count`**, logs event)
  5. `nativeSetFaceKeyEncrypted(wrappedBlobB64): Boolean` (or store Android Keystore-wrapped bytes/ciphertext via existing `kv_store` + decrypt in Kotlin before passing ephemeral key to Rust — preferred so raw key never persists on disk)

---

## 4. Pending Changes to APK (Deferred Until Report Approval)

Do **not** apply any of these until this audit is approved:

- **T1:** Migrate `X-School-Api-Key` → `X-Api-Key` in `NetworkSyncClient.kt`; add `401` / `429` (rate limit) handling and auth header propagation to `ocrEssayPhoto`.
- **T2:** Update `ExamChunk` wire format to send `X-Session-Token`, verify AAD `{exam_id}:{chunk_index}:{session_id}`, support `dek_b64`, clear local chunk cache and refetch once on decrypt failure.
- **T5:** Add `PERMANENT_LOCK` remote unlock watcher (polling every ~1.5s or SSE only while locked) calling `nativeApplyRemoteAdminUnlock` and dismissing the overlay within 2s while preserving `violation_count`.
- **T18:** Add `fetchSessionFaceMetric()` (`GET /api/v1/exam/session/:session_id/face`), Android Keystore wrapper for `local_face_key`, and a 5-minute periodic offline face re-verification worker (reusing `CameraProctorController`'s existing YUV pipeline; zero second camera).
- **T19:** Extract all UI strings to `values/strings.xml` + `values-en/strings.xml`; add UI language switcher + `GET /api/v1/i18n/:lang` cache; render `questions.language` independently from UI locale; display `technical_terms` (`term_en / term_id`) side-by-side; switch `SpeechRecognizer` locale (`id-ID` / `en-US`) and confession phrase by exam language.
- **T20:** Add `scope`, `target_schools`, and `tenant_id` to `ExamManifest` and validate student tenant eligibility before launching exam.
- **T21:** Consume and persist per-session `question_order` and `option_order` in `NativeExamController.kt` + SQLite so navigation/offline resume preserves the exact scrambled order.
- **T22 & T15:** Add `cbt://exam/<id>?t=<token>` intent filter and `autoVerify="true"` App Link for `*.cbt.dinas.id` in `AndroidManifest.xml`; parse deep link in `MainActivity.onCreate()`/`onNewIntent()`; resolve tenant branding (logo, `primary_color`) dynamically before showing login/exam.
- **Login UX:** Add NISN/NIP + password login flow transitioning cleanly into local selfie face verification before exam entry.
- **Tests:** Add JUnit unit tests for `NetworkSyncClient` JSON parsing, deep link parsing, scramble ordering, and chunk retry logic.

---

## 5. Blocking Issues & Decisions Needed Before `PLAN.md` / Implementation

1. **Blocker #1 — Face embedding model (512-dim ArcFace vs 128-dim Y-plane):**  
   `rust-core/src/face.rs` currently computes a lightweight **128-dim Y-plane** descriptor (`DEFAULT_SIMILARITY_THRESHOLD = 0.72`), while `docs/FACE_VERIFICATION.md` specifies **512-dim ArcFace** (`threshold ≥ 0.6`). Bundling a 512-dim TFLite model increases APK size by ~2–4 MB and RAM/CPU usage on 2GB devices.  
   *Decision needed:* Keep 128-dim Y-plane as default with a pluggable TFLite 512-dim hook, or bundle an ArcFace `.tflite` asset now (and specify which model file)?

2. **Blocker #2 — T2 per-exam DEK transport to client:**  
   In T2, `exams.dek_encrypted` is wrapped server-side with `CHUNK_KEK` (which the APK must never hold). The APK/browser needs the exam's DEK to decrypt `{nonce_b64, ciphertext_b64, aad_b64, chunk_index}` locally.  
   *Decision needed:* Confirm server delivers the session-scoped unwrapped `exam_dek_b64` over TLS inside the authenticated manifest/session-start response (and client refreshes it on DEK rotation / decrypt fail).

3. **Blocker #3 — T18 `GET /api/v1/exam/session/:session_id/face` wire format:**  
   The server encrypts `users.face_metric_encrypted` at rest with `FACE_KEK` (never sent to client). `docs/FACE_VERIFICATION.md` says "returns encrypted face metric over TLS; APK decrypts + stores locally".  
   *Decision needed:* Confirm the exact wire encryption — recommended: server decrypts `FACE_KEK` and returns raw base64 float32 embedding (or per-session AES-GCM wrapped with `session_dek`) strictly over TLS, then APK immediately re-wraps it with **Android Keystore** before persisting.

4. **Blocker #4 — Local environment & database migration (SQLite → PostgreSQL + RLS):**  
   The existing server [`cbt-proctor-rust-server/`](file:///C:/Users/Administrator/.gemini/antigravity/scratch/cbt-proctor-rust-server) currently uses **SQLite (`rusqlite 0.32`)**, whereas v2.1.0 requires **PostgreSQL + RLS** (`T4`, `T12`, `T20`, `T25`). On this Windows host:
   - `psql` / `postgres` and `caddy` and `jq` are **not installed**;
   - Docker Desktop daemon is **not running**;
   - **No `.git` repository** is initialized in `scratch/` or the 3 subprojects (required for "commit per task").  
   *Decision needed:* Start Docker / install PostgreSQL 16 (or provide a `DATABASE_URL` test instance) and confirm whether to run `git init` for per-task commits.

5. **Blocker #5 — Android App Links for arbitrary custom tenant domains (T22):**  
   Android `autoVerify="true"` App Links require static hostnames declared at compile time in `AndroidManifest.xml` (plus `/.well-known/assetlinks.json`). Dynamic custom domains like `cbt.sman1.sch.id` added at runtime cannot be verified in a pre-built APK.  
   *Decision needed:* Confirm hybrid strategy — declare wildcard `*.cbt.dinas.id` + custom scheme `cbt://exam/<id>?host=<domain>&t=<token>` in `AndroidManifest.xml`, and have custom-domain web pages redirect mobile users into `cbt://exam/...`.

---

*Awaiting approval of `APK_AUDIT_REPORT.md` and confirmation on Blockers #1–#5 before creating `PLAN.md` and starting `T1..T25`.*
