CARGO ?= cargo
CONTAINER ?= docker
RUST_IMAGE ?= rust:1.89.0-bookworm
CARGO_DEB_VERSION ?= 3.8.0
DEB ?= $(firstword $(wildcard target/debian/racktui_*_*.deb))

.PHONY: all build release run test check fmt fmt-check clippy clean \
	deb deb-container deb-check deb-check-container help

all: build

build:
	$(CARGO) build --locked

release:
	$(CARGO) build --locked --release

run:
	$(CARGO) run --locked

test:
	$(CARGO) test --locked --all-targets

check:
	$(CARGO) check --locked --all-targets

fmt:
	$(CARGO) fmt --all

fmt-check:
	$(CARGO) fmt --all -- --check

clippy:
	$(CARGO) clippy --locked --all-targets -- -D warnings

clean:
	$(CARGO) clean

deb:
	@version=$$(cargo-deb --version 2>/dev/null || true); version=$${version##* }; \
	test "$$version" = "$(CARGO_DEB_VERSION)" || { echo "error: cargo-deb $(CARGO_DEB_VERSION) required (found: $${version:-not installed}); install with: cargo install cargo-deb --version $(CARGO_DEB_VERSION) --locked" >&2; exit 1; }
	$(CARGO) deb --locked --profile release
	@deb=$$(ls -t target/debian/racktui_*_*.deb 2>/dev/null | head -n 1); \
	test -n "$$deb" || { echo "error: no .deb produced in target/debian" >&2; exit 1; }; \
	python3 scripts/verify_deb.py "$$deb"

deb-container:
	$(CONTAINER) run --rm \
		--user "$$(id -u):$$(id -g)" \
		-e HOME=/tmp/home \
		-e CARGO_HOME=/tmp/cargo-home \
		-e CARGO_TARGET_DIR=/tmp/target \
		-v "$$(pwd):/src" -w /src \
		$(RUST_IMAGE) sh -euc '\
			mkdir -p "$$HOME" /tmp/tools target/debian; \
			cargo install cargo-deb --version $(CARGO_DEB_VERSION) --locked --root /tmp/tools; \
			PATH="/tmp/tools/bin:$$PATH" cargo deb --locked --profile release; \
			cp /tmp/target/debian/racktui_*.deb target/debian/'
	@deb=$$(ls -t target/debian/racktui_*_*.deb 2>/dev/null | head -n 1); \
	test -n "$$deb" || { echo "error: no .deb produced in target/debian" >&2; exit 1; }; \
	python3 scripts/verify_deb.py "$$deb"

deb-check:
	@test -n "$(DEB)" || { echo "error: no .deb found; run 'make deb' or 'make deb-container' first" >&2; exit 1; }
	@python3 scripts/verify_deb.py "$(DEB)"

deb-check-container:
	@test -n "$(DEB)" || { echo "error: no .deb found; run 'make deb' or 'make deb-container' first" >&2; exit 1; }
	@sh scripts/verify_deb_container.sh "$(DEB)"

help:
	@printf '%s\n' \
		'build             Build debug binary' \
		'release           Build optimized binary' \
		'run               Run Racktui' \
		'test              Run all tests' \
		'check             Type-check all targets' \
		'fmt               Format code' \
		'fmt-check         Check formatting' \
		'clippy            Run Clippy lints' \
		'clean             Remove build artifacts' \
		'deb               Build and verify .deb locally with cargo-deb (3.8.0)' \
		'deb-container     Build and verify .deb on Debian 12 baseline in a container' \
		'deb-check         Verify produced .deb metadata, contents, and CLI behavior' \
		'deb-check-container Run Debian tests and verify .deb installs/removes cleanly on Debian 12 and 13'
