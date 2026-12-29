# CBT Proktor Virtual — Google AI Studio UI (`cbt-proctor-aistudio-ui`)

Paket frontend **React + TypeScript + Vite (RWD)** yang **dipisahkan khusus** agar dapat langsung di-import/publish di **Google AI Studio Build** (lengkap dengan `metadata.json` & izin `camera`/`microphone`).

## Cara Publish ke Google AI Studio
1. Buka Google AI Studio → **Build**.
2. Upload/import folder `cbt-proctor-aistudio-ui` (atau ekstrak `cbt-proctor-aistudio-ui.zip`).
3. Klik **Preview** — aplikasi langsung berjalan dalam **Mode Demo Standalone** (termasuk form Data User + Upload/Webcam Face Image).
4. Untuk menghubungkan ke database SQLite, enkripsi AES-256-GCM, dan ekstraksi embedding wajah 128-dim di server, deploy `cbt-proctor-rust-server` ke **Google Cloud Run**, lalu tempel URL Cloud Run-nya pada kolom **URL Server Rust** di bagian atas aplikasi dan klik **Hubungkan**.
