# SSH, SFTP, and Tunnel Boundary

## Purpose
Connect to Hosts over SSH using the project's boundary functions, verify Host
Keys interactively, run embedded PTY shells, move files over SFTP, and run
port-forwarding Tunnels.

## Requirements
- **SSH-1**: `ssh::connect` authenticates with stored password or private key against a real SSH server; wrong credentials fail.
- **SSH-2**: Unknown server key emits `AppEvent::HostKeyPrompt` with fingerprint and key type; accepting completes connect; rejecting aborts; a matching Known Host for address+port+key_type connects without a prompt; a changed key for the same address+port+key_type sets `mismatch=true`; a Known Host for another key type prompts as unknown (`mismatch=false`, no trusted fingerprint).
- **SSH-3**: `ssh::spawn_terminal` opens a PTY shell; input sends to remote and remote output returns as `TerminalData`; closing ends the session.
- **SSH-4**: SFTP seam lists remote directories, uploads/downloads files, and performs mkdir/rename/delete through `SftpOp` events.
- **SSH-5**: Tunnel seam supports local forwarding, Dynamic SOCKS5 forwarding, and Remote `tcpip_forward`; forwarded bytes reach the target.

## Scenarios
### SSH-2: first connection trust
- **Given** a fake SSH server
- **When** connecting with no known-host entry
- **Then** `HostKeyPrompt { mismatch: false }` arrives; replying `true` connects and replying `false` fails.

### SSH-2: other key type
- **Given** a Known Host entry for the same address+port with a different key type
- **When** connecting to the server
- **Then** `HostKeyPrompt { mismatch: false, trusted_fingerprint: None }` arrives.

### SSH-5: local forward
- **Given** a local TCP echo server and a fake SSH server accepting `direct-tcpip`
- **When** a local Tunnel starts and a client connects to its bind port
- **Then** data written to the Tunnel comes back from the echo server.

## Test Mapping
- `password_auth_connect_and_wrong_password_rejected`, `private_key_auth_connect` (`tests/specs/ssh_boundary_spec.rs`) — SSH-1
- `unknown_host_key_prompt_accept_reject_and_known_host`, `known_host_with_other_key_type_prompts_as_unknown` (`tests/specs/ssh_boundary_spec.rs`) — SSH-2
- `terminal_pty_echo_and_close` (`tests/specs/ssh_boundary_spec.rs`) — SSH-3
- `sftp_upload_download_list_rename_delete` (`tests/specs/ssh_boundary_spec.rs`) — SSH-4
- `local_and_dynamic_tunnel_forward_data`, `remote_forward_requests_tcpip_forward` (`tests/specs/ssh_boundary_spec.rs`) — SSH-5
