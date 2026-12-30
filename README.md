# Racktui

Server management TUI dalam satu terminal: simpan akses server di **Vault** terenkripsi, lalu jalankan koneksi SSH, tunnel, dan transfer file tanpa berpindah aplikasi.

## Fitur

- **Vault** terenkripsi dalam satu file: Argon2id + XChaCha20-Poly1305, **Master Password** minimal 12 karakter, dan 10 **Backup Code** sekali pakai.
- Manajemen **Host**: folder, tag, filter/pencarian, password atau SSH key, dan verifikasi **Known Host**.
- Manajemen **Key**: generate atau import pasangan kunci SSH, reveal, dan copy public/private key.
- **Tunnel** SSH: local, remote, dan dynamic (SOCKS5), start/stop manual.
- **File Transfer** SFTP dengan pane lokal dan remote.
- Terminal SSH multi-tab di dalam TUI dengan prefix `Ctrl+B`.
- **Export**/**Import** Vault terenkripsi dengan passphrase terpisah.
- Auto-lock, single-instance lock, atomic write mode `0600`, dan pembersihan clipboard otomatis 2 menit setelah copy terakhir serta segera saat lock/keluar.

## Prasyarat

- Linux/Unix dengan terminal TTY (kode memakai API Unix).
- Toolchain Rust yang mendukung edition 2024 (Rust 1.85+).
- `make` opsional; semua target bisa dijalankan langsung dengan `cargo`.
- Compiler C untuk build dependency native (mis. `ring`).
- Untuk paket Debian: `cargo-deb` (target `deb`) atau Docker/Podman (target `deb-container`).

## Build dan Jalankan

```sh
make build
make run
```

Atau tanpa Make:

```sh
cargo build --locked
cargo run --locked
```

Binary debug ada di `target/debug/racktui`; build optimized dengan `make release` atau `cargo build --locked --release`.

### Target Make

| Target | Perintah | Keterangan |
|---|---|---|
| `build` | `cargo build --locked` | Build binary debug |
| `release` | `cargo build --locked --release` | Build binary optimized |
| `run` | `cargo run --locked` | Jalankan aplikasi |
| `test` | `cargo test --locked` | Jalankan semua test |
| `check` | `cargo check --locked --all-targets` | Type-check semua target |
| `fmt` | `cargo fmt --all` | Format kode |
| `fmt-check` | `cargo fmt --all -- --check` | Cek format tanpa mengubah file |
| `clippy` | `cargo clippy --locked --all-targets` | Jalankan lint Clippy |
| `clean` | `cargo clean` | Hapus artefak build |
| `deb` | `cargo deb --locked --release` | Build paket `.deb` lokal dengan `cargo-deb` |
| `deb-container` | container `rust:1.89.0-bookworm` | Build `.deb` di baseline Debian 12 |
| `deb-check` | `dpkg-deb` | Cek metadata dan isi binary `.deb` hasil build |
| `help` | — | Tampilkan daftar target |

### Paket Debian

```sh
make deb-container   # baseline Debian 12 (bookworm), cargo-deb 3.8.0
make deb-check       # cek .deb di target/debian/
```

Paket `.deb` ditulis ke `target/debian/racktui_<version>_<arch>.deb`. Lihat `docs/specs/0005-debian-package.md` untuk kontrak paket lengkap.

## Penggunaan

Saat pertama kali dijalankan, Racktui membuat Vault baru. Masukkan Master Password (minimal 12 karakter), lalu simpan 10 Backup Code yang ditampilkan—kode hanya ditampilkan sekali dan Master Password tidak bisa dipulihkan.

### Data dan Konfigurasi

Mengikuti direktori XDG (`ProjectDirs`):

| Lokasi | Isi |
|---|---|
| `~/.config/racktui/config.toml` | Konfigurasi aplikasi |
| `~/.local/share/racktui/vault` | File Vault terenkripsi |
| `~/.local/share/racktui/racktui.lock` | Lock single-instance |
| `~/.local/share/racktui/vault.bak-<timestamp>` | Backup Vault sebelum import |

Konfigurasi default (`config.toml`):

```toml
auto_lock_secs = 300
mouse = true
theme = "default"
```

- `auto_lock_secs`: detik idle sebelum Vault terkunci; `0` menonaktifkan auto-lock.
- `mouse`: aktif/nonaktifkan dukungan mouse.
- `theme`: `default`, `green`, `blue`, `magenta`, `yellow`, atau `mono`.

### Shortcut

Shortcut lengkap bisa dilihat kapan saja dengan `?` di dalam aplikasi.

- **Global:** `1`–`4` pindah modul, `Ctrl+L` lock, `p` ganti password, `Ctrl+E` export, `?` help, `q` quit.
- **Hosts:** `Enter` connect, `s` SFTP, `n` baru, `e` edit, `d` hapus, `f` folder, `/` filter, `r` reveal/rename, `y` copy password.
- **Keys:** `n` generate, `i` import, `r` reveal, `c` copy public, `y` copy private, `d` hapus.
- **Tunnels:** `Enter`/`Space` start/stop, `n` baru, `e` edit, `d` hapus.
- **Transfer:** `Tab` pane, `Enter` buka/transfer, `u` upload, `d` download, `m` mkdir, `r` rename, `x` hapus, `c` connect, `Esc` batal.
- **Terminal:** `Ctrl+B n`/`p` atau `1`–`9` pindah tab, `Ctrl+B u` kembali ke UI, `Ctrl+B q` tutup tab, `Ctrl+B l` lock.

## Testing dan Pengembangan

```sh
make test
make fmt-check
make clippy
```

Test integrasi ada di `tests/*_spec.rs` dan menguji public seam (`racktui::crypto`, `storage`, `domain`, `ssh`, `sftp`, `tunnel`, `clipboard`).

Dokumentasi proyek:

- `GLOSSARY.md` — istilah domain (Vault, Master Password, Host, Tunnel, dll.).
- `docs/specs/` — spesifikasi SDD beserta pemetaan test; perilaku baru dimulai dari spec dan failing test.
- `docs/adr/` — keputusan arsitektur (single encrypted Vault, embedded PTY, backup-code rotation).

## Keamanan

- Master Password tidak disimpan dan tidak dapat dipulihkan; Backup Code adalah satu-satunya jalur pemulihan.
- Vault ditulis atomik dengan permission `0600`; core dump dinonaktifkan.
- Saat Vault terkunci, semua sesi, tunnel, dan transfer diputus.
- Copy ke clipboard mencoba semua backend yang tersedia: Wayland (`wl-copy`), X11 (`xclip`/`xsel`), dan fallback OSC 52. Clipboard dibersihkan otomatis 2 menit setelah copy terakhir, atau segera saat Vault lock/aplikasi keluar. Timer berjalan selama aplikasi terbuka dan pembersihan menimpa isi clipboard aktif (trade-off yang disengaja).
- File Export tidak membawa Backup Code dan dienkripsi dengan passphrase terpisah.

## Lisensi

Apache-2.0.
