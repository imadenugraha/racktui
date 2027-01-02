## Problem Statement

Racktui hanya bisa dijalankan dari source checkout dengan toolchain Rust. Pengguna Debian yang ingin memakai Vault, Host, Key, Tunnel, dan File Transfer tidak punya paket yang bisa di-install dengan `apt`/`dpkg`, tidak punya jaminan binary cocok dengan glibc Debian stabil, dan tidak punya metadata paket yang benar. Binary yang dibangun di host yang lebih baru (misalnya Ubuntu terbaru) juga bisa gagal jalan di Debian stabil karena simbol glibc yang lebih baru.

## Solution

Sediakan build Debian yang menghasilkan satu paket binary `.deb` yang reproducible dari dependency yang terkunci, dibangun di baseline Debian stabil, dan bisa di-install di Debian bersih tanpa toolchain Rust. Paket memasang `racktui` di PATH, menyertakan metadata Debian yang benar (nama, versi, maintainer, deskripsi, lisensi, dependency runtime), man page, dan copyright. Paket tidak membawa state pengguna: Vault, config, dan direktori data tetap dibuat aplikasi di XDG dirs saat pertama kali dipakai. Binary menyediakan `--version`/`-V` dan `--help`/`-h` yang berjalan non-interaktif tanpa membuka Vault atau terminal, sehingga paket bisa diuji sebagai black box.

## Requirements

- **DEBPKG-1**: The Debian package is built with pinned `cargo-deb` 3.8.0 from `[package.metadata.deb]` metadata, `--locked` dependency resolution, and the release profile on the Debian 12 (bookworm) baseline. Because `cargo-deb` 3.8.0 has no `--release` flag and defaults to the release profile, the build command uses `cargo deb --locked --profile release` (which passes `--release` to Cargo).
- **DEBPKG-2**: The build produces one native `.deb` named `racktui_<version>_<arch>.deb` for `amd64`/`arm64` with package name `racktui`, Debian version derived from the Cargo package version plus revision, matching architecture, valid maintainer, section `utils`, priority `optional`, useful short/extended description mentioning terminal server management and Vault, and Apache-2.0 license/copyright metadata.
- **DEBPKG-3**: Runtime `Depends` resolve on clean Debian from official repositories and include `libc6` and `libgcc-s1` matching the binary's ELF `NEEDED` libraries, with no dependency on OpenSSL, Rust/Cargo, build-only packages, or mandatory clipboard tools.
- **DEBPKG-4**: Package contents are limited to root-owned, non-setuid `/usr/bin/racktui` (0755), `/usr/share/man/man1/racktui.1.gz` (0644), `/usr/share/doc/racktui/copyright` (0644), and optional `/usr/share/doc/racktui/changelog.Debian.gz`; no config, Vault, keys, services, desktop entries, or maintainer scripts are installed.
- **DEBPKG-5**: The installed `racktui` binary handles `--version`/`-V` and `--help`/`-h` non-interactively without requiring a TTY or opening/creating Vault/XDG state; unknown arguments fail fast with a clear stderr error and non-zero exit code; reported version matches the Cargo package version.
- **DEBPKG-6**: The installed package installs and runs on clean Debian 12 (bookworm) and Debian 13 (trixie) with no extra packages beyond declared dependencies, preserves existing product behavior, and starts the first-run Vault setup screen in a PTY smoke run.
- **DEBPKG-7**: Removing or purging the package leaves pre-existing user XDG state (`~/.config/racktui/config.toml`, `~/.local/share/racktui/vault`, and other files under HOME) untouched and creates no user state during CLI/PTY checks.
- **DEBPKG-8**: Build entry points `make deb` and `make deb-container` automatically verify the produced `.deb` with `scripts/verify_deb.py` before succeeding, fail on broken artifacts, and keep separate `deb-check`/`deb-check-container` targets; `deb-container` builds in the documented Debian 12 baseline container.
- **DEBPKG-9**: `scripts/verify_deb.py` is a deterministic black-box artifact verifier that checks metadata, artifact filename, file list, modes/ownership, absence of setuid/config/Vault/maintainer scripts, optional changelog acceptance, ELF `NEEDED` libraries against `Depends`, and installed CLI behavior.
- **DEBPKG-10**: `scripts/verify_deb_container.sh` runs `cargo test --locked --all-targets` in a Debian 12 Rust container as a packaging prerequisite, validates artifact and installed metadata against independently sourced expectations from the Cargo manifest (version, revision, maintainer) and host architecture rather than values derived from the artifact itself, then verifies install/remove/purge/PTY/XDG behavior in clean bookworm and trixie containers.
- **DEBPKG-11**: Documentation and manifest prerequisites are accurate: README documents host `dpkg-deb` and Python 3.11+ needs for container verification, Docker/Podman and `cargo-deb` 3.8.0 requirements, Rust MSRV 1.89 with `rust-version = "1.89"` in `Cargo.toml`, and SPDX `Apache-2.0`; the packaged man page documents CLI flags, XDG paths, security, and shortcuts.
- **DEBPKG-12**: Existing Rust unit/integration specs keep passing on host and on Debian as a packaging prerequisite; packaging tests stay at the process/artifact seam (real CLI process, synthetic `.deb` fault cases through `verify_deb.py`, and container-script input/verification checks) rather than parsing Cargo source, raw roff, mocked build tool invocations, or fake container argument logging.

