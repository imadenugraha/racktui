use std::fs;
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read_repo_file(path: &str) -> String {
    fs::read_to_string(repo_root().join(path)).expect("read repo file")
}

#[test]
fn release_workflow_builds_and_publishes_tar_gz_binary() {
    let workflow = read_repo_file(".github/workflows/release.yml");
    for required in [
        "name: Release",
        "push:",
        "tags:",
        "- \"v*\"",
        "workflow_dispatch:",
        "inputs:",
        "tag:",
        "permissions:",
        "contents: read",
        "contents: write",
        "persist-credentials: false",
        "timeout-minutes:",
        "RELEASE_TAG:",
        "ref: ${{ github.event_name == 'workflow_dispatch' && inputs.tag || github.ref_name }}",
        "sed -n 's/^version = \"\\([^\"]*\\)\"/\\1/p' Cargo.toml",
        "release tag ${RELEASE_TAG} does not match Cargo.toml version ${version}",
        "cargo metadata --locked --format-version 1",
        "rustup toolchain install 1.89.0 --profile minimal --no-self-update",
        "cargo test --locked",
        "cargo build --locked --release",
        "target=\"$(rustc -vV | awk '/^host:/ {print $2}')\"",
        "archive=\"racktui-${RELEASE_TAG}-${target}.tar.gz\"",
        "tar -czf \"dist/${archive}\" -C target/release racktui",
        "tar -xzf \"dist/${archive}\" -C dist/verify",
        "dist/verify/racktui --version",
        "actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9 # v7.0.2",
        "if-no-files-found: error",
        "gh release create \"${RELEASE_TAG}\" \"dist/${archive}\"",
        "gh release upload \"${RELEASE_TAG}\" \"dist/${archive}\" --clobber",
        "GH_TOKEN: ${{ github.token }}",
        "GH_REPO: ${{ github.repository }}",
    ] {
        assert!(
            workflow.contains(required),
            "release workflow missing required content: {required}"
        );
    }
    assert!(!workflow.contains("pull_request_target"));
    assert!(!workflow.contains("secrets."));
    assert!(!workflow.contains("actions/cache"));

    let mut uses_refs = Vec::new();
    for line in workflow.lines() {
        let trimmed = line.trim();
        let rest = trimmed
            .strip_prefix("- uses:")
            .or_else(|| trimmed.strip_prefix("uses:"));
        if let Some(rest) = rest {
            let reference = rest.split('#').next().unwrap().trim();
            uses_refs.push(reference.to_string());
        }
    }
    assert!(uses_refs.len() >= 2, "expected pinned action references");
    for reference in uses_refs {
        let (_, pin) = reference
            .split_once('@')
            .unwrap_or_else(|| panic!("action reference is not pinned: {reference}"));
        assert_eq!(pin.len(), 40, "action pin is not a full SHA: {reference}");
        assert!(
            pin.chars().all(|character| character.is_ascii_hexdigit()),
            "action pin is not hex: {reference}"
        );
    }
}
