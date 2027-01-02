# Storage, Config, and Instance Safety

## Purpose
Persist Vault/config safely on Linux (XDG paths), keep private files private,
and prevent two processes from corrupting the same Vault.

## Requirements
- **STORAGE-1**: `Paths` derives vault/config/lock under the data/config dirs; missing config loads defaults (`auto_lock_secs=300`, `mouse=true`, `theme=github-dark`).
- **STORAGE-2**: Config file overrides defaults and missing fields fall back to defaults.
- **STORAGE-3**: `write_private` creates/replaces files with mode `0600` and no temporary file remains after a successful write.
- **STORAGE-4**: `backup_vault` copies an existing Vault to `vault.bak-<unix-secs>` with mode `0600`; returns `None` when no Vault exists.
- **STORAGE-5**: `InstanceLock::acquire` allows one holder per lock path; a second acquire fails until the first lock is dropped.

## Scenarios
### STORAGE-3: private atomic write
- **Given** a temp directory
- **When** `write_private(path, b"secret")` runs twice with different bytes
- **Then** the file has final bytes, mode `0600`, and no `*.tmp` sibling.

### STORAGE-5: single instance
- **Given** a `Paths` in a temp dir
- **When** a second `InstanceLock::acquire` runs while the first is alive
- **Then** it returns an error; after dropping the first, acquire succeeds.

## Test Mapping
- `paths_layout_and_default_config`, `config_overrides_and_defaults` (`tests/specs/storage_spec.rs`) — STORAGE-1, STORAGE-2
- `write_private_sets_0600_and_is_atomic` (`tests/specs/storage_spec.rs`) — STORAGE-3
- `backup_vault_copies_existing_vault` (`tests/specs/storage_spec.rs`) — STORAGE-4
- `instance_lock_is_exclusive_until_dropped` (`tests/specs/storage_spec.rs`) — STORAGE-5
