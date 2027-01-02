# Lock Session Boundaries

## Problem
Locking the Vault must stop interactive terminal access and unfinished connections, but active background work (running File Transfer and Tunnel) is intentionally allowed to continue so long-running operations are not interrupted. No existing requirement defines that exception, what happens to their events while locked, or how late events from a previous unlock session are rejected.

## Constraints
- Locking is synchronous in the UI loop; it must not block waiting for network shutdown.
- Active File Transfer and Tunnel tasks retain their SSH handles and needed Vault-derived secrets in memory while locked; this is an accepted residual risk for the 1.0.0 lock contract.
- Terminal SSH sessions, pending terminal connects, pending SFTP connects, and pending Host Key prompts are cancelled on lock.
- Exiting the application still stops everything, including detached transfer/tunnel tasks.
- Late worker events from before a lock must never mutate UI state after a later unlock.

## Acceptance Criteria
- **LOCK-1**: `lock()` closes terminal tabs and cancels terminal/SFTP connections that have not started an active transfer; pending Host Key prompts are rejected.
- **LOCK-2**: A running File Transfer (active upload/download) and running Tunnels survive manual and auto lock in the background; their state is reattached on the next unlock.
- **LOCK-3**: Transfer progress/finish/error and tunnel status events arriving while locked update detached state (not lost) and are shown as status/error after unlock.
- **LOCK-4**: The lock screen shows a non-secret indicator when detached transfers/tunnels are still active.
- **LOCK-5**: `shutdown()` (application exit) cancels detached transfer and aborts all detached tunnels; lock itself does not.
- **LOCK-6**: After unlock, terminal/SFTP worker events carrying pre-lock tab/session IDs are ignored, and tunnel status for an unknown/cancelled tunnel is ignored; Host Key prompts arriving while locked are rejected and never accepted.

## Test Mapping
- `lock_cancels_terminal_and_pending_connects_but_keeps_active_transfer_and_tunnel` (`tests/specs/lock_sessions_spec.rs`) — LOCK-1, LOCK-2
- `detached_transfer_and_tunnel_events_replay_after_unlock_and_lock_screen_shows_indicator` (`tests/specs/lock_sessions_spec.rs`) — LOCK-2, LOCK-3, LOCK-4
- `auto_lock_keeps_detached_work_and_replays_error_events` (`tests/specs/lock_sessions_spec.rs`) — LOCK-2, LOCK-3
- `shutdown_stops_detached_work_and_stale_generation_events_are_ignored` (`tests/specs/lock_sessions_spec.rs`) — LOCK-5, LOCK-6
