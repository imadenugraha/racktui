# Racktui

Server management TUI: menyimpan akses server dan menjalankan koneksi SSH, tunnel, serta transfer file dari satu aplikasi.

## Language

**Vault**:
Satu file terenkripsi yang menyimpan seluruh data Racktui (host, key, tunnel, known host).
_Avoid_: Database, storage, config

**Master Password**:
Rahasia yang membuka **Vault**; tidak pernah disimpan dan tidak bisa dipulihkan.
_Avoid_: Login password, PIN

**Backup Code**:
Kode sekali pakai yang membungkus vault key untuk membuka **Vault** saat **Master Password** hilang. Memakai satu **Backup Code** memaksa penggantian **Master Password** dan seluruh **Backup Code**.
_Avoid_: Recovery code, recovery key

**Locked** / **Unlocked**:
**Vault** berstatus *Locked* saat data Vault terkunci sehingga tidak bisa dibaca; *Unlocked* saat **Master Password** atau **Backup Code** sudah membuka kunci tersebut. **Locked** menutup sesi terminal dan koneksi yang belum selesai; **File Transfer** dan **Tunnel** yang sudah aktif tetap berjalan di background dengan handle SSH dan secret task-nya tetap di memori sampai **Unlocked** atau aplikasi keluar.
_Avoid_: Logged out, closed, open

**Host**:
Satu target SSH yang tersimpan: label, alamat, port, user, cara autentikasi, dan password opsional.
_Avoid_: Server, machine, connection

**Folder**:
Simpul dalam hierarki pohon untuk mengelompokkan **Host**; satu **Host** berada di tepat satu **Folder**.
_Avoid_: Group, directory

**Tag**:
Label lintas folder untuk menandai banyak **Host**; satu **Host** boleh punya banyak **Tag**.
_Avoid_: Label, category

**Key**:
Pasangan kunci SSH (private + public) yang tersimpan di **Vault** untuk autentikasi ke **Host**, beserta passphrase opsionalnya.
_Avoid_: Identity, credential

**Known Host**:
Fingerprint host key yang sudah dikonfirmasi pengguna dan disimpan di **Vault**; fingerprint yang berubah memblokir koneksi sampai dikonfirmasi ulang.
_Avoid_: Host key cache

**Tunnel**:
Satu aturan port forwarding (local, remote, atau dynamic/SOCKS5) yang dijalankan lewat **Host**, dimulai dan dihentikan manual.
_Avoid_: Port forward, proxy

**File Transfer**:
Pemindahan file lokal↔remote lewat SFTP pada sebuah **Host**.
_Avoid_: SCP, upload manager

**Export**:
Salinan data **Vault** (host, folder, tag, key, tunnel, known host) tanpa **Backup Code**, dienkripsi dengan passphrase export tersendiri.
_Avoid_: Backup file

**Import**:
Memuat **Export** dan mengganti seluruh **Vault** yang ada setelah konfirmasi, dengan backup otomatis **Vault** lama.
_Avoid_: Restore, sync

**Terminal Selection**:
Teks linear pada layar terminal SSH yang terlihat yang dipilih dengan drag mouse dan disalin otomatis saat tombol mouse dilepas.
_Avoid_: Block, text block, highlight
