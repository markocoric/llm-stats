SHELL := /usr/bin/env bash
.DEFAULT_GOAL := help

# ---------------------------------------------------------------------------
# Project detection
# ---------------------------------------------------------------------------
SERVER_DIR     ?= server
PACKAGE        := llm-stats-server
BIN            := llm-stats-server
PACKAGES       := $(PACKAGE)
RUNNABLE       := $(PACKAGE)
DEBABLE        := $(PACKAGE)

CARGO          ?= cargo
CARGO_VERSION  := $(shell sed -n 's/^version = "\([^"]*\)"/\1/p' $(SERVER_DIR)/Cargo.toml | head -n1)
DEB_REVISION   := $(shell sed -n '/^\[package.metadata.deb\]/,/^\[/s/^revision *= *"\([0-9]*\)"/\1/p' $(SERVER_DIR)/Cargo.toml | head -n1)
DEB_VERSION    := $(CARGO_VERSION)-$(DEB_REVISION)

HOST_ARCH      := $(shell uname -m)
UNAME_S        := $(shell uname -s)

ifeq ($(HOST_ARCH),arm64)
HOST_PLATFORM  := linux/arm64
HOST_DEB_ARCH  := aarch64-unknown-linux-gnu
else ifeq ($(HOST_ARCH),aarch64)
HOST_PLATFORM  := linux/arm64
HOST_DEB_ARCH  := aarch64-unknown-linux-gnu
else
HOST_PLATFORM  := linux/amd64
HOST_DEB_ARCH  := x86_64-unknown-linux-gnu
endif

DEB_ARCH       ?= $(HOST_DEB_ARCH)
DEB_DPKG_ARCH  ?= $(if $(findstring aarch64,$(DEB_ARCH)),arm64,amd64)
PLATFORM       ?= $(if $(filter arm64,$(DEB_DPKG_ARCH)),linux/arm64,linux/amd64)

DOCKER             ?= 0
SKIP_DOCKER_CHECK  ?= 0

ifeq ($(UNAME_S),Darwin)
SERVICE_SCRIPT     := ./scripts/install-macos-service.sh
else
SERVICE_SCRIPT     := ./scripts/install-linux-service.sh
endif
DEB_TARGET         ?= deb
DEB_UBUNTU         ?= jammy
DEB_UBUNTU_IMAGE   ?= ubuntu:$(DEB_UBUNTU)
DEB_IMAGE_BASE     ?= llm-stats/deb-builder
DEB_IMAGE_TAG      ?= $(DEB_UBUNTU)-$(DEB_DPKG_ARCH)
DEB_IMAGE          ?= $(DEB_IMAGE_BASE):$(DEB_IMAGE_TAG)
DEB_DOCKERFILE     ?= scripts/docker-deb.Dockerfile
DEB_GLIBC_MAX      ?= 2.35
DBGSYM             ?= 0
RUST_VERSION       ?= 1.93.0
# Optional cargo features, e.g. CARGO_FEATURES=turso-remote for remote Turso.
CARGO_FEATURES     ?=
FEATURE_FLAGS      := $(if $(CARGO_FEATURES),--features $(CARGO_FEATURES))

DEB_RELEASE_DIR    := $(SERVER_DIR)/target/$(DEB_ARCH)/debian
DEB_DEBUG_DIR      := $(SERVER_DIR)/target/$(DEB_ARCH)/debian-debug

.PHONY: help doctor all build release release-bundle release-dry-run test test-containers lint check fmt clean run docs
.PHONY: check-version $(PACKAGE)
.PHONY: deb deb-debug deb-host deb-native deb-docker deb-image bare-install
.PHONY: deb-amd64 deb-arm64 deb-all-arch deb-publish
.PHONY: check-env docker-build up down logs ps restart deploy
.PHONY: macos-build macos-app macos-run
.PHONY: service-install service-uninstall service-restart service-status service-logs

