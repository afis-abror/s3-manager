# s3-manager.
#
# Local stack is Docker Compose: `make static` builds the artifacts (exported
# web UI + static musl binary), then `make up` starts Postgres, the server and
# the web container, the same two images Kubernetes runs (docs/deployment.md).
# Run `make help` for the target list.
#
# Environment is read from `.env` when present (see .env.sample).
ifneq (,$(wildcard .env))
include .env
export
endif

WEB_DIR       := web-ui
MUSL_TARGET   := x86_64-unknown-linux-musl
STAGED_BINARY := target/s3m-app
TEST_DB       ?= postgres://s3m:s3m@localhost:5433/s3m_test
TEST_S3       ?= http://127.0.0.1:9000

.DEFAULT_GOAL := help
.PHONY: help static build-rust-static test test-all fmt clippy lint check \
        web-install web-build web-lint web-test \
        up down destroy logs ps dev-deps

help:
	@echo "Targets:"
	@echo "  static         Build the web UI and the static (musl) server binary"
	@echo "  up             Build artifacts and start everything with Docker Compose"
	@echo "  down           Stop the compose stack (keeps data)"
	@echo "  destroy        Stop the stack and delete all data"
	@echo "  logs           Follow the server and web logs"
	@echo "  dev-deps       Start Postgres and the local S3 for development and tests"
	@echo "  test           Run the Rust tests (DB and S3 tests skip without the dev stack)"
	@echo "  test-all       Run the Rust tests against the dev stack"
	@echo "  lint           fmt check + clippy -D warnings + web lint"
	@echo "  check          test-all + lint + web test + web build"
	@echo ""
	@echo "The stack serves the API and the UI on http://localhost:8080."

static: web-build build-rust-static

build-rust-static:
	cargo build --release --target $(MUSL_TARGET) -p app
	cp target/$(MUSL_TARGET)/release/app $(STAGED_BINARY)
	@echo "staged $(STAGED_BINARY)"

up: static
	docker compose up -d --build

down:
	docker compose --profile dev down

# Wipes every volume: database, generated secrets and the local S3 data.
destroy:
	docker compose --profile dev down -v --remove-orphans
	@echo "stack and volumes removed"

logs:
	docker compose logs -f server web

ps:
	docker compose --profile dev ps

dev-deps:
	docker compose --profile dev up -d postgres s3
	@docker exec s3m-postgres sh -c 'until pg_isready -U s3m -d s3m >/dev/null; do sleep 1; done'
	@docker exec s3m-postgres psql -U s3m -d s3m -tc "SELECT 1 FROM pg_database WHERE datname = 's3m_test'" | grep -q 1 \
		|| docker exec s3m-postgres psql -U s3m -d s3m -c "CREATE DATABASE s3m_test"

test:
	cargo test --workspace

test-all: dev-deps
	DATABASE_URL=$(TEST_DB) S3_TEST_ENDPOINT=$(TEST_S3) cargo test --workspace

fmt:
	cargo fmt --all

clippy:
	cargo clippy --workspace --all-targets -- -D warnings

lint:
	cargo fmt --all -- --check
	$(MAKE) clippy
	$(MAKE) web-lint

web-install:
	cd $(WEB_DIR) && npm ci

web-build:
	cd $(WEB_DIR) && npm run build

web-lint:
	cd $(WEB_DIR) && npm run lint

web-test:
	cd $(WEB_DIR) && npm test

check: test-all lint web-test web-build
	@echo "all checks passed"
