# Domain Rules

## Purpose
Pure rules that decide which Hosts are visible, how tags/ports are parsed, how
Known Host fingerprints are judged, and which Tunnels are valid.

## Requirements
- **DOMAIN-1**: Host list filtering by selected Folder (exact folder, or all) and case-insensitive query matching label, address, user, or any tag.
- **DOMAIN-2**: Tag parsing trims, drops empties, de-duplicates case-insensitively while keeping first spelling; port parsing rejects 0 unless allowed and rejects values >65535/non-numeric.
- **DOMAIN-3**: Host-key verdict is `Trusted` when an address+port entry matches fingerprint, `Mismatch` when same address+port has a different fingerprint, otherwise `Unknown`; trusting a key replaces any existing entry for that address+port.
- **DOMAIN-4**: Tunnel validation requires name, bind address, existing host; Local/Remote require non-empty target host and non-zero target port; Dynamic ignores target host/port; bind port 0 is allowed.
- **DOMAIN-5**: Tunnel route text formats Local/Remote as `bind:port -> target:port` and Dynamic as `socks5 bind:port`.

## Scenarios
### DOMAIN-1: folder + tag filter
- **Given** hosts in folders with tags
- **When** querying `visible_host_indices` for a folder or filter text
- **Then** only matching hosts are returned in Vault order.

### DOMAIN-3: trust updates existing fingerprint
- **Given** a trusted Known Host fingerprint
- **When** a changed fingerprint is trusted
- **Then** one entry remains and its verdict is `Trusted`.

## Test Mapping
- `visible_hosts_respect_folder_and_case_insensitive_query` (`tests/specs/domain_spec.rs`) — DOMAIN-1
- `parse_tags_trims_dedupes_and_parses_ports` (`tests/specs/domain_spec.rs`) — DOMAIN-2
- `host_key_verdict_and_trust_replacement` (`tests/specs/domain_spec.rs`) — DOMAIN-3
- `tunnel_validation_rules` (`tests/specs/domain_spec.rs`) — DOMAIN-4
- `tunnel_route_formatting` (`tests/specs/domain_spec.rs`) — DOMAIN-5
