# Backup Code membungkus vault key dan memaksa rotasi

## Context

Master Password tidak disimpan dan tidak bisa dipulihkan, sehingga pengguna yang lupa password akan kehilangan seluruh data. Recovery tidak boleh berupa kata sandi pengganti yang bisa dipakai berulang, dan tidak boleh melemahkan enkripsi at-rest.

## Decision

Vault memakai vault key acak. Master Password dan tiap Backup Code (10 kode sekali pakai) masing-masing membungkus vault key secara terpisah. Memakai satu Backup Code untuk membuka Vault memaksa pengguna mengganti Master Password dan men-generate ulang semua Backup Code; kode lama tidak berlaku lagi.

## Considered Options

- Recovery key yang membuka password lama: password lama tetap berlaku, kode bocor berarti akses permanen.
- Pertanyaan keamanan: jawabannya bisa ditebak dan disimpan dalam bentuk yang lemah.
- Menyimpan hash password tanpa enkripsi tambahan: melanggar tujuan enkripsi at-rest.

## Consequences

Pengguna harus menyimpan Backup Code di luar perangkat sebelum kehilangan akses. Kode hanya ditampilkan sekali saat dibuat/di-generate ulang.