## User Stories

1. As a Debian user, I want to install Racktui from a `.deb` package so that I can use it without installing Rust or Cargo.
2. As a Debian user, I want `racktui` to be available on `PATH` after installation so that I can launch it from any terminal.
3. As a Debian user, I want runtime dependencies declared in the package metadata so that `apt install ./racktui_*.deb` resolves everything from Debian repositories.
4. As a Debian user, I want the package to work on Debian stable without depending on libraries from my build machine so that installation does not fail with GLIBC version errors.
5. As a Debian user, I want `racktui --version` to print `racktui <version>` and exit successfully without requiring a TTY or opening my Vault so that I can verify which version is installed.
6. As a Debian user, I want `racktui --help` to print concise usage and exit successfully without starting the TUI so that I can discover the command and where data is stored.
7. As a Debian user, I want invalid command-line arguments to fail fast with a clear message and non-zero exit code instead of launching the TUI so that scripts cannot accidentally start an interactive screen.
8. As a Debian user, I want the installed version to match the package version and Cargo package version so that version reporting is trustworthy.
9. As a Debian user, I want the package to install only root-owned system files (binary, man page, copyright) so that installation does not create or modify my user state.
10. As a Debian user, I want my Vault, Master Password data, Backup Codes state, config, and XDG directories to remain untouched after package removal or purge so that uninstalling never deletes my data.
11. As a Debian user, I want first launch of the installed binary to create XDG config/data only when the app needs them so that installation stays side-effect free.
12. As a Debian user, I want the installed binary to preserve existing behavior for Vault setup/unlock, Host/Key/Tunnel management, SFTP File Transfer, Export, and Import so that packaging does not fork the product.
13. As a Debian user, I want a man page installed for `racktui` that documents launch, CLI flags, XDG paths, config location, and where the Vault lives so that the package is discoverable without reading source code.
14. As a Debian user, I want the package to include the Apache-2.0 copyright/license text and correct maintainer metadata so that redistribution terms are clear.
15. As a Debian user, I want the package description to explain what Racktui is (terminal server management with encrypted Vault) so that `apt show racktui` is useful.
16. As a Debian user on arm64, I want the build process to produce an arm64 package on an arm64 Debian environment so that I am not limited to amd64.
17. As a Debian maintainer, I want a documented containerized Debian build entry point so that I can produce the same `.deb` without polluting my host.
18. As a Debian maintainer, I want the build to use the locked dependency graph and release profile so that builds are repeatable and do not silently upgrade crates.
19. As a Debian maintainer, I want the build to fail if the package is missing the binary, man page, copyright, or required metadata so that broken packages are caught before distribution.
20. As a Debian maintainer, I want the build baseline to be Debian 12 (bookworm) glibc while the package is verified on Debian 12 and Debian 13 (trixie) so that compatibility is proven, not assumed.
21. As a Debian maintainer, I want a single black-box verification seam that installs the produced `.deb` in clean Debian containers and checks metadata, files, CLI behavior, TUI startup, and removal behavior so that packaging regressions are caught without testing internal build details.
22. As a CI or release operator, I want the produced package filename to follow Debian convention (`racktui_<version>_<arch>.deb`) so that artifacts are predictable.
23. As a CI or release operator, I want package checks to run existing unit/integration tests on Debian as a prerequisite so that packaging never hides failing product behavior.
24. As a developer, I want local `cargo build`/`cargo test` workflows to keep working unchanged so that adding Debian packaging does not slow down or complicate normal development.
25. As a developer, I want the packaging tool to be pinned/declared so that local builds and CI produce the same package layout.
26. As a security-conscious user, I want the package to have no setuid bits or background services so that installing Racktui does not add a persistent privileged surface.
27. As a security-conscious user, I want the package to install no default Vault, config, keys, or SSH material so that no placeholder secrets ship on disk.

