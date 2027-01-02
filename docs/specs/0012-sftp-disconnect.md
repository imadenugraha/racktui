# SFTP Disconnect

## Purpose
Let the user end an SFTP connection explicitly without quitting Racktui or leaving the SSH transport open.

## Requirements
- **SFTPDISC-1**: Transfer shows `Connect [c]` when no session exists and `Disconnect [Ctrl+D]` when connected or connecting; the action bar button is clickable.
- **SFTPDISC-2**: `Ctrl+D` in Transfer and the `Disconnect [Ctrl+D]` button end the SFTP session: close the SSH handle, clear host/session state and remote entries, reset remote path to `.`, return focus to the local pane, and clear pending upload/download state.
- **SFTPDISC-3**: Disconnecting with an active transfer cancels it and displays `SFTP disconnected; transfer cancelled`; otherwise status is `SFTP disconnected`.
- **SFTPDISC-4**: Every SFTP event carries a `session_id`; after disconnect or reconnect, events whose `session_id` does not match the current Transfer session are ignored, including stale `SftpConnected`, `SftpListed`, `SftpOpDone`, `UploadCheck`, `TransferProgress`, and `TransferDone`.
- **SFTPDISC-5**: Starting a new connection tears down any previous handle with an SFTP disconnect and awaits it before starting the new SSH/SFTP connection.
- **SFTPDISC-6**: Disconnecting when no session exists reports `not connected to a host` without changing state.

## Scenarios
### SFTPDISC-2: disconnect with active transfer
- **Given** Transfer has a session and an active transfer
- **When** the user clicks `Disconnect [Ctrl+D]` or presses `Ctrl+D`
- **Then** the transfer cancel flag is set, session/remote state is cleared, the SSH handle is disconnected, and the status reports disconnection.

### SFTPDISC-5: reconnect cleanly
- **Given** an existing SFTP handle
- **When** a new SFTP connection starts
- **Then** the old handle receives an SFTP disconnect and it completes before the new connection starts.

## Test Mapping
- `sftp_disconnect_button_and_ctrl_d_reset_transfer_session` (`tests/specs/ui_redesign_spec.rs`) — SFTPDISC-1, SFTPDISC-2, SFTPDISC-3
- `sftp_disconnect_closes_ssh_handle` (`tests/specs/ssh_boundary_spec.rs`) — SFTPDISC-1, SFTPDISC-2, SFTPDISC-3, SFTPDISC-5
- `sftp_disconnect_ignores_stale_events_after_reconnect` (`tests/specs/sftp_disconnect_spec.rs`) — SFTPDISC-4
- `sftp_reconnect_disconnects_old_handle_before_connect` (`tests/specs/ssh_boundary_spec.rs`) — SFTPDISC-5
- `sftp_disconnect_without_session_reports_error` (`tests/specs/sftp_disconnect_spec.rs`) — SFTPDISC-6
