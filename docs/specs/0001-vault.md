# Vault Encryption and Recovery

## Purpose
Store all Racktui data in one encrypted **Vault** unlocked by a **Master Password**
or a single-use **Backup Code**, and move it via encrypted **Export**/**Import**.

## Requirements
- **VAULT-1**: Creating a Vault requires a Master Password of at least 12 characters; the Vault unlocks only with the same password and round-trips Vault data.
- **VAULT-2**: Creating a Vault produces 10 single-use Backup Codes; any code unlocks the Vault.
- **VAULT-3**: Re-encrypting after a Backup Code use or password change rotates the vault key, generates 10 new Backup Codes, and invalidates the old password and all old codes.
- **VAULT-4**: Export encrypts Vault data under a separate passphrase, has kind `export`, and carries zero Backup Codes; the exported container unlocks with that passphrase.
- **VAULT-5**: Parsing rejects wrong magic/version and duplicate or out-of-range Backup Code wrap ids, and tampered ciphertext fails authentication.
- **VAULT-6**: Saving updated data with `Envelope::with_data` keeps the same password/backup-code wraps while the new data is returned on unlock.

## Scenarios
### VAULT-1: unlock with correct master password
- **Given** a Vault created with `"correct horse battery"`
- **When** `unlock_password` is called with the same password
- **Then** the returned `VaultData` matches the saved hosts/folders.

### VAULT-2: backup code unlocks and rotates
- **Given** a Vault and its generated backup codes
- **When** one Backup Code unlocks the Vault and the data is re-encrypted with a new password
- **Then** the new container opens with the new password/new code and rejects the old password/old code.

### VAULT-4: export excludes backup codes
- **Given** a Vault with hosts
- **When** `create_export` is called with a 12+ character passphrase
- **Then** `backup_wraps` is empty and the data unlocks with that passphrase.

## Test Mapping
- `master_password_roundtrip_and_wrong_password_rejected`, `short_master_password_rejected` (`tests/specs/vault_spec.rs`) — VAULT-1
- `backup_codes_unlock_vault` (`tests/specs/vault_spec.rs`) — VAULT-2
- `rotation_invalidates_old_password_and_codes` (`tests/specs/vault_spec.rs`) — VAULT-3
- `export_has_no_backup_codes_and_roundtrips`, `export_passphrase_enforces_minimum` (`tests/specs/vault_spec.rs`) — VAULT-4
- `tampered_ciphertext_rejected`, `parse_rejects_bad_magic_or_version`, `parse_rejects_duplicate_or_out_of_range_backup_wrap_ids` (`tests/specs/vault_spec.rs`) — VAULT-5
- `with_data_preserves_unlock_paths` (`tests/specs/vault_spec.rs`) — VAULT-6