## Implementation Decisions

- Packaging uses `cargo-deb` metadata in the Cargo package manifest and a single build command with `--locked` and `--profile release`; native `debian/rules`/`dh-cargo` packaging is not used because the project has no distro-specific build steps and one manifest avoids drift. `cargo-deb` 3.8.0 has no `--release` CLI flag (its default profile is release); `--profile release` selects that profile explicitly and makes cargo-deb invoke `cargo build --release`.
- Package identity: binary package `racktui`, section `utils`, priority `optional`, maintainer derived from package metadata, homepage omitted if no verified URL exists, and Debian version derived from the Cargo package version with a packaging revision suffix.
- Cargo metadata is corrected so Debian metadata is valid: SPDX license becomes `Apache-2.0`, the package has a short description and extended description, and the license text is supplied with the package.
- Package contents are limited to the compiled `racktui` binary under `/usr/bin`, a man page, and `/usr/share/doc/racktui/copyright` (plus changelog if tooling emits one). No config, Vault, sample keys, desktop entries, or maintainer scripts are installed.
- Runtime dependency metadata is derived from actual binary linkage (`$auto`/inspection) and must resolve on clean Debian from the official repositories; expected linkage is glibc/libm (`libc6`) and `libgcc-s1`, with no dependency on OpenSSL, a Rust toolchain, or build-only libraries.
- Build baseline is Debian 12 (bookworm) with Rust 1.89 (`Cargo.toml` sets `rust-version = "1.89"`), `build-essential`, and a pinned `cargo-deb` 3.8.0; artifacts are built inside a Debian container so the resulting binary only requires bookworm-era glibc symbols. README documents the host prerequisites including `dpkg-deb`, Python 3.11+, Docker/Podman, and network access for container verification.
- Supported package architectures are native builds for `amd64` and `arm64`; cross-compilation from amd64 to arm64 is not required for the first implementation.
- CLI entry point recognizes `--version`/`-V` and `--help`/`-h` before initializing the TUI or touching the Vault; unknown arguments print usage to stderr and exit non-zero. Version output uses the Cargo package version as the single source of truth.
- Removal/purge behavior relies on Debian's normal file removal only; there are no postinst/prerm/postrm scripts that touch user XDG directories or Vault files.
- The build entry points verify the produced package before succeeding: `make deb` and `make deb-container` run `scripts/verify_deb.py` automatically (metadata fields, file list/modes, absence of setuid bits, optional changelog allowance, binary/man page/copyright, ELF dependencies, CLI behavior); separate `deb-check`/`deb-check-container` targets remain. `scripts/verify_deb_container.sh` additionally runs the existing Rust test suite on Debian 12 before container install/purge checks and validates package/installed metadata against independent expectations read from the Cargo manifest and host architecture. The repository documents the Debian build prerequisites, command, artifact naming, and clean-container verification procedure.
- Existing application modules (`crypto`, `storage`, `domain`, `ssh`, `sftp`, `tunnel`, TUI modules) are not refactored for packaging; only the minimal CLI argument handling before TUI startup is added.

## Testing Decisions

- A good test verifies external behavior through a public seam, not internal build structure: package metadata and installed file behavior matter, not how cargo-deb was invoked internally.
- Acceptance runs at the highest seam: the produced `.deb` installed into a clean Debian container. Container verification runs the existing Rust tests on Debian 12 first, then inspects the package and installed files/metadata against independent manifest expectations, runs `apt-get install ./...deb`, the installed `racktui` executable, PTY startup, and remove/purge commands.
- Supporting automated tests stay at external seams: real CLI process behavior in `tests/specs/cli_spec.rs`; synthetic `.deb` fixtures exercising pass/fault cases through `scripts/verify_deb.py` (including optional changelog, wrong metadata/version/maintainer/architecture, file/perm/ELF dependencies); and container-script input/independent-expectation checks before any container engine runs. Tests do not parse Cargo source declarations, raw roff source, mocked cargo/make command lines, or fake container-engine argument logs.
- Packaging verification covers:
  - package metadata matches expected name/version/architecture/maintainer/license/description/dependencies;
  - package contains the binary in `/usr/bin`, man page, copyright, no setuid bits, no Vault/config files;
  - `racktui --version` and `--help` succeed non-interactively without creating XDG state;
  - a PTY smoke run starts the TUI and shows the first-run setup screen in a clean XDG/HOME environment;
  - removing/purging the package leaves pre-existing XDG Vault/config files untouched;
  - install succeeds on clean Debian 12 (bookworm) and Debian 13 (trixie) containers with no extra packages beyond declared dependencies.
