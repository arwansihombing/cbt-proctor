# Ujian Online & Proktor Virtual BYOD (Kotlin Shell + Rust Core)

Monorepo aplikasi Android ringan untuk **ujian online & proktor virtual pada perangkat BYOD (HP pribadi siswa / pinjaman keluarga)** tanpa ADB, tanpa Device Owner, dan tanpa hapus akun Google — dirancang stabil di **Android RAM 2GB**.

- Zero-dependency `HttpURLConnection`, `AndroidKeyStore` AES-GCM wrapping (`KeystoreCipher.kt`), and hybrid App Links (`*.cbt.dinas.id` + `cbt://exam/...`).
- **MobileFaceNet TFLite Model (Decision D1):** Bundled at `android/app/src/main/assets/models/mobilefacenet.tflite` (5,233,552 bytes, magic `TFL3`, SHA-256 `BE4BC7CFC53F7BC336D0F28B1AB92535F618C913A422B683210750F6B5354854`), sourced from `MCarlomagno/FaceRecognitionAuth` (**BSD-3-Clause**). Automatically falls back to lightweight 128-dim Rust Y-plane descriptor (`legacy_128`) on devices with < 3 GB RAM.

```text
proctor-exam-byod/
├── rust-core/                         # Library Rust (cdylib & rlib) via JNI
│   ├── Cargo.toml
│   └── src/
│       ├── lib.rs                     # 20 fungsi JNI bridge (ProctorBridge)
│       ├── db.rs                      # SQLite rolling log (max 500 baris) + cache soal & jawaban
│       ├── face.rs                    # cosine_similarity (128/512-dim) + Y-plane ROI descriptor
│       ├── voice.rs                   # normalized_levenshtein (>= 78%) validasi pengakuan
│       ├── proctor.rs                 # Hysteresis state machine + luminance check + 2FA lockdown
│       └── exam.rs                    # AES-256-GCM dekripsi soal & SHA-256 token pengawas offline
├── android/                           # Android Kotlin Shell (Gradle Kotlin DSL, XML UI)
│   ├── settings.gradle.kts
│   ├── build.gradle.kts
│   ├── gradle.properties
│   └── app/
│       ├── build.gradle.kts           # arm64-v8a & armeabi-v7a, jniLibs
│       ├── proguard-rules.pro
│       └── src/main/
│           ├── AndroidManifest.xml
│           ├── res/layout/activity_main.xml
│           └── java/com/proctor/exam/
│               ├── ProctorBridge.kt
│               ├── MainActivity.kt
│               ├── CameraProctorController.kt
│               ├── AudioVadMonitor.kt
│               ├── LockedWebViewHelper.kt
│               ├── NativeExamController.kt
│               └── NetworkSyncClient.kt
├── docs/
│   └── API_CONTRACT.md                # Kontrak JSON API server ↔ APK
└── scripts/
    ├── build-apk.ps1                  # Script build Windows PowerShell
    └── build-apk.sh                   # Script build Linux/macOS
```

## Optimasi RAM 2GB & Anti Panas

- **UI XML Native** (tanpa Compose/Retrofit/OkHttp/Gson).
- **API Key Mode** tidak pernah membuat instance `WebView` sama sekali (hemat ~80–150 MB RAM).
- **CameraX YUV Grayscale `320x240` tanpa PreviewView**, buffer `ByteArray` tunggal yang dipakai ulang.
- **Adaptive FPS:** ~1.5 FPS (650 ms) saat normal, otomatis naik ke ~4.5 FPS (220 ms) saat wajah miring/hilang.
- **Camera Switching Sekuensial:** `unbindAll()` + jeda 400 ms sebelum membuka kamera belakang setiap 180 detik (tidak pernah membuka 2 kamera bersamaan).
- **SQLite Rolling Log:** cache dibatasi ~1 MB (`cache_size = -1024`), maksimal **500 baris**, auto-prune baris `synced = 1` tertua.
- **Audio VAD Lokal:** RMS dBFS + Zero-Crossing Rate pada buffer `ShortArray(512)` di RAM (tanpa WebRTC / streaming).
- **Offline-First Sync:** Jaringan idle selama ujian normal; hanya aktif saat alert baru tercatat atau sinkronisasi jawaban.

## Prasyarat Build APK

1. **Rust toolchain** + target Android:
   ```bash
   rustup target add aarch64-linux-android armv7-linux-androideabi
   cargo install cargo-ndk
   ```
2. **JDK 17** (`JAVA_HOME`).
3. **Android SDK + NDK** (`ANDROID_HOME` & `ANDROID_NDK_HOME`).

## Cara Build APK

### Windows (PowerShell)
```powershell
.\scripts\build-apk.ps1 -BuildType debug
# atau release:
.\scripts\build-apk.ps1 -BuildType release
```

### Linux / macOS (Bash)
```bash
chmod +x scripts/build-apk.sh
./scripts/build-apk.sh debug
```

### Perintah Manual
```bash
# 1. Build .so untuk arm64-v8a & armeabi-v7a
cd rust-core
cargo ndk -t arm64-v8a -t armeabi-v7a -o ../android/app/src/main/jniLibs build --release

# 2. Build APK (debug)
cd ../android
gradle assembleDebug   # atau ./gradlew assembleDebug jika wrapper sudah digenerate
```

Output APK berada di `android/app/build/outputs/apk/debug/app-debug.apk`.

## Pengujian Unit Rust Core

```bash
cd rust-core
cargo test
```

## Catatan Integrasi Biometrik Wajah Produksi

`CameraProctorController` menggunakan antarmuka pluggable `FaceEmbedder`. Implementasi bawaan (`RustYPlaneFaceEmbedder`) memakai deskriptor Y-plane 128-dim tanpa dependensi tambahan agar APK langsung bisa dicompile dan diuji. Untuk akurasi biometrik produksi terhadap `local_face_key` dari server (misalnya MobileFaceNet/ArcFace 128/512-dim), implementasikan `FaceEmbedder` menggunakan TensorFlow Lite dan teruskan vektor hasilnya ke `ProctorBridge.verifyLocalFace(...)`.