# ---------------------------------------------------------------------------
# Core workflow
# ---------------------------------------------------------------------------
help:
	@printf '%s\n' \
		"llm-stats — build, package and deploy" \
		"" \
		"Usage: make <target> [VARIABLE=value]" \
		"" \
		"Core (Rust server):" \
		"  all              lint + check + test (pre-commit gate)" \
		"  build            debug build" \
		"  release          release build" \
		"  release-bundle   full release: .deb, macOS zip, APK, notes, tag, GitHub" \
		"  release-dry-run  preview release without building" \
		"  test             cargo test --all-targets (offline; container tests skip)" \
		"  test-containers  same, but with OrbStack DOCKER_HOST set (runs container tests)" \
		"  lint             cargo clippy --all-targets -- -D warnings" \
		"  check            cargo check --all-targets" \
		"  fmt              cargo fmt --all" \
		"  clean            cargo clean + remove macOS build outputs" \
		"  run              cargo run (server)" \
		"  docs             cargo doc --no-deps" \
		"  doctor           environment / toolchain diagnostics" \
		"" \
		"Debian packages:" \
		"  deb              release .deb for $(DEB_ARCH)" \
		"  deb-debug        debug .deb (separate output directory)" \
		"  DOCKER=1 make deb          build .deb in Ubuntu $(DEB_UBUNTU)" \
		"  DOCKER=1 make deb-debug    debug .deb in Ubuntu $(DEB_UBUNTU)" \
		"  deb-amd64        release .deb for amd64 via Docker" \
		"  deb-arm64        release .deb for arm64 via Docker" \
		"  deb-all-arch     build both architectures" \
		"  deb-host         build the .deb on the target host, glibc floor from the host" \
		"  bare-install     build + install the .deb and a systemd unit, no Docker" \
		"  deb-publish      upload only the current release .deb (scp)" \
		"  DBGSYM=1 make deb          separate -dbgsym.ddeb package" \
		"" \
		"Deployment (Docker Compose + Caddy):" \
		"  check-env        verify .env exists" \
		"  docker-build     build the server image" \
		"  up / down        start / stop the stack" \
		"  logs / ps        inspect the stack" \
		"  restart          restart services" \
		"  deploy           docker-build + up" \
		"" \
		"Android client:" \
		"  android-build    debug APK" \
		"  android-release  release APK (requires a signing config)" \
		"  android-test     JVM unit tests incl. shared badge vectors" \
		"  android-lint     Android Lint (errors fail the build)" \
		"  android-check    lint + Kotlin tests + Swift tests (parity gate)" \
		"  android-smoke    debug APK -> device, seed config, capture state" \
		"  android-install  adb install -r the debug APK" \
		"  android-clean    stop Gradle and delete build outputs" \
		"" \
		"macOS menu bar app:" \
		"  macos-build      swift build" \
		"  macos-app        build \"LLM Stats.app\"" \
		"  macos-run        build and open the app" \
		"" \
		"Local server daemon (per-user, no root):" \
		"  service-install    macOS LaunchAgent / Linux systemd user service" \
		"  service-uninstall  remove the daemon" \
		"  service-restart    restart the daemon" \
		"  service-status     daemon state" \
		"  service-logs       recent daemon logs" \
		"" \
		"Variables:" \
		"  DEB_ARCH=$(DEB_ARCH)" \
		"  PLATFORM=$(PLATFORM)" \
		"  DEB_UBUNTU=$(DEB_UBUNTU)" \
		"  DEB_IMAGE=$(DEB_IMAGE)" \
		"  DEB_GLIBC_MAX=$(DEB_GLIBC_MAX)" \
		"  RUST_VERSION=$(RUST_VERSION)" \
		"  CARGO_FEATURES=$(CARGO_FEATURES)  (e.g. turso-remote for remote Turso)" \
		"  PACKAGES=$(PACKAGES)" \
		"  RUNNABLE=$(RUNNABLE)" \
		"  DEBABLE=$(DEBABLE)" \
		"  VERSION=$(DEB_VERSION)" \
		"" \
		"Deploy: fill .env and .secrets/admin_password_hash (see .env.example and README.md), then 'make up'."

doctor:
	@echo "== llm-stats doctor =="
	@echo "host:        $$(uname -s) $$(uname -m)"
	@echo "cargo:       $$($(CARGO) --version 2>/dev/null || echo missing)"
	@echo "rustc:       $$(rustc --version 2>/dev/null || echo missing)"
	@echo "cargo-deb:   $$(cargo deb --version 2>/dev/null | head -n1 || echo missing)"
	@echo "docker:      $$(docker --version 2>/dev/null || echo missing)"
	@docker info >/dev/null 2>&1 && echo "docker daemon: available" || echo "docker daemon: unavailable"
	@command -v dpkg-deb >/dev/null 2>&1 && echo "dpkg-deb:    available" || echo "dpkg-deb:    missing (use DOCKER=1 for .deb)"
	@echo "node:        $$(node --version 2>/dev/null || echo missing)"
	@echo "bl:          $$(bl --version 2>/dev/null | head -n1 || echo missing)"
	@echo "swift:       $$(swift --version 2>/dev/null | head -n1 || echo missing)"
	@echo "version:     $(DEB_VERSION)"
	@echo "deb target:  $(DEB_ARCH) / $(PLATFORM)"
	@echo "deb image:   $(DEB_IMAGE)"
	@echo "packages:    PACKAGES=$(PACKAGES) RUNNABLE=$(RUNNABLE) DEBABLE=$(DEBABLE)"

