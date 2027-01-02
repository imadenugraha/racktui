# Storage, Config, and Instance Safety

## Problem
Racktui must persist the Vault and config safely on Linux (XDG paths), keep private files private, survive interrupted writes and corrupted Vault bytes, and prevent two processes from writing the same Vault.

## Constraints
- Atomic writes use a unique same-directory temp file, mode `0600`, file fsync, atomic rename, parent-directory fsync, and temp cleanup on failure.
- Corrupted or unsupported-version Vault bytes fail clearly and never overwrite the existing file; there is no automatic restore.
- Tests use public seams only; no production fault-injection hook.

## Acceptance Criteria
- **STORAGE-1**: `Paths` derives vault/config/lock under the data/config dirs; missing config loads defaults (`auto_lock_secs=300`, `mouse=true`, `theme=github-dark`).
- **STORAGE-2**: Config file overrides defaults and missing fields fall back to defaults.
- **STORAGE-3**: `write_private` writes a unique temp file in the target directory with mode `0600`, syncs the file, renames over the target, and syncs the parent directory. It leaves no temp file after success or failure, does not collide with leftover temp files, and leaves an existing target intact when creating, writing, or renaming the temp fails.
- **STORAGE-4**: `backup_vault` copies an existing Vault to `vault.bak-<unix-secs>` with mode `0600`; returns `None` when no Vault exists.
- **STORAGE-5**: `InstanceLock::acquire` allows one holder per lock path; a second acquire fails until the first lock is dropped.
- **STORAGE-6**: Truncated, garbage, or unsupported-version Vault bytes fail parse with a clear error; a failed read/parse never overwrites the existing Vault file.

## Test Mapping
- `paths_layout_and_default_config`, `config_overrides_and_defaults` (`tests/specs/storage_spec.rs`) — STORAGE-1, STORAGE-2
- `write_private_sets_0600_and_is_atomic`, `write_private_succeeds_with_leftover_temp_file`, `write_private_keeps_existing_file_when_temp_creation_fails`, `write_private_write_failure_keeps_existing_file_and_cleans_temp`, `write_private_removes_temp_when_rename_fails` (`tests/specs/storage_spec.rs`) — STORAGE-3
- `backup_vault_copies_existing_vault` (`tests/specs/storage_spec.rs`) — STORAGE-4
- `instance_lock_is_exclusive_until_dropped` (`tests/specs/storage_spec.rs`) — STORAGE-5
- `corrupted_vault_bytes_fail_parse_without_overwriting` (`tests/specs/storage_spec.rs`) — STORAGE-6
