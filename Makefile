CARGO ?= cargo
CONTAINER ?= docker
RUST_IMAGE ?= rust:1.89.0-bookworm
CARGO_DEB_VERSION ?= 3.8.0

.PHONY: all build release run test check fmt fmt-check clippy clean \
	deb deb-container deb-check help

all: build

build:
	$(CARGO) build --locked

release:
	$(CARGO) build --locked --release

run:
	$(CARGO) run --locked

test:
	$(CARGO) test --locked

check:
	$(CARGO) check --locked --all-targets

fmt:
	$(CARGO) fmt --all

fmt-check:
	$(CARGO) fmt --all -- --check

clippy:
	$(CARGO) clippy --locked --all-targets

clean:
	$(CARGO) clean

deb:
	$(CARGO) deb --locked --release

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
			PATH="/tmp/tools/bin:$$PATH" cargo deb --locked --release; \
			cp /tmp/target/debian/racktui_*.deb target/debian/'

deb-check:
	@set -eu; \
	deb=$$(ls target/debian/racktui_*_*.deb 2>/dev/null | head -n 1); \
	test -n "$$deb" || { echo "error: no .deb found; run 'make deb' first" >&2; exit 1; }; \
	dpkg-deb --info "$$deb" >/dev/null; \
	dpkg-deb --contents "$$deb" | grep -q '\./usr/bin/racktui$$'; \
	echo "verified $$deb"

help:
	@printf '%s\n' \
		'build         Build debug binary' \
		'release       Build optimized binary' \
		'run           Run Racktui' \
		'test          Run all tests' \
		'check         Type-check all targets' \
		'fmt           Format code' \
		'fmt-check     Check formatting' \
		'clippy        Run Clippy lints' \
		'clean         Remove build artifacts' \
		'deb           Build .deb locally with cargo-deb' \
		'deb-container Build .deb on Debian 12 baseline in a container' \
		'deb-check     Verify produced .deb with dpkg-deb'
