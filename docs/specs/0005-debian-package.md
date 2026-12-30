## Problem Statement

Racktui hanya bisa dijalankan dari source checkout dengan toolchain Rust. Pengguna Debian yang ingin memakai Vault, Host, Key, Tunnel, dan File Transfer tidak punya paket yang bisa di-install dengan `apt`/`dpkg`, tidak punya jaminan binary cocok dengan glibc Debian stabil, dan tidak punya metadata paket yang benar. Binary yang dibangun di host yang lebih baru (misalnya Ubuntu terbaru) juga bisa gagal jalan di Debian stabil karena simbol glibc yang lebih baru.

## Solution

Sediakan build Debian yang menghasilkan satu paket binary `.deb` yang reproducible dari dependency yang terkunci, dibangun di baseline Debian stabil, dan bisa di-install di Debian bersih tanpa toolchain Rust. Paket memasang `racktui` di PATH, menyertakan metadata Debian yang benar (nama, versi, maintainer, deskripsi, lisensi, dependency runtime), man page, dan copyright. Paket tidak membawa state pengguna: Vault, config, dan direktori data tetap dibuat aplikasi di XDG dirs saat pertama kali dipakai. Binary menyediakan `--version`/`-V` dan `--help`/`-h` yang berjalan non-interaktif tanpa membuka Vault atau terminal, sehingga paket bisa diuji sebagai black box.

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

- Packaging uses `cargo-deb` metadata in the Cargo package manifest and a single build command with `--locked` and `--release`; native `debian/rules`/`dh-cargo` packaging is not used because the project has no distro-specific build steps and one manifest avoids drift.
- Package identity: binary package `racktui`, section `utils`, priority `optional`, maintainer derived from package metadata, homepage omitted if no verified URL exists, and Debian version derived from the Cargo package version with a packaging revision suffix.
- Cargo metadata is corrected so Debian metadata is valid: SPDX license becomes `Apache-2.0`, the package has a short description and extended description, and the license text is supplied with the package.
- Package contents are limited to the compiled `racktui` binary under `/usr/bin`, a man page, and `/usr/share/doc/racktui/copyright` (plus changelog if tooling emits one). No config, Vault, sample keys, desktop entries, or maintainer scripts are installed.
- Runtime dependency metadata is derived from actual binary linkage (`$auto`/inspection) and must resolve on clean Debian from the official repositories; expected linkage is glibc/libm (`libc6`) and `libgcc-s1`, with no dependency on OpenSSL, a Rust toolchain, or build-only libraries.
- Build baseline is Debian 12 (bookworm) with a Rust toolchain new enough for edition 2024 (at least 1.89), `build-essential`, and a pinned `cargo-deb`; artifacts are built inside a Debian container so the resulting binary only requires bookworm-era glibc symbols.
- Supported package architectures are native builds for `amd64` and `arm64`; cross-compilation from amd64 to arm64 is not required for the first implementation.
- CLI entry point recognizes `--version`/`-V` and `--help`/`-h` before initializing the TUI or touching the Vault; unknown arguments print usage to stderr and exit non-zero. Version output uses the Cargo package version as the single source of truth.
- Removal/purge behavior relies on Debian's normal file removal only; there are no postinst/prerm/postrm scripts that touch user XDG directories or Vault files.
- The build entry point verifies the produced package before publishing it: metadata fields, file list, file modes, absence of setuid bits, and presence of binary/man page/copyright. The repository documents the Debian build prerequisites, command, artifact naming, and clean-container verification procedure.
- Existing application modules (`crypto`, `storage`, `domain`, `ssh`, `sftp`, `tunnel`, TUI modules) are not refactored for packaging; only the minimal CLI argument handling before TUI startup is added.

## Testing Decisions

- A good test verifies external behavior through a public seam, not internal build structure: package metadata and installed file behavior matter, not how cargo-deb was invoked internally.
- One highest seam is used: the produced `.deb` installed into a clean Debian container. Tests run against the installed package using `dpkg-deb` inspection, `apt-get install ./...deb` (or `dpkg -i` plus dependency resolution), the installed `racktui` executable, and purge/remove commands.
- Packaging verification covers:
  - package metadata matches expected name/version/architecture/maintainer/license/description/dependencies;
  - package contains the binary in `/usr/bin`, man page, copyright, no setuid bits, no Vault/config files;
  - `racktui --version` and `--help` succeed non-interactively without creating XDG state;
  - a PTY smoke run starts the TUI and shows the first-run setup screen in a clean XDG/HOME environment;
  - removing/purging the package leaves pre-existing XDG Vault/config files untouched;
  - install succeeds on clean Debian 12 (bookworm) and Debian 13 (trixie) containers with no extra packages beyond declared dependencies.
- Existing Rust unit/integration specs for Vault, Storage, Domain, and SSH/SFTP/Tunnel boundary remain the prior art and must keep passing on Debian during packaging verification.
- CLI flags are tested through the installed binary (process seam), not by unit-testing an internal argument parser; this keeps the test valid if the parser implementation changes.
- Packaging checks are deterministic and scriptable, suitable for a local container run and a CI job; flaky network-dependent steps are limited to package/crate download setup.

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
