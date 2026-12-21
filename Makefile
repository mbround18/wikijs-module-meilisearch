# Variables
PROJECT_NAME := wiki_meilisearch
DOCKER_COMPOSE := docker-compose.yml
PKG_DIR := pkg
MODULE_DIR := apps/wikijs2-module
SOURCE_FILES := $(MODULE_DIR)/engine.js $(MODULE_DIR)/definition.yml
# gc: target/ output older than GC_DAYS, Docker build cache above GC_DOCKER_KEEP.
GC_DAYS ?= 14
GC_DOCKER_KEEP ?= 40GB
# gc-incremental: scripts/gc-incremental.sh reads GC_INCREMENTAL_KEEP (2 per crate)
# and GC_INCREMENTAL_MAX_MB (20480 per profile).

# Default target (help)
.DEFAULT_GOAL := help

# List of targets with descriptions
help: ## Show this help
	@echo "$(PROJECT_NAME)"
	@echo "Usage: make <target>"
	@echo
	@awk 'BEGIN {FS = ":.*##"; printf "\033[1m\033[36m%-20s\033[0m %s\n", "Target", "Help"} \
	{ if (NF == 2) printf "\033[36m%-20s\033[0m %s\n", $$1, $$2 }' $(MAKEFILE_LIST) | grep -v 'awk'

setup: ## Install Rust, wasm32 target, and wasm-pack
	@echo "Checking and installing necessary tools..."
	@if ! command -v rustup &> /dev/null; then \
		echo "rustup not found. Installing rustup..."; \
		curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y; \
	fi
	@if ! rustup target list --installed | grep -q wasm32-unknown-unknown; then \
		echo "wasm32-unknown-unknown target not found. Adding target..."; \
		rustup target add wasm32-unknown-unknown; \
	fi
	@if ! command -v wasm-pack &> /dev/null; then \
		echo "wasm-pack not found. Installing wasm-pack..."; \
		cargo install wasm-pack --force; \
	fi

build: gc clean ## Build the project
	@echo "Copying necessary files to pkg..."
	@mkdir -p $(PKG_DIR)
	@cp $(SOURCE_FILES) $(PKG_DIR)
	@echo "Building wasm-pack..."
	@wasm-pack build $(MODULE_DIR) --target nodejs --out-dir ../../$(PKG_DIR)


dev: build ## Build the project and start development environment
	@echo "Starting Docker Compose..."
	@docker compose -f $(DOCKER_COMPOSE) up --remove-orphans

E2E_COMPOSE := docker compose -f e2e/docker-compose.yml
E2E3_COMPOSE := docker compose -f e2e/docker-compose.wiki3.yml --profile sync

e2e: e2e-wiki2 e2e-wiki3 ## Run the Playwright suites against Wiki.js 2.x and 3.x

e2e-wiki3: ## Build wikijs3-sync and run the Playwright suite against a fresh Wiki.js 3.x
	@pnpm install --frozen-lockfile
	@pnpm --filter e2e exec playwright install chromium
	@GH_TOKEN="$${GH_TOKEN:-$$(gh auth token)}" $(E2E3_COMPOSE) build wikijs3-sync
	@$(E2E3_COMPOSE) down --volumes --remove-orphans
	@$(E2E3_COMPOSE) up -d --wait postgres wikijs meilisearch
	@pnpm e2e:wiki3; status=$$?; $(E2E3_COMPOSE) down --volumes --remove-orphans; exit $$status

e2e-wiki2: ## Build the module and run the Playwright suite against a fresh Wiki.js 2.x
	@mkdir -p $(PKG_DIR)
	@cp $(SOURCE_FILES) $(PKG_DIR)
	@wasm-pack build $(MODULE_DIR) --target nodejs --out-dir ../../$(PKG_DIR)
	@pnpm install --frozen-lockfile
	@pnpm --filter e2e exec playwright install chromium
	@$(E2E_COMPOSE) down --volumes --remove-orphans
	@$(E2E_COMPOSE) up -d --wait
	@pnpm e2e; status=$$?; $(E2E_COMPOSE) down --volumes --remove-orphans; exit $$status

lint: ## Run linters on the Rust code
	@echo "Running linters..."
	@cargo fmt -- --check
	@cargo clippy -- -D warnings
	@npx -y prettier --write ./{*,.github/**/*}.{js,md,yaml,yml}

clean: ## Clean up the project
	@echo "Cleaning up..."
	@rm -rf $(PKG_DIR)
	@docker compose -f $(DOCKER_COMPOSE) down --remove-orphans --volumes

gc-incremental: ## Cap target/*/incremental (newest builds per crate, size limit); skips a profile that is building
	@bash scripts/gc-incremental.sh

gc-build-dir: ## Remove target/<profile>/build/<crate>/<hash> dirs untouched for GC_DAYS, keeping at most GC_BUILD_KEEP (3) per unit; skips a profile that is building
	@GC_DAYS=$(GC_DAYS) bash scripts/gc-build-dir.sh

gc: gc-incremental gc-build-dir ## Prune stale target/ output and Docker build cache; never fails
	@if command -v cargo-sweep >/dev/null; then \
		cargo sweep --time $(GC_DAYS) >/dev/null || true; \
	else \
		echo "gc: cargo-sweep is not installed (cargo install cargo-sweep --locked)"; \
	fi
	@if docker info >/dev/null 2>&1; then \
		docker builder prune -f --max-used-space $(GC_DOCKER_KEEP) >/dev/null || true; \
	else \
		echo "gc: Docker is not running; build cache not pruned"; \
	fi

stop: ## Stop running Docker containers
	@echo "Stopping Docker Compose..."
	@docker compose -f $(DOCKER_COMPOSE) down

.PHONY: help setup build dev e2e e2e-wiki2 e2e-wiki3 lint clean stop gc gc-incremental gc-build-dir
