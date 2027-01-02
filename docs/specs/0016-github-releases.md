# GitHub Releases

## Purpose
Publish GitHub Releases with a `.tar.gz` asset containing the compiled `racktui` binary for Linux `x86_64` hosts.

## Requirements
- **REL-1**: A release workflow runs on pushed tags matching `v*` and can be dispatched manually with an existing tag input; the checked-out ref is the release tag.
- **REL-2**: The tag must start with `v` and exactly match `v<Cargo.toml package version>`; the workflow verifies the committed lockfile via `cargo metadata --locked --format-version 1` before building.
- **REL-3**: The workflow installs Rust `1.89.0`, runs `cargo test --locked`, and builds the release binary with `cargo build --locked --release`.
- **REL-4**: The archive is named `racktui-<tag>-<target>.tar.gz`, contains the executable `racktui` at archive root from `target/release/racktui`, and is smoke-tested by extracting it and running `racktui --version`.
- **REL-5**: The workflow uploads the `.tar.gz` as a GitHub Actions workflow artifact with `if-no-files-found: error` and attaches the same asset to the GitHub Release for the tag; re-running updates the asset without creating duplicate releases.
- **REL-6**: Release job has `contents: write` only in the publish job, `persist-credentials: false`, bounded timeout, no `pull_request_target`, full-SHA-pinned third-party actions, and uses `github.token` through `GH_TOKEN` without repository secrets.

## Scenarios
### REL-1: tag push creates release
- **Given** a commit tagged `v0.1.0` matching `Cargo.toml` version `0.1.0`
- **When** the tag is pushed
- **Then** the workflow builds the release binary and creates a GitHub Release with `racktui-v0.1.0-x86_64-unknown-linux-gnu.tar.gz` attached.

### REL-2: tag mismatch fails
- **Given** a tag `v9.9.9` and `Cargo.toml` version `0.1.0`
- **When** the workflow runs
- **Then** validation fails before building or publishing.

### REL-3: manual dispatch uses existing tag
- **Given** a workflow dispatch with input `tag = v0.1.0`
- **When** the workflow runs
- **Then** it checks out that tag and publishes or updates its release asset.

## Test Mapping
- `release_workflow_builds_and_publishes_tar_gz_binary` (`tests/specs/release_workflow_spec.rs`) — REL-1..REL-6
