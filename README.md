# Racktui

```text
 ____       _      ____   _  __  _____   _   _   ___
|  _ \     / \    / ___| | |/ / |_   _| | | | | |_ _|
| |_) |   / _ \  | |     | ' /    | |   | | | |  | |
|  _ <   / ___ \ | |___  | . \    | |   | |_| |  | |
|_| \_\ /_/   \_\  \____| |_|\_\   |_|    \___/  |___|
```

[![Architecture diagram](https://gitdiagram.com/diagram-badge.svg)](https://gitdiagram.com/imadenugraha/racktui?utm_source=readme&utm_medium=badge)

Server management TUI dalam satu terminal: simpan akses server di **Vault** terenkripsi, lalu jalankan koneksi SSH, tunnel, dan transfer file tanpa berpindah aplikasi.

## Filosofi

Racktui diciptakan sebagai tools pribadi untuk mengelola server tanpa menyerahkan akses ke pihak ketiga. Layanan server management berbayar maupun gratis tidak lagi menjamin bagaimana data akses server diambil, diproses, atau disimpan; karena itu seluruh **Host**, **Key**, **Tunnel**, dan data terkait disimpan di **Vault** terenkripsi lokal, tanpa ketergantungan pada penyimpanan atau pengambilan data oleh pihak ketiga.

## Fitur

- **Vault** terenkripsi dalam satu file: Argon2id + XChaCha20-Poly1305, **Master Password** minimal 12 karakter, dan 10 **Backup Code** sekali pakai.
- Manajemen **Host**: folder, tag, filter/pencarian, password atau SSH key, dan verifikasi **Known Host**.
- Manajemen **Key**: generate atau import pasangan kunci SSH, reveal, dan copy public/private key.
- **Tunnel** SSH: local, remote, dan dynamic (SOCKS5), start/stop manual.
- **File Transfer** SFTP dengan pane lokal dan remote, plus disconnect manual (`Ctrl+D` atau tombol `Disconnect`).
- Terminal SSH multi-tab di dalam TUI: tab `UI` di top bar (klik atau `Ctrl+B u`) untuk kembali ke UI, tab terminal tetap terbuka saat sesi disconnect; drag mouse untuk **Terminal Selection** yang otomatis tersalin ke clipboard.
- **Export**/**Import** Vault terenkripsi dengan passphrase terpisah.
- **Backup Code** tampil di kartu tercenter; kode bisa dipilih, dicopy satu per satu (`c`) atau semua (`a`), dengan auto-clear clipboard 2 menit.
- Auto-lock, single-instance lock, atomic write mode `0600`, dan pembersihan clipboard otomatis 2 menit setelah copy terakhir serta segera saat lock/keluar.

## Prasyarat

- Linux/Unix dengan terminal TTY (kode memakai API Unix).
- Toolchain Rust 1.89+ (`Cargo.toml` menetapkan `rust-version = "1.89"` untuk edition 2024).
- `make` opsional; semua target bisa dijalankan langsung dengan `cargo`.
- Compiler C untuk build dependency native (mis. `ring`).
- Untuk paket Debian:
  - `make deb`: `cargo-deb` 3.8.0 di host dan Python 3.11+ (verifikasi `.deb` otomatis dipanggil).
  - `make deb-container`: Docker atau Podman dengan akses jaringan untuk image `rust:1.89.0-bookworm` dan crate, plus Python 3.11+ untuk verifikasi otomatis.
  - `make deb-check`: Python 3.11+.
  - `make deb-check-container` / `scripts/verify_deb_container.sh`: Docker atau Podman, `dpkg-deb` (paket `dpkg`) di host, Python 3.11+, serta akses jaringan untuk image, repository Debian, dan crate Rust.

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
| `test` | `cargo test --locked --all-targets` | Jalankan semua test |
| `check` | `cargo check --locked --all-targets` | Type-check semua target |
| `fmt` | `cargo fmt --all` | Format kode |
| `fmt-check` | `cargo fmt --all -- --check` | Cek format tanpa mengubah file |
| `clippy` | `cargo clippy --locked --all-targets -- -D warnings` | Jalankan lint Clippy tanpa warning |
| `clean` | `cargo clean` | Hapus artefak build |
| `deb` | `cargo deb --locked --profile release` + `verify_deb.py` | Build dan verifikasi `.deb` lokal dengan `cargo-deb` 3.8.0 |
| `deb-container` | container `rust:1.89.0-bookworm` + `verify_deb.py` | Build dan verifikasi `.deb` di baseline Debian 12 |
| `deb-check` | `scripts/verify_deb.py` | Verifikasi black-box metadata, isi, permission, dan CLI `.deb` |
| `deb-check-container` | `scripts/verify_deb_container.sh` | Jalankan Rust tests di Debian 12, lalu install/uji/purge `.deb` di `debian:bookworm` dan `debian:trixie` |
| `help` | — | Tampilkan daftar target |

### Paket Debian

Paket dibangun dari `[package.metadata.deb]` dengan `cargo-deb` 3.8.0, dependency terkunci (`--locked`), dan profil release pada baseline Debian 12 (bookworm) agar binary hanya memakai simbol glibc bookworm. `cargo-deb` 3.8.0 tidak menerima flag `--release`; profil release adalah default dan dipilih eksplisit lewat `--profile release` (yang menghasilkan build `cargo --release`).

```sh
make deb-container        # baseline Debian 12: rust:1.89.0-bookworm, cargo-deb 3.8.0
make deb-check            # verifikasi artefak .deb tanpa Docker
make deb-check-container  # uji install/CLI/PTY/purge di debian:bookworm + debian:trixie
```

Artefak ditulis ke `target/debian/racktui_<version>_<arch>.deb` (native `amd64` atau `arm64`); `<version>` adalah versi Debian termasuk revisi, contoh `racktui_1.0.0-1_amd64.deb`. `make deb` dan `make deb-container` menjalankan `scripts/verify_deb.py` otomatis dan gagal bila paket rusak; target `deb-check`/`deb-check-container` tetap tersedia untuk memeriksa artefak yang sudah ada. `make deb` membutuhkan `cargo-deb` 3.8.0 dan Python 3.11+ di host serta menolak versi lain; `make deb-container` membutuhkan Docker/Podman, Python 3.11+, dan jaringan, lalu menginstal `cargo-deb` 3.8.0 yang di-pin di dalam container. `make deb-check-container` membutuhkan `dpkg-deb` di host (untuk pemeriksaan artefak), Python 3.11+, serta Docker/Podman dan jaringan; script container menjalankan `cargo test --locked --all-targets` di Debian 12 (`rust:1.89.0-bookworm`) lebih dulu, lalu memeriksa metadata/isi paket terhadap nilai yang dibaca dari `Cargo.toml` dan menguji install/CLI/PTY/remove/purge di `debian:bookworm` dan `debian:trixie`. Jika memakai Podman, jalankan `make CONTAINER=podman deb-container` atau `make CONTAINER=podman deb-check-container`; script container juga mendeteksi Docker/Podman otomatis dan gagal dengan pesan jelas bila keduanya tidak tersedia.

Install di Debian; `apt install` menyelesaikan dependency runtime (`libc6`, `libgcc-s1`):

```sh
sudo apt install ./target/debian/racktui_1.0.0-1_amd64.deb
racktui --version
racktui --help
man racktui
```

Paket hanya memasang `/usr/bin/racktui`, `/usr/share/man/man1/racktui.1.gz`, dan `/usr/share/doc/racktui/copyright` (opsional `changelog.Debian.gz` bila tooling menghasilkannya). Paket tidak membawa config, Vault, key, service, atau maintainer script dan tidak memasang bit setuid. `apt remove`/`apt purge` tidak membuat, mengubah, atau menghapus state pengguna di `~/.config/racktui/config.toml` dan `~/.local/share/racktui/vault`.

`make deb-check` menjalankan `scripts/verify_deb.py`: memeriksa field metadata (`Package`, `Version`, `Architecture`, `Maintainer`, `Section`, `Priority`, `Description`, `Depends` termasuk `libc6` dan `libgcc-s1`), nama artefak `racktui_<version>_<arch>.deb`, isi paket (termasuk `changelog.Debian.gz` opsional), mode/owner root untuk file dan direktori (755, tanpa setuid/setgid), ketiadaan config/Vault/maintainer script, library `NEEDED` binary terhadap `Depends` (tanpa OpenSSL/Rust), serta perilaku `racktui --version`/`--help` tanpa TTY dan tanpa membuat direktori XDG. `make deb-check-container` menjalankan `scripts/verify_deb_container.sh`: pertama menjalankan `cargo test --locked --all-targets` di Debian 12 (`rust:1.89.0-bookworm`), memverifikasi `.deb` terhadap `Cargo.toml` sebagai sumber ekspektasi independen (versi, revisi, maintainer) plus arsitektur host, lalu di container bersih `debian:bookworm` dan `debian:trixie`: `apt-get install` dari repository resmi, cek metadata terpasang/isi/permission, uji CLI tanpa TTY dengan HOME/XDG pengguna yang sudah ada, PTY smoke run sampai layar setup `Create your vault`, lalu `apt-get remove` dan `apt-get purge` serta memastikan file state XDG pengguna (`~/.config/racktui/config.toml`, `~/.local/share/racktui/vault`, sentinel) tetap utuh.

### GitHub Releases

Push tag yang cocok dengan versi `Cargo.toml` (contoh `v1.0.0` untuk versi `1.0.0`) untuk memicu workflow Release. Workflow membangun binary release, membungkusnya menjadi `racktui-v1.0.0-<target>.tar.gz` yang berisi binary `racktui`, mengunggahnya sebagai artifact workflow, lalu melampirkannya ke GitHub Release. Tag yang tidak cocok dengan versi package akan gagal sebelum build. Release juga bisa dijalankan manual lewat `workflow_dispatch` dengan input tag yang sudah ada. Workflow hanya memakai `contents: write` di job publish, action di-pin full SHA, dan tidak memakai `pull_request_target` atau secret repositori.

### CI dan Dependency Security

Workflow `.github/workflows/ci.yml` menjalankan `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets -- -D warnings`, dan `cargo test --locked --all-targets` pada Rust 1.89.0 untuk setiap pull request, push ke `master`, dan `workflow_dispatch`.

Workflow `.github/workflows/security-advisory.yml` menjalankan `cargo-deny` 0.22.3 (`advisories`, `bans`, `sources`; lisensi belum dicek) terhadap `Cargo.lock` sesuai kebijakan `deny.toml` pada pull request, push ke `master`, jadwal harian, dan `workflow_dispatch`. Reproduksi lokal:

```sh
cargo install cargo-deny --version 0.22.3 --locked --force
cargo deny check advisories bans sources
```

Detail kebijakan dan workflow ada di `docs/security-advisory.md`.

### CLI

- `racktui` tanpa argumen menjalankan TUI (butuh TTY).
- `racktui --version` / `racktui -V` mencetak `racktui <version>` ke stdout lalu keluar 0.
- `racktui --help` / `racktui -h` mencetak penggunaan singkat, flag CLI, path XDG config, dan path Vault lalu keluar 0.
- Argumen tidak dikenal mencetak error dan usage singkat ke stderr lalu keluar non-zero.

Mode CLI berjalan tanpa TTY dan tanpa menginisialisasi terminal atau membuat/membuka Vault dan direktori XDG.

## Penggunaan

Saat pertama kali dijalankan, Racktui membuat Vault baru. Masukkan Master Password (minimal 12 karakter) lewat keyboard, Ctrl+V/clipboard, atau Generate password kuat, lalu simpan 10 Backup Code yang ditampilkan di kartu tercenter—kode hanya ditampilkan sekali, bisa dicopy per kode (`c`) atau semua (`a`), dan Master Password tidak bisa dipulihkan.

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
theme = "github-dark"
```

- `auto_lock_secs`: detik idle sebelum Vault terkunci; `0` menonaktifkan auto-lock.
- `mouse`: aktif/nonaktifkan dukungan mouse.
- `theme`: pilih `github-dark` (default) atau `github-white`; detail di bagian [Tema](#tema).

### Tema

Racktui menyediakan dua palet warna RGB eksplisit agar kontras UI tidak bergantung pada tema terminal:

| Tema | Cocok untuk terminal | Palet utama |
|---|---|---|
| `github-dark` (default) | gelap | background `#0D1117`, surface `#161B22`, border `#30363D`, teks `#E6EDF3`, muted `#8B949E`, aksen `#58A6FF` |
| `github-white` | terang | background `#FFFFFF`, surface `#F6F8FA`, border `#D0D7DE`, teks `#1F2328`, muted `#57606A`, aksen `#0969DA` |

Contoh mengganti tema di `~/.config/racktui/config.toml`:

```toml
theme = "github-white"
```

- Tema berlaku untuk top bar, panel, form/modal, status bar, Backup Code card, banner sesi terminal, dan default warna Terminal View.
- Nilai `theme` yang tidak dikenal atau nilai lama seperti `default`/`green` jatuh ke `github-dark`.
- Restart Racktui setelah mengubah `config.toml` agar tema baru terbaca.
- Kontras teks utama dan kontrol pada kedua tema memenuhi WCAG AA (≥ 4.5:1).

### Shortcut

Shortcut lengkap bisa dilihat kapan saja dengan `?` di dalam aplikasi.

- **Global:** `1`–`4` pindah modul, `Ctrl+L` lock, `p` ganti password, `Ctrl+E` export, `?` help, `q` quit.
- **Master Password:** ketik langsung, `Ctrl+V` atau tombol `Paste [Ctrl+V]` untuk tempel dari clipboard, `Ctrl+G` atau `Generate [Ctrl+G]` password kuat 20 karakter, `Ctrl+Y` atau `Copy [Ctrl+Y]` hasil generate, `Ctrl+B` `Use backup code [Ctrl+B]`, `Ctrl+I` `Import vault [Ctrl+I]`, `Ctrl+Q` `Quit [Ctrl+Q]`; Enter tidak pernah mengonfirmasi delete/trust, hanya `y`/`Y`.
- **Change Password:** `p` membuka overlay; tombol `Paste [Ctrl+V]`, `Generate [Ctrl+G]`, `Copy [Ctrl+Y]` dengan shortcut yang sama, `Enter` lanjut, `Esc` batal.
- **Form:** kolom teks/password (termasuk address Host) menerima `Ctrl+V`, terminal paste `Ctrl+Shift+V`, atau tombol `Paste [Ctrl+V]`.
- **Hosts:** `Enter` connect, `s` SFTP, `n` baru, `e` edit, `d` hapus, `f` folder, `/` filter, `r` reveal/rename, `y` copy password.
- **Keys:** `n` generate, `i` import, `r` reveal, `c` copy public, `y` copy private, `d` hapus.
- **Tunnels:** `Enter`/`Space` start/stop, `n` baru, `e` edit, `d` hapus.
- **Transfer:** `Tab` pane, `Enter` buka/transfer, `u` upload, `d` download, `m` mkdir, `r` rename, `x` hapus, `c` connect, `Ctrl+D`/tombol `Disconnect` putus SFTP, `Esc` batal.
- **Terminal:** drag mouse kiri melintasi teks yang terlihat untuk membuat **Terminal Selection**; teks tersalin otomatis saat tombol dilepas lewat clipboard service (hapus otomatis 2 menit). Paste lewat paste native terminal (`Ctrl+Shift+V`/menu paste); `Ctrl+V` tetap dikirim ke shell remote. `Ctrl+B n`/`p` atau `1`–`9` pindah tab, `Ctrl+B u` atau klik tab `UI` di top bar kembali ke UI, `Ctrl+B q` tutup tab, `Ctrl+B l` lock. Disconnect tidak otomatis kembali ke UI; tab tetap di terminal view dengan banner sesi tertutup.

## Testing dan Pengembangan

```sh
make test
make fmt-check
make clippy
```

Test integrasi ada di `tests/specs/*_spec.rs` dan menguji public seam (`racktui::crypto`, `storage`, `domain`, `ssh`, `sftp`, `tunnel`, `clipboard`, `app`, `forms`, `ui_events`).

Dokumentasi proyek:

- `AGENTS.md` — arsitektur saat ini, metode development, serta aturan Semantic Versioning dan changelog.
- `CHANGELOG.md` — catatan seluruh perubahan setelah versi `0.1.0`.
- `GLOSSARY.md` — istilah domain (Vault, Master Password, Host, Tunnel, dll.).
- `docs/specs/` — spesifikasi SDD beserta pemetaan test; perilaku baru dimulai dari spec dan failing test.
- `docs/adr/` — keputusan arsitektur (single encrypted Vault, embedded PTY, backup-code rotation).

## Keamanan

- Master Password tidak disimpan dan tidak dapat dipulihkan; Backup Code adalah satu-satunya jalur pemulihan.
- Saat Vault terkunci, kunci Vault dihapus dari memori, sesi terminal SSH dan koneksi yang belum selesai diputus, prompt Host Key ditolak, dan clipboard dibersihkan. **File Transfer** dan **Tunnel** yang sudah aktif tetap berjalan di background sampai unlock berikutnya atau aplikasi keluar; layar lock menampilkan indikator `background active` dan hasilnya ditahan sampai unlock. Ini adalah risiko residual yang diterima (handle SSH dan secret task tersebut tetap di memori saat terkunci).
- Vault key di-`mlock` dengan gagal tertutup bila `mlock` gagal; salinan secret milik aplikasi di-zeroize saat drop. Known Host diverifikasi per `address:port:key_type`.
- Vault ditulis ke temp unik `0600`, di-fsync, di-rename atomik, lalu direktori di-fsync; file Vault yang rusak/versi tak didukung gagal jelas dan tidak pernah ditimpa.
- Copy ke clipboard mencoba semua backend yang tersedia: Wayland (`wl-copy`), X11 (`xclip`/`xsel`), dan fallback OSC 52. Operasi copy/clear berjalan di background sehingga backend yang lambat/menggantung tidak membekukan input keyboard; timer 2 menit dimulai saat copy diminta, dan clipboard dibersihkan otomatis 2 menit setelah copy terakhir atau segera saat Vault lock/aplikasi keluar. Timer berjalan selama aplikasi terbuka dan pembersihan menimpa isi clipboard aktif (trade-off yang disengaja). **Terminal Selection** mengikuti lifecycle yang sama; paste ke terminal dibungkus bracketed paste (`ESC[200~`/`ESC[201~`) bila shell remote mengaktifkannya agar teks multi-baris tidak langsung dieksekusi.
- File Export tidak membawa Backup Code dan dienkripsi dengan passphrase terpisah.

## Lisensi

Apache-2.0.
