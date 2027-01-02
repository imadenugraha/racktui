# SSH, SFTP, and Tunnel Boundary

## Problem
Racktui connects to Hosts over SSH, verifies Host Keys interactively, runs embedded PTY shells, moves files over SFTP, and forwards ports through Tunnels.

## Constraints
- Host Key verification is centralized in the shared SSH connect path used by terminals, SFTP, and Tunnels.
- Unknown or changed keys prompt interactively; a changed key for the same address+port+key_type reports `mismatch=true` with the trusted fingerprint; another key type prompts as unknown.
- Terminal connect passwords/private keys/passphrases owned by the worker are zeroized after the connect attempt; Tunnel workers drop owned auth credentials after connect.

## Acceptance Criteria
- **SSH-1**: `ssh::connect` authenticates with stored password or private key against a real SSH server; wrong credentials fail.
- **SSH-2**: Unknown server key emits `AppEvent::HostKeyPrompt` with fingerprint and key type; accepting completes connect; rejecting aborts; a matching Known Host for address+port+key_type connects without a prompt; a changed key of the same key type sets `mismatch=true`; a Known Host for another key type prompts as unknown (`mismatch=false`, no trusted fingerprint).
- **SSH-3**: `ssh::spawn_terminal` returns the terminal command sender and an abort handle, opens a PTY shell; input sends to remote and remote output returns as `TerminalData`; closing ends the session.
- **SSH-4**: SFTP seam lists remote directories, uploads/downloads files, and performs mkdir/rename/delete through `SftpOp` events.
- **SSH-5**: Tunnel seam supports local forwarding, Dynamic SOCKS5 forwarding, and Remote `tcpip_forward`; forwarded bytes reach the target.

## Test Mapping
- `password_auth_connect_and_wrong_password_rejected`, `private_key_auth_connect` (`tests/specs/ssh_boundary_spec.rs`) — SSH-1
- `unknown_host_key_prompt_accept_reject_and_known_host`, `known_host_with_other_key_type_prompts_as_unknown` (`tests/specs/ssh_boundary_spec.rs`) — SSH-2
- `terminal_pty_echo_and_close` (`tests/specs/ssh_boundary_spec.rs`) — SSH-3
- `sftp_upload_download_list_rename_delete` (`tests/specs/ssh_boundary_spec.rs`) — SSH-4
- `local_and_dynamic_tunnel_forward_data`, `remote_forward_requests_tcpip_forward` (`tests/specs/ssh_boundary_spec.rs`) — SSH-5
