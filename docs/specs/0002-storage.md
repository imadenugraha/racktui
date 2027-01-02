# Storage, Config, and Instance Safety

## Purpose
Persist Vault/config safely on Linux (XDG paths), keep private files private,
and prevent two processes from corrupting the same Vault.

## Requirements
- **STORAGE-1**: `Paths` derives vault/config/lock under the data/config dirs; missing config loads defaults (`auto_lock_secs=300`, `mouse=true`, `theme=github-dark`).
- **STORAGE-2**: Config file overrides defaults and missing fields fall back to defaults.
- **STORAGE-3**: `write_private` writes a unique temp file in the target directory with mode `0600`, syncs the file, renames over the target, and syncs the parent directory. It leaves no temp file after success or failure, does not collide with leftover temp files, and leaves an existing target intact when writing or renaming fails.
- **STORAGE-4**: `backup_vault` copies an existing Vault to `vault.bak-<unix-secs>` with mode `0600`; returns `None` when no Vault exists.
- **STORAGE-5**: `InstanceLock::acquire` allows one holder per lock path; a second acquire fails until the first lock is dropped.
- **STORAGE-6**: Truncated, garbage, or unsupported-version Vault bytes fail parse with a clear error; a failed read/parse never overwrites the existing Vault file.

## Scenarios
### STORAGE-3: private atomic write
- **Given** a temp directory
- **When** `write_private(path, b"secret")` runs twice with different bytes
- **Then** the file has final bytes, mode `0600`, and no temp sibling remains.
- **Given** a leftover partial temp file
- **When** `write_private` runs
- **Then** it succeeds without clobbering the leftover temp file.
- **Given** an existing target and a failing temp create or rename
- **When** `write_private` returns an error
- **Then** the existing target is intact and no temp file remains.

### STORAGE-5: single instance
- **Given** a `Paths` in a temp dir
- **When** a second `InstanceLock::acquire` runs while the first is alive
- **Then** it returns an error; after dropping the first, acquire succeeds.

### STORAGE-6: corrupted Vault
- **Given** an existing Vault file with garbage, truncated, or unsupported-version bytes
- **When** the bytes are parsed as an Envelope
- **Then** parsing fails with a clear error and the file bytes/mode are unchanged.

## Test Mapping
- `paths_layout_and_default_config`, `config_overrides_and_defaults` (`tests/specs/storage_spec.rs`) — STORAGE-1, STORAGE-2
- `write_private_sets_0600_and_is_atomic`, `write_private_succeeds_with_leftover_temp_file`, `write_private_keeps_existing_file_when_temp_creation_fails`, `write_private_removes_temp_when_rename_fails` (`tests/specs/storage_spec.rs`) — STORAGE-3
- `backup_vault_copies_existing_vault` (`tests/specs/storage_spec.rs`) — STORAGE-4
- `instance_lock_is_exclusive_until_dropped` (`tests/specs/storage_spec.rs`) — STORAGE-5
- `corrupted_vault_bytes_fail_parse_without_overwriting` (`tests/specs/storage_spec.rs`) — STORAGE-6
