# Vault Encryption and Recovery

## Problem
Racktui must keep all access data in one encrypted Vault that can be opened only by the Master Password or a single-use Backup Code, exported/imported safely, and fail closed when its key or ciphertext is invalid.

## Constraints
- Envelope format is v1; unsupported versions fail clearly and are never overwritten. Breaking format changes before 1.0.0 require a version bump and no automatic migration.
- App-owned secret buffers (plaintext JSON, KEK/DEK temporaries, decrypted Backup Code material, form and lock-flow password copies) are zeroized after use/on drop; verification is by code review and `docs/security-audit.md`, since zeroization is not observable through the public API.
- Only the 32-byte `VaultKey` is `mlock`ed; `mlock` failure fails closed with a clear error.

## Acceptance Criteria
- **VAULT-1**: Creating a Vault requires a Master Password of at least 12 characters; the Vault unlocks only with the same password and round-trips Vault data.
- **VAULT-2**: Creating a Vault produces 10 single-use Backup Codes; any code unlocks the Vault.
- **VAULT-3**: Re-encrypting after Backup Code use or password change rotates the vault key, generates 10 new Backup Codes, and invalidates the old password and all old codes.
- **VAULT-4**: Export encrypts Vault data under a separate passphrase, has kind `export`, and carries zero Backup Codes; the exported container unlocks with that passphrase.
- **VAULT-5**: Parsing rejects wrong magic/version, duplicate or out-of-range Backup Code wrap IDs, and tampered ciphertext fails authentication.
- **VAULT-6**: Saving updated data with `Envelope::with_data` keeps the same password/backup-code wraps while the new data is returned on unlock.
- **VAULT-7**: Creating or unlocking a Vault fails closed with a clear error when `VaultKey` `mlock` fails; no Vault key is returned in that case.

## Test Mapping
- `master_password_roundtrip_and_wrong_password_rejected`, `short_master_password_rejected` (`tests/specs/vault_spec.rs`) — VAULT-1
- `backup_codes_unlock_vault` (`tests/specs/vault_spec.rs`) — VAULT-2
- `rotation_invalidates_old_password_and_codes` (`tests/specs/vault_spec.rs`) — VAULT-3
- `export_has_no_backup_codes_and_roundtrips`, `export_passphrase_enforces_minimum` (`tests/specs/vault_spec.rs`) — VAULT-4
- `tampered_ciphertext_rejected`, `parse_rejects_bad_magic_or_version`, `parse_rejects_duplicate_or_out_of_range_backup_wrap_ids` (`tests/specs/vault_spec.rs`) — VAULT-5
- `with_data_preserves_unlock_paths` (`tests/specs/vault_spec.rs`) — VAULT-6
- `vault_key_mlock_failure_fails_closed` (`tests/specs/vault_spec.rs`) — VAULT-7