all: lint check test

build:
	cd $(SERVER_DIR) && $(CARGO) build $(FEATURE_FLAGS)

release:
	cd $(SERVER_DIR) && $(CARGO) build --release $(FEATURE_FLAGS)

# Release automation (scripts/release.sh): builds .deb, macOS zip, release APK,
# writes release notes, creates the git tag and optionally a GitHub release.
# `release` above remains the Rust release build for compatibility.
release-bundle:
	@./scripts/release.sh $(VERSION)

release-dry-run:
	@./scripts/release.sh --dry-run $(VERSION)

check:
	cd $(SERVER_DIR) && $(CARGO) check --all-targets

test:
	cd $(SERVER_DIR) && $(CARGO) test --all-targets

# OrbStack exposes a Docker-compatible socket at ~/.orbstack/run/docker.sock.
# Never hardcode that path in Rust; pass it through the standard DOCKER_HOST
# variable so testcontainers resolves it normally.
test-containers:
	cd $(SERVER_DIR) && DOCKER_HOST="$${DOCKER_HOST:-unix://$$HOME/.orbstack/run/docker.sock}" $(CARGO) test --tests -- --nocapture

lint:
	cd $(SERVER_DIR) && $(CARGO) clippy --all-targets -- -D warnings

fmt:
	cd $(SERVER_DIR) && $(CARGO) fmt --all

clean:
	cd $(SERVER_DIR) && $(CARGO) clean
	rm -rf macos/.build macos/build

run:
	cd $(SERVER_DIR) && $(CARGO) run

docs:
	cd $(SERVER_DIR) && $(CARGO) doc --no-deps

# Single-package convenience: `make build llm-stats-server` must not fail.
.PHONY: $(PACKAGE)
$(PACKAGE):
	@:

# ---------------------------------------------------------------------------
# Version / packaging
# ---------------------------------------------------------------------------
check-version:
	@test -n "$(CARGO_VERSION)" || { echo "error: could not read package version from $(SERVER_DIR)/Cargo.toml" >&2; exit 1; }
	@echo "$(DEB_REVISION)" | grep -Eq '^[0-9]+$$' || { echo "error: [package.metadata.deb] revision must be an integer" >&2; exit 1; }
	@echo "version: $(DEB_VERSION) (arch $(DEB_ARCH))"

deb: check-version
ifeq ($(DOCKER),1)
	@$(MAKE) deb-docker DEB_TARGET=deb
else ifneq ($(UNAME_S),Linux)
	@echo "error: .deb builds need Linux. On macOS run: DOCKER=1 make deb" >&2; exit 1
else
	@$(MAKE) deb-native DEB_TARGET=deb
endif

deb-debug: check-version
ifeq ($(DOCKER),1)
	@$(MAKE) deb-docker DEB_TARGET=deb-debug
else ifneq ($(UNAME_S),Linux)
	@echo "error: debug .deb builds need Linux. On macOS run: DOCKER=1 make deb-debug" >&2; exit 1
else
	@$(MAKE) deb-native DEB_TARGET=deb-debug
endif

# Build the .deb on the target host itself (no Docker anywhere).
#
# `make deb` on Linux pins the glibc floor at DEB_GLIBC_MAX=2.35, which is the
# guarantee that makes a jammy-built package install on 22.04+. Building natively
# on a newer release (e.g. Ubuntu 26.04) legitimately produces a higher floor, and
# the verification step would then fail the build even though the package is being
# installed on that very machine. This target derives the floor from the host's own
# glibc, so the check still catches a real regression (a binary needing MORE than
# the host provides) without rejecting a valid same-host build.
# One-command bare-metal install on the target host (no Docker). The script itself
# holds the logic; this exists so `make help` advertises a real entry point.
bare-install:
	@test -n "$(DOMAIN)" || { echo "error: make bare-install DOMAIN=stats.example.com (or pass --no-caddy)" >&2; exit 1; }
	./scripts/install-bare.sh --domain "$(DOMAIN)"

deb-host: check-version
	@set -e; \
		floor=$$(ldd --version 2>/dev/null | head -n1 | grep -oE '[0-9]+\.[0-9]+$$' || echo ""); \
		test -n "$$floor" || { echo "error: could not read host glibc version" >&2; exit 1; }; \
		echo "building .deb natively (host glibc $$floor)"; \
		$(MAKE) deb DEB_GLIBC_MAX="$$floor"

