DATABASE_URL ?= postgres://postgres:test@localhost:5432/cbt

.PHONY: up down psql test clippy fmt ui-build e2e

up:
	docker compose up -d postgres

down:
	docker compose down

psql:
	docker compose exec -T postgres psql -U postgres -d cbt -c "\dt"

test:
	cd cbt-proctor-rust-server && DATABASE_URL=$(DATABASE_URL) cargo test --all-features
	cd proctor-exam-byod/rust-core && cargo test

clippy:
	cd cbt-proctor-rust-server && cargo clippy --all-targets -- -D warnings

fmt:
	cd cbt-proctor-rust-server && cargo fmt --check

ui-build:
	npm --prefix cbt-proctor-aistudio-ui run build

e2e:
	BASE=http://localhost:8080 DATABASE_URL=$(DATABASE_URL) bash ./scripts/e2e-security.sh
