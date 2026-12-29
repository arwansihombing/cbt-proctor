# CBT Proktor Virtual — Full-Stack Rust Web App & API Server

Server & Web App **Full-Stack Rust** (`axum` + `tokio` + `rusqlite` bundled + `aes-gcm` + `image`) dengan antarmuka **Responsive Web Design (RWD)** yang sudah di-embed langsung ke dalam satu binary. **100% kompatibel** dengan aplikasi Android APK (`proctor-exam-byod`).

## Fitur Utama
- **API Key Multi-Tenant & AES-256-GCM:** Parity byte-for-byte dengan `proctor-exam-byod/rust-core/src/exam.rs` (`key = SHA-256(api_key + ":" + salt)`).
- **Data User Lengkap + Input Face Image:** Upload JPG/PNG/WebP **atau** ambil foto langsung dari Webcam (`getUserMedia`). Server Rust mengonversi gambar ke thumbnail `200x200` JPEG dan mengekstrak **embedding 128-dim L2-normalized** (`local_face_key`).
- **Uji Verifikasi Wajah (Cosine Similarity):** Tes langsung kecocokan foto di halaman Data User menggunakan algoritma yang sama dengan APK Android.
- **Dashboard Proktor Live (SSE):** Monitoring sesi peserta, status kunci (`ACTIVE`, `LOCKED_CHEAT`, `PERMANENT_LOCK`), alert anomali real-time, dan nilai otomatis.
- **CBT Web Link Mode (`/exam/:exam_id`):** Antarmuka ujian RWD bebas distraksi untuk browser atau **Locked WebView** APK Android.
- **Opsional AI Generator Soal:** Isi `GEMINI_API_KEY` untuk mengaktifkan generator soal pilihan ganda via Gemini 2.5 Flash.

## Akun Demo Awal
- **Sekolah 1:** `SMA Negeri 1 Nusantara`
  - API Key: `sch_live_sman1_demo_2026`
  - Token Pengawas: `PROCTOR-2026-99`
- **Siswa Demo:** `202600123` (`Budi Santoso`), `202600124` (`Siti Aminah`), `202600201` (`Andi Pratama`)
- **Ujian Demo:** `EX-2026-MTK-01` (`/exam/EX-2026-MTK-01`)

## Cara Menjalankan Lokal
```bash
cargo run --release
# Buka http://localhost:8080
```

## Cara Deploy ke Google Cloud Run
```bash
gcloud run deploy cbt-proctor-server \
  --source . \
  --region asia-southeast2 \
  --allow-unauthenticated \
  --set-env-vars GEMINI_API_KEY=your_key_here
```

## Catatan Tentang Google AI Studio
- **Google AI Studio Build** menjalankan sandbox frontend **React + Vite** (`metadata.json`). Gunakan paket terpisah `cbt-proctor-aistudio-ui` untuk langsung publish/preview di Google AI Studio Build, lalu hubungkan URL backendnya ke server Rust ini (hasil deploy Cloud Run).
- Sementara binary Rust ini (`cbt-proctor-rust-server`) juga sudah membawa frontend RWD bawaan sehingga tetap bisa berjalan mandiri 1-URL di Cloud Run atau VPS.