deb-native: check-version
ifeq ($(DEB_TARGET),deb)
	@echo "==> release .deb ($(DEB_ARCH))"
	@cd $(SERVER_DIR) && \
		if [ "$(DBGSYM)" = "1" ]; then \
			CARGO_PROFILE_RELEASE_DEBUG=full CARGO_PROFILE_RELEASE_STRIP=false \
				$(CARGO) build --release --locked --target $(DEB_ARCH) $(FEATURE_FLAGS); \
		else \
			$(CARGO) build --release --locked --target $(DEB_ARCH) $(FEATURE_FLAGS); \
		fi
	@cd $(SERVER_DIR) && $(CARGO) deb --no-build --target $(DEB_ARCH) \
		-o target/$(DEB_ARCH)/debian $(if $(filter 1,$(DBGSYM)),--override-debug full --dbgsym,)
	@set -e; \
		files=$$(find $(DEB_RELEASE_DIR) -maxdepth 1 -type f -name '*.deb'); \
		test -n "$$files" || { echo "error: no release .deb produced" >&2; exit 1; }; \
		DEB_GLIBC_MAX=$(DEB_GLIBC_MAX) ./scripts/verify-deb-glibc.sh $$files; \
		echo "release artifacts:"; ls -1 $$files
else
	@echo "==> debug .deb ($(DEB_ARCH))"
	@cd $(SERVER_DIR) && $(CARGO) build --profile deb-debug --locked --target $(DEB_ARCH) $(FEATURE_FLAGS)
	@cd $(SERVER_DIR) && $(CARGO) deb --no-build --target $(DEB_ARCH) --profile deb-debug \
		-o target/$(DEB_ARCH)/debian-debug
	@set -e; \
		files=$$(find $(DEB_DEBUG_DIR) -maxdepth 1 -type f -name '*.deb'); \
		test -n "$$files" || { echo "error: no debug .deb produced" >&2; exit 1; }; \
		DEB_GLIBC_MAX=$(DEB_GLIBC_MAX) ./scripts/verify-deb-glibc.sh $$files; \
		echo "debug artifacts:"; ls -1 $$files
endif

deb-image:
	@docker info >/dev/null 2>&1 || { echo "error: docker daemon is not available" >&2; exit 1; }
	@if docker image inspect $(DEB_IMAGE) >/dev/null 2>&1; then \
		echo "using existing $(DEB_IMAGE)"; \
	else \
		echo "building $(DEB_IMAGE) for $(PLATFORM)"; \
		docker build --platform $(PLATFORM) \
			--build-arg UBUNTU_IMAGE=$(DEB_UBUNTU_IMAGE) \
			--build-arg RUST_VERSION=$(RUST_VERSION) \
			-f $(DEB_DOCKERFILE) \
			-t $(DEB_IMAGE) \
			scripts; \
	fi

deb-docker: check-version deb-image
	@docker info >/dev/null 2>&1 || { echo "error: docker daemon is not available" >&2; exit 1; }
	@./scripts/prepare-deb-target.sh "$(DEB_ARCH)" "$(DEB_IMAGE)"
	@docker run --rm --platform $(PLATFORM) \
		-v "$(CURDIR)/Makefile:/workspace/Makefile:ro" \
		-v "$(CURDIR)/scripts:/workspace/scripts:ro" \
		-v "$(CURDIR)/$(SERVER_DIR):/workspace/$(SERVER_DIR)" \
		-w /workspace \
		-e CARGO_TARGET_DIR=/workspace/$(SERVER_DIR)/target \
		-e DEB_ARCH=$(DEB_ARCH) \
		-e DBGSYM=$(DBGSYM) \
		$(DEB_IMAGE) \
		bash -lc 'set -euo pipefail; \
			test "$$(dpkg --print-architecture)" = "$(DEB_DPKG_ARCH)" || { \
				echo "container arch $$(dpkg --print-architecture) != $(DEB_DPKG_ARCH)" >&2; exit 1; }; \
			cd /workspace; \
			exec make $(DEB_TARGET) DOCKER=0 SKIP_DOCKER_CHECK=1 \
				DEB_ARCH=$(DEB_ARCH) DBGSYM=$(DBGSYM) \
				CARGO_FEATURES=$(CARGO_FEATURES) \
				DEB_VERSION=$(DEB_VERSION) DEB_REVISION=$(DEB_REVISION)'

deb-amd64:
	@$(MAKE) deb-docker DEB_TARGET=deb \
		DEB_ARCH=x86_64-unknown-linux-gnu DEB_DPKG_ARCH=amd64 \
		PLATFORM=linux/amd64 \
		DEB_IMAGE=$(DEB_IMAGE_BASE):$(DEB_UBUNTU)-amd64 \
		DBGSYM=$(DBGSYM)

