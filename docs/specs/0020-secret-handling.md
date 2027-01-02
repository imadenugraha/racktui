# Secret Handling in Memory

## Problem
Vault credentials, Host passwords, Key material, Backup Codes, and clipboard payloads must not linger in app-owned buffers, leak into debug/error text, or silently proceed without protected Vault key memory.

## Constraints
- App-owned secret buffers are zeroized on drop or immediately after use: `VaultData` records, form/lock-flow passwords, crypto plaintext/KEK/DEK temporaries, clipboard worker/read payloads, terminal selection/Backup Code copy payloads, and Tunnel/terminal auth credentials after connect.
- Only the 32-byte `VaultKey` is `mlock`ed; failure trades availability for security and fails closed.
- Terminal paste bytes handed to the SSH library are library-owned after send; OS clipboard backends and dependency internals are best-effort boundaries documented in `docs/security-audit.md`.

## Acceptance Criteria
- **SECRET-1**: Creating/unlocking a Vault fails closed with a clear error when `VaultKey` `mlock` fails.
- **SECRET-2**: Clipboard paste-read results use a zeroizing payload wrapper; `ClipboardEvent::Pasted` debug output and clipboard error/event messages never expose payload text.

## Test Mapping
- `vault_key_mlock_failure_fails_closed` (`tests/specs/vault_spec.rs`) — SECRET-1
- `pasted_event_debug_redacts_payload`, `service_events_and_errors_never_contain_payload` (`tests/specs/clipboard_spec.rs`) — SECRET-2
