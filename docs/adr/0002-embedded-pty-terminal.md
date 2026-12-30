# Terminal SSH di-embed di dalam TUI

## Context

Racktui adalah terminal UI dengan multi-tab sesi SSH, tunnel, dan file transfer. Pengguna mengharapkan pengalaman seperti Termius, tetapi berjalan penuh di terminal.

## Decision

Sesi SSH dijalankan sebagai PTY di dalam proses dan dirender oleh terminal emulator di dalam TUI (satu tab per sesi). Semua tombol saat terminal fokus diteruskan ke remote kecuali prefix `Ctrl+B` untuk kembali ke UI.

## Considered Options

- Spawn terminal eksternal (`$TERMINAL`): lebih sederhana, tetapi memutus multi-tab, status koneksi, mouse, dan alur lock yang memutus semua sesi.
- Hanya menjalankan `ssh` eksternal: kehilangan kontrol atas tunnel/transfer terintegrasi dan known host di Vault.

## Consequences

Aplikasi harus membawa emulator terminal sendiri dan menangani resize, scrollback, serta konflik shortcut. Kompleksitas ini diterima demi UX terpadu.
