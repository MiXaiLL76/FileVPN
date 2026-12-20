.DEFAULT_GOAL := help

CARGO ?= cargo
DOCKER ?= docker
PYTHON ?= python3
PRE_COMMIT ?= pre-commit
DOCS_VENV ?= .venv-docs
ZENSICAL ?= $(DOCS_VENV)/bin/zensical
VERSION := $(shell sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml)
IMAGE ?= filevpn
TAG ?= v$(VERSION)
RELEASE_DIR ?= target/dist
RELEASE_NAME := filevpn-v$(VERSION)
MACOS_ARCH := $(shell uname -m)
LINUX_ARCHIVE := $(RELEASE_NAME)-linux-x86_64.tar.gz
WINDOWS_ARCHIVE := $(RELEASE_NAME)-windows-x86_64.zip
IMAGE_ARCHIVE := $(RELEASE_NAME)-docker-linux-x86_64.tar.gz

.PHONY: help version build build-all fmt format lint test check ci docker-build docs-install docs-build docs-serve release-linux release-windows release-macos release-image release

help: ## Show available targets
	@awk 'BEGIN {FS = ":.*## "} /^[a-z-]+:.*## / {printf "  %-18s %s\n", $$1, $$2}' $(MAKEFILE_LIST)

version: ## Print the Cargo package version
	@printf '%s\n' "$(VERSION)"

build: ## Build the native release binary
	$(CARGO) build --locked --release

build-all: release-linux release-windows ## Build and package Linux and Windows x64 binaries

fmt: ## Format Rust sources
	$(CARGO) fmt

format: fmt ## Format Rust and Markdown and run lint checks
	$(MAKE) lint
	$(PRE_COMMIT) run --all-files

lint: ## Check formatting and run Clippy
	$(CARGO) fmt --check
	$(CARGO) clippy --locked --all-targets -- -D warnings

test: ## Run Rust unit and integration tests
	$(CARGO) test --locked

check: lint test ## Run lint and tests

ci: check build ## Run the native CI checks and release build

docker-build: ## Build the Linux x64 runtime image
	$(DOCKER) buildx build --platform linux/amd64 --target production --load --tag "$(IMAGE):$(TAG)" .

docs-install: ## Install the pinned docs builder into a local virtual environment
	$(PYTHON) -m venv "$(DOCS_VENV)"
	"$(DOCS_VENV)/bin/python" -m pip install -r requirements-docs.txt

docs-build: ## Build the static documentation in site/
	"$(ZENSICAL)" build --clean

docs-serve: ## Preview the documentation locally
	"$(ZENSICAL)" serve

release-linux: ## Package the Linux x64 binary and configuration examples
	$(DOCKER) buildx build --platform linux/amd64 --target linux-artifact --output "type=local,dest=$(RELEASE_DIR)/bin/linux-x86_64" .
	"$(RELEASE_DIR)/bin/linux-x86_64/filevpn" --version
	$(PYTHON) scripts/package_release.py linux "$(VERSION)" "$(RELEASE_DIR)"

release-windows: ## Package the Windows x64 binary and configuration examples
	$(DOCKER) buildx build --platform linux/amd64 --target windows-artifact --output "type=local,dest=$(RELEASE_DIR)/bin/windows-x86_64" .
	$(PYTHON) scripts/package_release.py windows "$(VERSION)" "$(RELEASE_DIR)"

release-macos: ## Package the native macOS binary and configuration examples
	@test "$$(uname -s)" = Darwin || { printf '%s\n' 'release-macos requires a macOS host' >&2; exit 1; }
	$(CARGO) build --locked --release --target-dir target
	mkdir -p "$(RELEASE_DIR)/bin/macos-$(MACOS_ARCH)"
	cp target/release/filevpn "$(RELEASE_DIR)/bin/macos-$(MACOS_ARCH)/filevpn"
	"$(RELEASE_DIR)/bin/macos-$(MACOS_ARCH)/filevpn" --version
	$(PYTHON) scripts/package_release.py macos "$(VERSION)" "$(RELEASE_DIR)" --arch "$(MACOS_ARCH)"

release-image: docker-build ## Test and archive the Linux x64 Docker image
	$(DOCKER) run --rm "$(IMAGE):$(TAG)" --version
	mkdir -p "$(RELEASE_DIR)"
	$(DOCKER) save --output "$(RELEASE_DIR)/$(IMAGE_ARCHIVE:.gz=)" "$(IMAGE):$(TAG)"
	gzip -f "$(RELEASE_DIR)/$(IMAGE_ARCHIVE:.gz=)"

release: build-all release-image ## Build release archives and checksums
	cd "$(RELEASE_DIR)" && sha256sum "$(LINUX_ARCHIVE)" "$(WINDOWS_ARCHIVE)" "$(IMAGE_ARCHIVE)" > SHA256SUMS