- Existing Rust unit/integration specs for Vault, Storage, Domain, and SSH/SFTP/Tunnel boundary remain the prior art and must keep passing on Debian during packaging verification.
- CLI flags are tested through the installed binary (process seam), not by unit-testing an internal argument parser; this keeps the test valid if the parser implementation changes.
- Packaging checks are deterministic and scriptable, suitable for a local container run and a CI job; flaky network-dependent steps are limited to package/crate/image download setup and apt repository access.

## Test Mapping

- `version_flags_print_package_version_without_touching_xdg_state`, `help_flags_print_usage_and_paths_without_touching_xdg_state`, `unknown_arguments_fail_fast_without_touching_xdg_state` (`tests/specs/cli_spec.rs`) — DEBPKG-5.
- `valid_deb_artifact_passes_black_box_verification` (`tests/specs/debian_package_spec.rs`) — DEBPKG-2, DEBPKG-3, DEBPKG-4, DEBPKG-9 (valid synthetic artifact via `verify_deb.py` with fixture manifest).
- `optional_changelog_is_accepted_by_verifier` (`tests/specs/debian_package_spec.rs`) — DEBPKG-4, DEBPKG-9 (optional `changelog.Debian.gz` accepted).
- `invalid_deb_artifacts_are_rejected_by_black_box_verifier` (`tests/specs/debian_package_spec.rs`) — DEBPKG-2, DEBPKG-3, DEBPKG-4, DEBPKG-5, DEBPKG-9 (fault cases: metadata fields/version/maintainer/architecture/description/depends (including forbidden clipboard-tool dependency)/filename, missing files, modes/ownership/setuid, unexpected config/Vault/dirs, maintainer scripts, runtime version output).
- `verifier_checks_elf_needed_libraries_against_declared_depends` (`tests/specs/debian_package_spec.rs`) — DEBPKG-3, DEBPKG-9 (ELF `NEEDED` vs `Depends`, forbidden OpenSSL/unknown libraries).
- `container_verifier_validates_manifest_expectations_before_starting_engine` (`tests/specs/debian_package_spec.rs`) — DEBPKG-10 (independent manifest expectations and input rejection before engine start).
- `make deb-check-container` / `scripts/verify_deb_container.sh` (process-level verification command) — DEBPKG-6, DEBPKG-7, DEBPKG-10, DEBPKG-12 (runs `cargo test --locked --all-targets` on Debian 12 Rust baseline, validates artifact/installed metadata against manifest-derived expectations, installs on `debian:bookworm` and `debian:trixie`, checks files/CLI/PTY/XDG preservation/remove/purge).
- `make deb-container` / `make deb-check` (process-level build/verification commands) — DEBPKG-1, DEBPKG-2, DEBPKG-4, DEBPKG-8, DEBPKG-9, DEBPKG-11 (builds release `.deb` on `rust:1.89.0-bookworm`, automatically runs `verify_deb.py`; `make deb` uses pinned `cargo-deb` 3.8.0 and `--profile release`).
- `cargo test --locked --all-targets` (host and Debian 12 baseline via container verifier) — DEBPKG-12, and all existing vault/storage/domain/SSH product specs preserve behavior.
- README prerequisites and `racktui.1` inspection plus `verify_deb.py` man-page/content assertions — DEBPKG-11 (Rust 1.89 MSRV/`rust-version`, host `dpkg-deb`/Python requirements, Apache-2.0, CLI/XDG/security/shortcuts documentation).

## Out of Scope

- Hosting an apt repository, package signing/GPG keys, uploads to Debian archive, or `debian/` source package maintenance.
- Snap, Flatpak, AppImage, RPM, Arch, or Windows/macOS packaging.
- Cross-compiling arm64 artifacts from an amd64 host.
- Auto-update, systemd user services, desktop entries, and shell completions beyond `--version`/`--help`.
- Application feature changes or UI redesign unrelated to CLI packaging flags.
- Bit-for-bit reproducible build guarantees across different machines/timestamps.
- Lintian-clean pedantry beyond package metadata, man page, copyright, and install/remove correctness.

## Further Notes

- Current development host is not Debian, so a Debian container is the source of truth for glibc compatibility; a host-built binary cannot be the acceptance artifact.
- Terms follow `GLOSSARY.md` (Vault, Master Password, Backup Code, Host, Key, Tunnel, File Transfer, Export, Import) and ADRs for single encrypted Vault, embedded PTY, and backup-code rotation remain unchanged.
- The highest test seam is the installed package in a clean Debian environment; if a lower seam is ever added for CLI parsing, it must still exercise the real argument-to-output process behavior.
