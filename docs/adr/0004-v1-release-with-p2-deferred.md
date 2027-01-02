# 0004 — Rilis 1.0.0 setelah P0/P1, P2 ditunda

## Status
Accepted (2027-01-02)

## Context
Rencana awal menempatkan tiga fase sebelum `v1.0.0`: P0 audit keamanan/keandalan, P1 perapian engineering, dan P2 fitur operasional SSH (ProxyJump, import SSH config, timeout/cancellation). Pengguna kemudian memutuskan P0+P1 menjadi gerbang rilis `1.0.0`, sedangkan P2 masuk setelah `1.x`; Connection profiles dibuang dan Environment labels dipetakan ke Tag. Keputusan ini mengubah janji kompatibilitas publik dan menunda fitur yang sebelumnya dianggap bagian dari rencana rilis.

## Decision
Rilis `1.0.0` dipotong setelah P0 dan P1 selesai. P2 tidak menjadi syarat `1.0.0` dan boleh menyusul di rilis minor `1.x` tanpa melanggar kompatibilitas. Graduasi dari `0.2.0` ke `1.0.0` disetujui eksplisit oleh pengguna.

## Consequences
- Janji kompatibilitas API publik dimulai pada `1.0.0`; perubahan breaking publik setelahnya memerlukan bump MAJOR.
- Fitur operasional P2 (ProxyJump, import SSH config, timeout/cancellation) belum tersedia di `1.0.0`.
- Proses lock sengaja mengecualikan File Transfer dan Tunnel aktif yang tetap berjalan di background dengan handle SSH dan secret task di memori; risiko residual dicatat di `docs/security-audit.md`.