deb-arm64:
	@$(MAKE) deb-docker DEB_TARGET=deb \
		DEB_ARCH=aarch64-unknown-linux-gnu DEB_DPKG_ARCH=arm64 \
		PLATFORM=linux/arm64 \
		DEB_IMAGE=$(DEB_IMAGE_BASE):$(DEB_UBUNTU)-arm64 \
		DBGSYM=$(DBGSYM)

deb-all-arch:
	@$(MAKE) deb-amd64
	@$(MAKE) deb-arm64

deb-publish: deb
	@test -n "$(DEB_PUBLISH_HOST)" || { echo "error: set DEB_PUBLISH_HOST" >&2; exit 1; }
	@test -n "$(DEB_PUBLISH_PATH)" || { echo "error: set DEB_PUBLISH_PATH" >&2; exit 1; }
	@set -e; \
		files=$$(find $(DEB_RELEASE_DIR) -maxdepth 1 -type f -name '$(PACKAGE)_$(DEB_VERSION)_*.deb'); \
		test -n "$$files" || { echo "error: no release .deb for $(DEB_VERSION)" >&2; exit 1; }; \
		for file in $$files; do \
			echo "uploading $$file"; \
			scp "$$file" "$(DEB_PUBLISH_HOST):$(DEB_PUBLISH_PATH)/"; \
		done

# ---------------------------------------------------------------------------
# Docker Compose deployment
# ---------------------------------------------------------------------------
check-env:
	@test -f .env || { echo "error: missing .env; copy .env.example to .env and fill it" >&2; exit 1; }
	@test -f .secrets/admin_password_hash || { echo "error: missing .secrets/admin_password_hash; see README.md" >&2; exit 1; }

docker-build: check-env
	docker compose build --pull

up: check-env
	docker compose config -q
	docker compose up -d --remove-orphans

down:
	docker compose down

logs:
	docker compose logs -f --tail=100

ps:
	docker compose ps

restart:
	docker compose restart

deploy: docker-build up

# ---------------------------------------------------------------------------
# macOS menu bar app
# ---------------------------------------------------------------------------
macos-build:
	cd macos && swift build

macos-app:
	cd macos && ./scripts/bundle.sh release

macos-run: macos-app
	open "macos/build/LLM Stats.app"

# ---------------------------------------------------------------------------
# Android client
# ---------------------------------------------------------------------------
ANDROID_DIR      ?= android
ANDROID_SDK_ROOT ?= $(HOME)/Library/Android/sdk
GRADLEW          := cd $(ANDROID_DIR) && ./gradlew

android-build:
	ANDROID_HOME=$(ANDROID_SDK_ROOT) $(GRADLEW) :app:assembleDebug

android-release:
	ANDROID_HOME=$(ANDROID_SDK_ROOT) $(GRADLEW) :app:assembleRelease

android-test:
	ANDROID_HOME=$(ANDROID_SDK_ROOT) $(GRADLEW) :app:testDebugUnitTest

android-lint:
	ANDROID_HOME=$(ANDROID_SDK_ROOT) $(GRADLEW) :app:lintDebug

# Both client suites: the badge vectors in tests/badge-cases.json are shared, so
# running only one of them proves nothing about parity.
android-check: android-lint android-test
	cd macos && swift test

android-smoke: android-build
	./scripts/android-device-smoke.sh

android-install: android-build
	$(ANDROID_SDK_ROOT)/platform-tools/adb install -r \
		$(ANDROID_DIR)/app/build/outputs/apk/debug/app-debug.apk

# Published alongside the APK; the checksum is what a user verifies after download.
android-apk-sha: android-release
	@shasum -a 256 $(ANDROID_DIR)/app/build/outputs/apk/release/*.apk 2>/dev/null \
		|| echo "no release APK (signing required)"

android-clean:
	$(GRADLEW) --stop >/dev/null 2>&1 || true
	rm -rf $(ANDROID_DIR)/app/build $(ANDROID_DIR)/build $(ANDROID_DIR)/.gradle

# ---------------------------------------------------------------------------
# Local server daemon (per-user)
# ---------------------------------------------------------------------------
service-install:
	$(SERVICE_SCRIPT) install

service-uninstall:
	$(SERVICE_SCRIPT) uninstall

service-restart:
	$(SERVICE_SCRIPT) restart

service-status:
	$(SERVICE_SCRIPT) status

service-logs:
	$(SERVICE_SCRIPT) logs
