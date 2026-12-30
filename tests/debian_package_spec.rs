use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read_repo_file(relative: &str) -> String {
    let path = repo_root().join(relative);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

fn python3() -> &'static str {
    if Path::new("/usr/bin/python3").exists() {
        "/usr/bin/python3"
    } else {
        "python3"
    }
}

struct TestDir {
    path: PathBuf,
}

impl TestDir {
    fn new(name: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "racktui-deb-test-{}-{}-{}",
            name,
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn cargo_package_fields() -> (String, String) {
    let manifest: toml::Value = toml::from_str(&read_repo_file("Cargo.toml")).unwrap();
    let version = manifest["package"]["version"].as_str().unwrap().to_string();
    let maintainer = manifest["package"]["metadata"]["deb"]["maintainer"]
        .as_str()
        .unwrap()
        .to_string();
    (version, maintainer)
}

fn fake_binary_script(version_output: &str) -> String {
    format!(
        "#!/bin/sh\n\
case \"$1\" in\n\
--version|-V) printf '%s\\n' '{version_output}'; exit 0;;\n\
--help|-h) printf '%s\\n' 'racktui TUI' '' 'Usage:' '  racktui            Launch the TUI' '  racktui --version  Print version (-V)' '  racktui --help     Print help (-h)' '  -V, --version' '  -h, --help' '  Config: ~/.config/racktui/config.toml' '  Vault:  ~/.local/share/racktui/vault' '' 'XDG directories are created on first launch.'; exit 0;;\n\
*) printf \"error: unexpected argument '%s'\\nUsage: racktui [--version | --help]\\n\" \"$1\" >&2; exit 2;;\n\
esac\n"
    )
}

fn host_deb_arch() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "arm64",
        _ => "amd64",
    }
}

fn valid_deb_spec() -> serde_json::Value {
    let (version, maintainer) = cargo_package_fields();
    let binary = fake_binary_script(&format!("racktui {version}"));
    serde_json::json!({
        "control": {
            "Package": "racktui",
            "Version": format!("{version}-1"),
            "Architecture": host_deb_arch(),
            "Maintainer": maintainer,
            "Section": "utils",
            "Priority": "optional",
            "Installed-Size": "512",
            "Depends": "libc6 (>= 2.34)",
            "Description": "Terminal server management TUI with an encrypted Vault\n Racktui stores hosts, keys, tunnels, and known hosts in an encrypted Vault and provides SSH terminals, port forwarding, and SFTP file transfer."
        },
        "files": {
            "usr/bin/racktui": {"content": binary, "mode": 0o755},
            "usr/share/man/man1/racktui.1.gz": {
                "content": read_repo_file("racktui.1"),
                "gzip": true,
                "mode": 0o644
            },
            "usr/share/doc/racktui/copyright": {
                "content": "Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/\nUpstream-Name: racktui\nCopyright: 2026, Maintainer\nLicense: Apache-2.0\n\nTERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION\n",
                "mode": 0o644
            }
        }
    })
}

