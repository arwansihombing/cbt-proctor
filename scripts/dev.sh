#!/usr/bin/env bash
set -euo pipefail

CMD="${1:-up}"
DATABASE_URL="${DATABASE_URL:-postgres://postgres:test@localhost:5432/cbt}"

case "$CMD" in
  up)
    docker compose up -d postgres
    ;;
  down)
    docker compose down
    ;;
  test)
    (cd cbt-proctor-rust-server && DATABASE_URL="$DATABASE_URL" cargo test --all-features)
    (cd proctor-exam-byod/rust-core && cargo test)
    ;;
  e2e)
    BASE="${BASE:-http://localhost:8080}" DATABASE_URL="$DATABASE_URL" ./scripts/e2e-security.sh
    ;;
  ui-build)
    npm --prefix cbt-proctor-aistudio-ui run build
    ;;
  *)
    echo "Usage: $0 {up|down|test|e2e|ui-build}"
    exit 1
    ;;
esac
