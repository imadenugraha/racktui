# Satu file Vault terenkripsi

## Context

Semua data Racktui (host, folder, tag, key, tunnel, known host) harus tidak terbaca saat laptop terkena malware selama aplikasi tidak berjalan, tetapi tetap mudah dipindah lewat Export/Import. Metadata tentang isi vault (jumlah host, nama folder) tidak boleh bocor ke disk.

## Decision

Seluruh data disimpan dalam satu file Vault yang dienkripsi AEAD dengan kunci acak (vault key). Vault key dibungkus oleh Master Password (Argon2id) dan oleh tiap Backup Code. Penyimpanan memakai tulis atomik (temp file lalu rename).

## Considered Options

- SQLite/SQLCipher: query lebih kaya, tetapi menambah dependensi C dan struktur file yang lebih berat untuk data sekecil ini.
- File terpisah per item: metadata (nama host/folder) bocor lewat nama file.
- OS keychain: tidak melindungi dari malware yang berjalan sebagai user yang sama dan membuat Export tidak portabel.