fn write_deb_fixture(dir: &TestDir, name: &str, spec: &serde_json::Value) -> PathBuf {
    let spec_path = dir.path().join(format!("{name}.json"));
    let deb_path = dir.path().join(format!("{name}.deb"));
    fs::write(&spec_path, serde_json::to_string_pretty(spec).unwrap()).unwrap();
    let output = Command::new(python3())
        .arg(repo_root().join("tests/fixtures/build_deb_fixture.py"))
        .arg(&deb_path)
        .arg(&spec_path)
        .output()
        .expect("build synthetic deb fixture");
    assert!(
        output.status.success(),
        "fixture builder failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    deb_path
}

fn run_deb_verifier(deb: &Path) -> Output {
    Command::new(python3())
        .arg(repo_root().join("scripts/verify_deb.py"))
        .arg(deb)
        .output()
        .expect("run verify_deb.py")
}

#[test]
fn invalid_deb_artifacts_are_rejected_by_black_box_verifier() {
    let dir = TestDir::new("invalid");
    let mut cases: Vec<(&str, serde_json::Value, &str)> = Vec::new();

    let mut spec = valid_deb_spec();
    spec["files"]
        .as_object_mut()
        .unwrap()
        .remove("usr/share/man/man1/racktui.1.gz");
    cases.push((
        "missing-man",
        spec,
        "missing required file usr/share/man/man1/racktui.1.gz",
    ));

    let mut spec = valid_deb_spec();
    spec["files"]
        .as_object_mut()
        .unwrap()
        .remove("usr/share/doc/racktui/copyright");
    cases.push((
        "missing-copyright",
        spec,
        "missing required file usr/share/doc/racktui/copyright",
    ));

    let mut spec = valid_deb_spec();
    spec["files"]["usr/bin/racktui"]["mode"] = serde_json::json!(0o4755);
    cases.push((
        "setuid",
        spec,
        "setuid/setgid bit present on usr/bin/racktui",
    ));

    let mut spec = valid_deb_spec();
    spec["files"]["etc/racktui/config.toml"] =
        serde_json::json!({"content": "mouse = true\n", "mode": 0o644});
    cases.push((
        "config-file",
        spec,
        "unexpected file in package: etc/racktui/config.toml",
    ));

    let mut spec = valid_deb_spec();
    spec["files"]["usr/share/racktui/vault"] =
        serde_json::json!({"content": "secret\n", "mode": 0o600});
    cases.push((
        "vault-file",
        spec,
        "unexpected file in package: usr/share/racktui/vault",
    ));

    let mut spec = valid_deb_spec();
    spec["control_files"] =
        serde_json::json!({"postinst": {"content": "#!/bin/sh\n", "mode": 0o755}});
    cases.push((
        "maintainer-script",
        spec,
        "unexpected control archive members",
    ));

    let mut spec = valid_deb_spec();
    spec["control"]["Section"] = serde_json::json!("misc");
    cases.push(("bad-section", spec, "Section must be utils"));

    let mut spec = valid_deb_spec();
    spec["control"]["Priority"] = serde_json::json!("extra");
    cases.push(("bad-priority", spec, "Priority must be optional"));

    let mut spec = valid_deb_spec();
    spec["control"].as_object_mut().unwrap().remove("Depends");
    cases.push((
        "missing-depends",
        spec,
        "control missing required field Depends",
    ));

    let mut spec = valid_deb_spec();
    spec["control"]["Depends"] = serde_json::json!("libssl3, rustc");
    cases.push(("bad-depends", spec, "Depends must include libc6"));

    let (version, _) = cargo_package_fields();
    let mut spec = valid_deb_spec();
    spec["control"]["Version"] = serde_json::json!(format!("{version}-9"));
    cases.push(("bad-version", spec, "Version must be"));

    let mut spec = valid_deb_spec();
    spec["control"]["Description"] = serde_json::json!("a generic package\n no useful details");
    cases.push(("bad-description", spec, "Description"));

    let mut spec = valid_deb_spec();
    spec["files"]["usr/bin/racktui"]["content"] =
        serde_json::json!(fake_binary_script("racktui 9.9.9"));
    cases.push(("wrong-version-output", spec, "racktui --version printed"));

    for (name, spec, expected_error) in cases {
        let deb = write_deb_fixture(&dir, name, &spec);
        let run = run_deb_verifier(&deb);
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert_eq!(
            run.status.code(),
            Some(1),
            "{name} should be rejected: stderr: {stderr}"
        );
        assert!(
            stderr.contains(expected_error),
            "{name} stderr missing {expected_error:?}:\n{stderr}"
        );
        assert!(
            !String::from_utf8_lossy(&run.stdout).contains("verified"),
            "{name} must not claim verification"
        );
    }
}

#[test]
fn verification_tooling_and_docs_cover_debian_package_contract() {
    let makefile = read_repo_file("Makefile");
    for expected in [
        "CARGO_DEB_VERSION ?= 3.8.0",
        "RUST_IMAGE ?= rust:1.89.0-bookworm",
        "cargo install cargo-deb --version $(CARGO_DEB_VERSION) --locked",
        "deb:",
        "deb-container:",
        "deb-check:",
        "deb-check-container:",
        "scripts/verify_deb.py",
        "scripts/verify_deb_container.sh",
    ] {
        assert!(
            makefile.contains(expected),
            "Makefile missing packaging contract: {expected}"
        );
    }
    assert!(makefile.contains("cargo deb --locked"));
    let help_start = makefile.split_once("\nhelp:").expect("help target").1;
    for target in ["deb-check", "deb-check-container", "deb-container"] {
        assert!(help_start.contains(target), "make help missing {target}");
    }

    let container_script = read_repo_file("scripts/verify_deb_container.sh");
    for expected in [
        "debian:bookworm",
        "debian:trixie",
        "docker",
        "podman",
        "apt-get install",
        "apt-get purge",
        "racktui --version",
        "for flag in --help -h",
        "Create your vault",
        "stat -c",
        "dpkg-query",
    ] {
        assert!(
            container_script.contains(expected),
            "container verification script missing: {expected}"
        );
    }

    for relative in ["scripts/verify_deb.py", "scripts/verify_deb_container.sh"] {
        let metadata = std::fs::metadata(repo_root().join(relative)).unwrap();
        assert!(
            metadata.permissions().mode() & 0o111 != 0,
            "{relative} must be executable"
        );
    }

    let readme = read_repo_file("README.md");
    for expected in [
        "racktui --version",
        "racktui --help",
        "~/.config/racktui/config.toml",
        "~/.local/share/racktui/vault",
        "cargo-deb",
        "3.8.0",
        "rust:1.89.0-bookworm",
        "racktui_<version>-1_<arch>.deb",
        "make deb-check",
        "make deb-check-container",
        "debian:bookworm",
        "debian:trixie",
        "apt install",
        "man racktui",
        "purge",
    ] {
        assert!(
            readme.contains(expected),
            "README missing Debian packaging/CLI documentation: {expected}"
        );
    }
}

#[test]
fn valid_deb_artifact_passes_black_box_verification() {
    let dir = TestDir::new("valid");
    let deb = write_deb_fixture(&dir, "valid", &valid_deb_spec());
    let run = run_deb_verifier(&deb);
    assert_eq!(
        run.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(
        String::from_utf8_lossy(&run.stdout).contains("verified"),
        "stdout: {}",
        String::from_utf8_lossy(&run.stdout)
    );
    assert!(
        String::from_utf8_lossy(&run.stderr).is_empty(),
        "stderr: {}",
        String::from_utf8_lossy(&run.stderr)
    );
}

fn asset_matches(asset: &toml::Value, source: &str, dest: &str, mode: &str) -> bool {
    asset.as_array().is_some_and(|parts| {
        parts.len() == 3
            && parts[0].as_str() == Some(source)
            && parts[1].as_str() == Some(dest)
            && parts[2].as_str() == Some(mode)
    })
}

#[test]
fn man_page_documents_cli_paths_security_and_shortcuts() {
    let raw = read_repo_file("racktui.1");
    assert!(
        raw.starts_with(".\\\"") || raw.starts_with(".TH"),
        "racktui.1 must be a roff man page"
    );
    assert!(raw.contains(".TH RACKTUI 1"), "missing .TH header");
    let rendered = raw.replace("\\-", "-");
    for heading in [
        ".SH NAME",
        ".SH SYNOPSIS",
        ".SH DESCRIPTION",
        ".SH OPTIONS",
        ".SH FILES",
        ".SH SECURITY",
        ".SH SHORTCUTS",
        ".SH ENVIRONMENT",
    ] {
        assert!(rendered.contains(heading), "man page missing {heading}");
    }
    for expected in [
        "--version",
        "-V",
        "--help",
        "-h",
        "~/.config/racktui/config.toml",
        "~/.local/share/racktui/vault",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "Master Password",
        "Backup Code",
        "0600",
        "Ctrl+L",
        "Ctrl+E",
        "Ctrl+B",
        "?",
        "q",
    ] {
        assert!(
            rendered.contains(expected),
            "man page missing {expected}:\n{rendered}"
        );
    }
    let lower = rendered.to_lowercase();
    assert!(lower.contains("launch"), "man page must document launch");
    assert!(
        lower.contains("shortcut"),
        "man page must summarize shortcuts"
    );
}

#[test]
fn cargo_manifest_defines_debian_package_metadata_and_license() {
    let manifest: toml::Value = toml::from_str(&read_repo_file("Cargo.toml")).unwrap();
    let package = &manifest["package"];
    assert_eq!(package["name"].as_str(), Some("racktui"));
    assert_eq!(package["license"].as_str(), Some("Apache-2.0"));

    let description = package["description"].as_str().expect("short description");
    let description_lower = description.to_lowercase();
    assert!(description_lower.contains("terminal"));
    assert!(description_lower.contains("vault"));

    assert_eq!(package["readme"].as_str(), Some("README.md"));
    assert!(repo_root().join("README.md").is_file());

    let authors = package["authors"].as_array().expect("authors array");
    assert!(!authors.is_empty());
    let author = authors[0].as_str().expect("author string");
    assert!(
        author.contains('<') && author.ends_with('>'),
        "author: {author}"
    );

    let deb = &package["metadata"]["deb"];
    assert_eq!(deb["maintainer"].as_str(), Some(author));
    let copyright = deb["copyright"].as_str().expect("copyright");
    assert!(copyright.contains("2026"), "copyright: {copyright}");
    assert_eq!(
        deb["license-file"].as_array().map(|parts| {
            parts
                .iter()
                .map(|part| part.as_str().unwrap())
                .collect::<Vec<_>>()
        }),
        Some(vec!["LICENSE", "4"])
    );
    let extended = deb["extended-description"]
        .as_str()
        .expect("extended description");
    assert!(extended.to_lowercase().contains("vault"));
    assert_eq!(deb["depends"].as_str(), Some("$auto"));
    assert_eq!(deb["section"].as_str(), Some("utils"));
    assert_eq!(deb["priority"].as_str(), Some("optional"));
    assert_eq!(deb["revision"].as_str(), Some("1"));

    let assets = deb["assets"].as_array().expect("assets array");
    assert_eq!(assets.len(), 2, "only binary and man page are packaged");
    assert!(
        assets
            .iter()
            .any(|asset| { asset_matches(asset, "target/release/racktui", "usr/bin/", "755") }),
        "missing /usr/bin/racktui asset: {assets:?}"
    );
    assert!(
        assets.iter().any(|asset| {
            asset_matches(asset, "racktui.1", "usr/share/man/man1/racktui.1", "644")
        }),
        "missing man page asset (cargo-deb compresses to racktui.1.gz): {assets:?}"
    );
    for forbidden in [
        "maintainer-scripts",
        "systemd-units",
        "conf-files",
        "changelog",
        "triggers-file",
    ] {
        assert!(
            deb.get(forbidden).is_none(),
            "package must not configure {forbidden}"
        );
    }

    let license = read_repo_file("LICENSE");
    assert!(license.contains("Apache License"));
    assert!(license.contains("Version 2.0, January 2004"));
    assert!(license.contains("TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION"));
    assert!(license.contains("END OF TERMS AND CONDITIONS"));
}
