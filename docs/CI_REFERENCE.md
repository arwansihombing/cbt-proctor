name: ci
on: [push, pull_request]
jobs:
  rust:
    runs-on: ubuntu-latest
    services:
      postgres:
        image: postgres:16
        env: { POSTGRES_PASSWORD: test }
        ports: ['5432:5432']
        options: >-
          --health-cmd pg_isready --health-interval 5s --health-timeout 5s --health-retries 5
    steps:
      - uses: actions/checkout@v4
      - uses: dtolnay/rust-toolchain@stable
      - run: cargo fmt --check
      - run: cargo clippy --all-targets -- -D warnings
      - run: cargo test --all-features
        env: { DATABASE_URL: "postgres://postgres:test@localhost:5432/postgres" }
  android:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - run: rustup target add aarch64-linux-android armv7-linux-androideabi
      - run: cargo install cargo-ndk
      - run: cargo ndk -t arm64-v8a -t armeabi-v7a build --release
      - run: ./gradlew :app:testDebugUnitTest :app:assembleDebug
  ui:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - run: npm --prefix cbt-proctor-aistudio-ui ci
      - run: npm --prefix cbt-proctor-aistudio-ui run build
  e2e:
    needs: [rust]
    runs-on: ubuntu-latest
    services:
      postgres: { image: postgres:16, env: { POSTGRES_PASSWORD: test }, ports: ['5432:5432'] }
    steps:
      - uses: actions/checkout@v4
      - run: ./scripts/e2e-security.sh
        env: { BASE: "http://localhost:8080", DATABASE_URL: "postgres://postgres:test@localhost:5432/postgres" }
