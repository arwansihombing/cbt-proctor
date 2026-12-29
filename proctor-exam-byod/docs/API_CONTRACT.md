# Kontrak JSON API — Ujian Online & Proktor Virtual BYOD

Dokumen ini mendefinisikan kontrak REST JSON antara aplikasi Android (`com.proctor.exam`) dan server ujian multi-tenant sekolah. Semua endpoint **wajib menggunakan HTTPS** di produksi.

> **Catatan Hemat Kuota & Baterai (Offline-First):**
> Selama ujian berjalan normal tanpa anomali, koneksi jaringan **idle**. APK hanya memanggil endpoint sync saat ada alert baru masuk ke SQLite Rust (`proctor_logs`), saat siswa menyimpan jawaban (API Key Mode), atau saat ujian selesai.

---

## 1. Verifikasi Wajah Awal & Terbitkan `local_face_key`

Menggantikan input token ujian manual. Dipanggil pada **Pre-Flight Step 2** setelah kamera depan memastikan tepat 1 wajah dan kecerahan cukup (`check_camera_luminance`).

- **Method & Path:** `POST /api/v1/proctor/verify-face`
- **Request Headers:** `Content-Type: application/json`

### Request (API Key Mode)
```json
{
  "student_id": "202600123",
  "mode": "API_KEY",
  "api_key": "sch_live_xxxxxxxxxxxx",
  "device_model": "Xiaomi Redmi 9A",
  "frames_jpeg_base64": [
    "/9j/4AAQSkZJRgABAQAAAQABAAD...",
    "/9j/4AAQSkZJRgABAQAAAQABAAD..."
  ]
}
```

### Request (Link Mode)
```json
{
  "student_id": "202600123",
  "mode": "LINK",
  "exam_url": "https://ujian.sekolah.sch.id/sesi/matematika-xi",
  "device_model": "Samsung Galaxy A03 Core",
  "frames_jpeg_base64": [
    "/9j/4AAQSkZJRgABAQAAAQABAAD..."
  ]
}
```

### Response — `200 OK` (Berhasil / `VERIFIED`)
```json
{
  "status": "VERIFIED",
  "session_token": "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9...",
  "student_name": "Budi Santoso",
  "supervisor_token_hash": "a665a45920422f9d417e4867efdc4fb8a04a1f3fff1fa07e998e86f7f7a27ae3",
  "local_face_key": [0.0124, -0.0881, 0.1452, "... total 128 atau 512 float embedding ..."],
  "message": "Wajah cocok dengan database master."
}
```

- `local_face_key`: Array float L2-normalized embedding 128-dim atau 512-dim (<2 KB). Disimpan Rust di SQLite lokal (`kv_store`) untuk verifikasi wajah ulang **100% offline** saat membuka kunci pelanggaran (Lapis 2).
- `supervisor_token_hash`: Hash SHA-256 (hex lowercase) dari token manual pengawas untuk sesi ini, sehingga pembukaan kunci darurat tetap bekerja **tanpa internet**.

### Response — `401 Unauthorized` (Wajah Tidak Cocok)
```json
{
  "status": "REJECTED",
  "message": "Wajah tidak cocok dengan data master siswa (similarity 0.41)."
}
```

---

## 2. Unduh Paket Soal Terenkripsi (API Key Mode)

Dipanggil hanya pada **API Key Mode** setelah `verify-face` sukses. APK mendekripsi payload dengan **AES-256-GCM** di Rust Core menggunakan kunci turunan:
`key = SHA-256(api_key + ":" + salt)` (32 byte), lalu menyimpannya kembali dalam bentuk terenkripsi di SQLite lokal.

- **Method & Path:** `GET /api/v1/exam/package`
- **Request Headers:**
  - `Authorization: Bearer <session_token>`
  - `X-School-Api-Key: <api_key>`

### Response — `200 OK`
```json
{
  "exam_id": "EX-2026-MTK-01",
  "ciphertext_b64": "k8xR2v9Q4m...==",
  "nonce_b64": "B7f9L0pQ2rStUvWx",
  "salt": "salt-sch-2026-001"
}
```

