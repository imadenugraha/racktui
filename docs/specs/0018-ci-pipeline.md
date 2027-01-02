# CI Pipeline

## Problem
Pull requests and pushes to `master` do not run the documented format, lint, and test checks on the pinned Rust toolchain, so regressions are only found locally or during release. The spec template also requires verbose Given/When/Then scenarios for every requirement.

## Constraints
- CI mirrors the repository checks (`cargo fmt`, `cargo clippy -- -D warnings`, `cargo test`) on Rust 1.89.0.
- Dependency security checks stay in the separate security workflow; CI does not run `cargo-deny`.
- Workflows only read repository contents; no `pull_request_target`, no secrets, no write scopes.
- Existing specs keep their numbers and text unless their behavior changed.

## Acceptance Criteria
- **CI-1**: `.github/workflows/ci.yml` runs on `pull_request`, pushes to `master`, and `workflow_dispatch`, with `contents: read`, concurrency cancellation, `ubuntu-latest`, a bounded timeout, `persist-credentials: false`, and no `pull_request_target`, secrets, or write permissions.
- **CI-2**: The CI workflow installs Rust 1.89.0 with `rustfmt` and `clippy` components (`rustup toolchain install 1.89.0 --profile minimal --component rustfmt --component clippy --no-self-update`, then `rustup default 1.89.0`) and prints the active `rustc` and `cargo` versions.
- **CI-3**: The CI workflow runs `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets -- -D warnings`, and `cargo test --locked --all-targets`.
- **CI-4**: Every action used in `ci.yml` is pinned to a full commit SHA, and `ci.yml` does not invoke `cargo deny` or the security workflow.
- **CI-5**: `docs/specs/README.md` states that specs are written first, requirement IDs and Test Mapping are mandatory, process-level seams are allowed for CI/packaging/workflow specs, and Given/When/Then scenarios are optional; 0007 and 0018 are indexed without renumbering existing specs.
- **CI-6**: `docs/specs/TEMPLATE.md` uses the compact Problem, Constraints, Acceptance Criteria, and Test Mapping structure; `docs/specs/0007-github-actions-security-advisory.md` and `docs/specs/0018-ci-pipeline.md` follow it and map every requirement ID to a test in `tests/specs/ci_workflow_spec.rs`.

## Test Mapping
- `ci_workflow_runs_fmt_clippy_and_tests_on_pinned_rust` (`tests/specs/ci_workflow_spec.rs`) — CI-1, CI-2, CI-3, CI-4
- `spec_docs_use_compact_template_and_index_workflows` (`tests/specs/ci_workflow_spec.rs`) — CI-5, CI-6
