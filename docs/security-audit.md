# Security Audit — 1.0.0 Readiness

Scope: local Vault cryptography and key lifecycle, Host Key verification, in-memory secret handling, atomic Vault persistence/corruption handling, lock/session concurrency, and dependency advisory tooling.

## Findings and Resolutions

### Vault encryption and key lifecycle
- Reviewed envelope format (`racktui-vault` v1): Argon2id (19,456 KiB, t=2, p=1), XChaCha20-Poly1305 AEAD with fresh 24-byte nonces, domain-separated AAD, random 32-byte vault key, 10 Backup Code wraps, and full rotation on Backup Code use or Master Password change.
- Fixed missing zeroization of plaintext JSON buffers, DEK/KEK temporaries, and decrypted Backup Code key material.
- `VaultKey` memory locking is now fail-closed: unlock/create/re-encrypt fail with a clear error instead of continuing without `mlock`.
- Format changes before 1.0.0 are allowed by product decision; unsupported envelope versions fail clearly and are never overwritten. No migration is provided.

### Host Key verification
- Known Host verdicts now match `address + port + key_type`, allowing multiple host-key algorithms to be trusted for one endpoint.
- Trusting a key replaces only the entry for the same address, port, and key type; unknown or changed keys of the same type still prompt with safe rejection by default.
- Verification is centralized in the SSH connect path shared by terminals, SFTP, and Tunnels.

### Secret handling in memory
- Vault data and worker clones zeroize secret strings/keys on drop; Host/SshKeyRecord own their drop zeroization; Terminal Selection, Backup Code copy payloads, clipboard worker payloads, and paste-read event payloads use zeroizing wrappers.
- Terminal and Tunnel worker copies of Host password, Key private key, and passphrase are dropped/zeroized immediately after the connect attempt; form/secret input copies, lock-flow password copies, and replaced Host passwords are zeroized on drop/overwrite.
- Core dumps remain disabled at process startup; clipboard payloads are never logged; paste-read events use a zeroizing result wrapper.
- Verification: `vault_key_mlock_failure_fails_closed`, clipboard redaction/error tests, and `docs/specs/0020-secret-handling.md`; zeroization itself is reviewed in code because it is not observable at the public seam.

### Storage and corruption
- Vault writes use a unique same-directory `0600` temp file, `fsync` file, atomic rename, then parent-directory `fsync`; temp files are cleaned up on write or rename failure.
- Corrupted, truncated, or wrong-version Vault files fail clearly and never overwrite the existing file; there is no automatic restore.

### Lock and session concurrency
- Lock closes terminal sessions, cancels pending terminal/SFTP connects, rejects pending Host Key prompts, and clears the clipboard.
- Active File Transfers and running Tunnels intentionally continue in the background across manual and auto lock; their task SSH handles and needed secrets remain in memory while locked. Events are retained until unlock, and application exit stops them.
- Monotonic tab/session identifiers prevent stale worker events from previous unlock generations from mutating new sessions.

### Dependency security checks
- Python advisory wrapper is replaced by `cargo-deny` (`advisories`, `bans`, `sources`) with a committed `deny.toml`, pinned tool version, and workflow triggers for PR, push to `master`, daily schedule, and manual dispatch.

## Accepted Residual Risks
- `mlock` protects the 32-byte **VaultKey** only; stack/internal copies owned by Rust dependencies, serde, and ssh-key/russh are best-effort and cannot be guaranteed by the application.
- Active **File Transfer** and **Tunnel** tasks keep authenticated SSH handles and their internal session state in memory while **Locked** (application auth credentials are dropped after connect); a running Tunnel may expose its bound network port without the Vault unlocked. Exiting the application stops them.
- Terminal input/paste byte buffers are handed to the SSH library for transmission after send and are then library-owned; zeroization outside app-owned buffers is best-effort.
- OS clipboard contents live in external applications; Racktui clears them through available backends and uses a 2-minute auto-clear, but cannot guarantee a malicious or unavailable desktop clipboard honors clear requests.
- Host Key verification does not implement OpenSSH host-certificate CA validation or proactive host-key rotation updates; unknown/changed keys require explicit user trust.
- `disable_core_dumps` uses process `setrlimit`; a platform refusing the limit is outside Racktui's control.
- Local attacker with same-user memory access is outside scope; full protection would require hardware-backed keys or a separate privilege boundary.