### Struktur Plaintext JSON Setelah Didekripsi
```json
{
  "exam_id": "EX-2026-MTK-01",
  "title": "Penilaian Akhir Semester — Matematika",
  "duration_minutes": 90,
  "questions": [
    {
      "id": "q1",
      "prompt": "Berapakah hasil dari 2x + 4 = 10?",
      "question_type": "multiple_choice",
      "options": [
        { "key": "A", "label": "x = 2" },
        { "key": "B", "label": "x = 3" },
        { "key": "C", "label": "x = 4" },
        { "key": "D", "label": "x = 5" }
      ]
    },
    {
      "id": "q2",
      "prompt": "Jelaskan singkat definisi fungsi linear.",
      "question_type": "short_answer",
      "options": []
    }
  ]
}
```

---

## 3. Sinkronisasi Batch Alert Anomali (Offline-First)

Dipanggil secara *on-demand* hanya saat ada baris baru dengan `synced = 0` di tabel `proctor_logs` SQLite Rust (maksimal 500 baris rolling log).

- **Method & Path:** `POST /api/v1/proctor/alerts/sync`
- **Request Headers:**
  - `Authorization: Bearer <session_token>`
  - `Content-Type: application/json`

### Request
```json
{
  "student_id": "202600123",
  "alerts": [
    {
      "local_id": 14,
      "timestamp_ms": 1798477412345,
      "event_type": "MULTI_FACE_DETECTED",
      "severity": "CRITICAL",
      "payload": {
        "message": "Terdeteksi 2 wajah selama 1.6 detik",
        "duration_ms": 1600,
        "violation_count": 1,
        "lock_status": "LOCKED_CHEAT"
      }
    },
    {
      "local_id": 15,
      "timestamp_ms": 1798477435100,
      "event_type": "LOCKDOWN_UNLOCKED_2FA",
      "severity": "INFO",
      "payload": {
        "message": "Kunci dibuka dengan 2FA biometrik (kesempatan terpakai: 1/2)",
        "duration_ms": 0,
        "violation_count": 1,
        "lock_status": "ACTIVE"
      }
    }
  ]
}
```

Daftar nilai `event_type` standar:
- `NO_FACE_DETECTED`
- `MULTI_FACE_DETECTED`
- `HEAD_TURN_EXCESSIVE`
- `FRONT_CAMERA_OBSTRUCTED`
- `BACK_CAMERA_FACE_DETECTED`
- `BACK_CAMERA_OBSTRUCTED`
- `SUSPICIOUS_AUDIO`
- `APP_BACKGROUNDED`
- `APP_STOPPED`
- `WINDOW_FOCUS_LOST`
- `MULTI_WINDOW_DETECTED`
- `OVERLAY_DETECTED`
- `FACE_MISMATCH_IMPOSTOR`
- `LOCKDOWN_UNLOCKED_2FA`
- `LOCKDOWN_UNLOCKED_SUPERVISOR`

### Response — `200 OK`
```json
{
  "status": "OK",
  "accepted_local_ids": [14, 15]
}
```
Setelah menerima HTTP 2xx, APK memanggil `ProctorBridge.nativeMarkAlertsSynced([14, 15])` agar Rust menandai baris tersebut `synced = 1` dan siap di-prune otomatis jika total baris melebihi 500.

---

## 4. Sinkronisasi Batch Jawaban (API Key Mode)

- **Method & Path:** `POST /api/v1/exam/answers/sync`
- **Request Headers:**
  - `Authorization: Bearer <session_token>`
  - `Content-Type: application/json`

### Request
```json
{
  "exam_id": "EX-2026-MTK-01",
  "student_id": "202600123",
  "answers": [
    {
      "question_id": "q1",
      "answer_value": "B",
      "updated_at_ms": 1798477500123
    }
  ]
}
```

### Response — `200 OK`
```json
{
  "status": "OK",
  "saved_count": 1
}
```

---

## 5. Catatan Opsional: Buka Kunci Pengawas Online

Aplikasi sudah mendukung verifikasi token pengawas **100% offline** lewat `supervisor_token_hash` (SHA-256). Jika sekolah menginginkan token satu kali pakai (*rotating OTP*) secara online, backend dapat menyediakan endpoint opsional:

- **Method & Path:** `POST /api/v1/proctor/supervisor-unlock`
- **Request:**
```json
{
  "student_id": "202600123",
  "supervisor_token": "PROCTOR-2026-99"
}
```
- **Response (`200 OK`):**
```json
{
  "status": "UNLOCKED",
  "supervisor_name": "Bu Rina"
}
```
