use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

const FIXTURE_VERSION: &str = "1.2.3";
const FIXTURE_MAINTAINER: &str = "Fixture Maintainer <fixture@example.com>";

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn python3() -> &'static str {
    if Path::new("/usr/bin/python3").exists() {
        "/usr/bin/python3"
    } else {
        "python3"
    }
}

fn command_available(program: &str, arg: &str) -> bool {
    Command::new(program)
        .arg(arg)
        .output()
        .is_ok_and(|output| output.status.success())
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

fn fixture_manifest(dir: &TestDir) -> PathBuf {
    let path = dir.path().join("Cargo.toml");
    fs::write(
        &path,
        format!(
            "[package]\n\
             name = \"racktui\"\n\
             version = \"{FIXTURE_VERSION}\"\n\
             authors = [\"{FIXTURE_MAINTAINER}\"]\n\
             \n\
             [package.metadata.deb]\n\
             maintainer = \"{FIXTURE_MAINTAINER}\"\n\
             revision = \"1\"\n"
        ),
    )
    .unwrap();
    path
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
    let binary = fake_binary_script(&format!("racktui {FIXTURE_VERSION}"));
    serde_json::json!({
        "control": {
            "Package": "racktui",
            "Version": format!("{FIXTURE_VERSION}-1"),
            "Architecture": host_deb_arch(),
            "Maintainer": FIXTURE_MAINTAINER,
            "Section": "utils",
            "Priority": "optional",
            "Installed-Size": "512",
            "Depends": "libc6 (>= 2.34), libgcc-s1",
            "Description": "Terminal server management TUI with an encrypted Vault\n Racktui stores hosts, keys, tunnels, and known hosts in an encrypted Vault and provides SSH terminals, port forwarding, and SFTP file transfer."
        },
        "files": {
            "usr/bin/racktui": {"content": binary, "mode": 0o755},
            "usr/share/man/man1/racktui.1.gz": {
                "content": ".TH RACKTUI 1\n.SH NAME\nracktui\n.SH OPTIONS\n--version --help\n.SH FILES\n~/.config/racktui/config.toml\n~/.local/share/racktui/vault\n",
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
    let case_dir = dir.path().join(name);
    fs::create_dir_all(&case_dir).unwrap();
    let version = spec["control"]["Version"].as_str().unwrap();
    let arch = spec["control"]["Architecture"].as_str().unwrap();
    let deb_path = case_dir.join(format!("racktui_{version}_{arch}.deb"));
    let spec_path = case_dir.join("fixture.json");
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

fn run_deb_verifier_with(deb: &Path, manifest: &Path, extra_args: &[&str]) -> Output {
    Command::new(python3())
        .arg(repo_root().join("scripts/verify_deb.py"))
        .arg("--manifest")
        .arg(manifest)
        .args(extra_args)
        .arg(deb)
        .output()
        .expect("run verify_deb.py")
}

fn assert_rejected(run: &Output, name: &str) {
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert_eq!(
        run.status.code(),
        Some(1),
        "{name} should be rejected: stderr: {stderr}"
    );
    assert!(
        !stderr.trim().is_empty(),
        "{name} rejection should report an error"
    );
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        write!(&mut out, "{byte:02x}").unwrap();
    }
    out
}

fn synthetic_elf_with_needed(needed: &[&str]) -> Vec<u8> {
    let mut string_table = vec![0u8];
    let mut offsets = Vec::new();
    for library in needed {
        offsets.push(string_table.len() as u64);
        string_table.extend_from_slice(library.as_bytes());
        string_table.push(0);
    }

    let phoff = 64u64;
    let phentsize = 56u16;
    let phnum = 2u16;
    let dynamic_offset = phoff + u64::from(phentsize) * u64::from(phnum);
    let dynamic_entries = needed.len() + 3;
    let dynamic_length = (dynamic_entries * 16) as u64;
    let string_offset = dynamic_offset + dynamic_length;
    let total_length = string_offset + string_table.len() as u64;

    let mut elf = vec![0u8; 64];
    elf[0..4].copy_from_slice(b"\x7fELF");
    elf[4] = 2;
    elf[5] = 1;
    elf[6] = 1;
    elf[16..18].copy_from_slice(&2u16.to_le_bytes());
    elf[18..20].copy_from_slice(&62u16.to_le_bytes());
    elf[20..24].copy_from_slice(&1u32.to_le_bytes());
    elf[32..40].copy_from_slice(&phoff.to_le_bytes());
    elf[52..54].copy_from_slice(&64u16.to_le_bytes());
    elf[54..56].copy_from_slice(&phentsize.to_le_bytes());
    elf[56..58].copy_from_slice(&phnum.to_le_bytes());

    let push_u64 = |bytes: &mut Vec<u8>, value: u64| bytes.extend_from_slice(&value.to_le_bytes());
    let push_u32 = |bytes: &mut Vec<u8>, value: u32| bytes.extend_from_slice(&value.to_le_bytes());

    let phdr = |p_type: u32,
                p_flags: u32,
                p_offset: u64,
                p_vaddr: u64,
                p_filesz: u64,
                p_align: u64,
                out: &mut Vec<u8>| {
        push_u32(out, p_type);
        push_u32(out, p_flags);
        push_u64(out, p_offset);
        push_u64(out, p_vaddr);
        push_u64(out, 0);
        push_u64(out, p_filesz);
        push_u64(out, p_filesz);
        push_u64(out, p_align);
    };
    phdr(1, 4, 0, 0x1000, total_length, 0x1000, &mut elf);
    phdr(
        2,
        6,
        dynamic_offset,
        0x1000 + dynamic_offset,
        dynamic_length,
        8,
        &mut elf,
    );

    for offset in offsets {
        push_u64(&mut elf, 1);
        push_u64(&mut elf, offset);
    }
    push_u64(&mut elf, 5);
    push_u64(&mut elf, 0x1000 + string_offset);
    push_u64(&mut elf, 10);
    push_u64(&mut elf, string_table.len() as u64);
    push_u64(&mut elf, 0);
    push_u64(&mut elf, 0);
    elf.extend_from_slice(&string_table);
    assert_eq!(elf.len() as u64, total_length);
    elf
}

#[test]
fn valid_deb_artifact_passes_black_box_verification() {
    let dir = TestDir::new("valid");
    let manifest = fixture_manifest(&dir);
    let deb = write_deb_fixture(&dir, "valid", &valid_deb_spec());
    let run = run_deb_verifier_with(&deb, &manifest, &[]);
    assert_eq!(
        run.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(
        String::from_utf8_lossy(&run.stderr).is_empty(),
        "stderr: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(
        !String::from_utf8_lossy(&run.stdout).trim().is_empty(),
        "verifier should report success"
    );
}

#[test]
fn optional_changelog_is_accepted_by_verifier() {
    let dir = TestDir::new("changelog");
    let manifest = fixture_manifest(&dir);
    let mut spec = valid_deb_spec();
    spec["files"]["usr/share/doc/racktui/changelog.Debian.gz"] = serde_json::json!({
        "content": "racktui (1.2.3-1) unstable; urgency=medium\n\n  * Initial release.\n\n -- Fixture Maintainer <fixture@example.com>  Thu, 01 Jan 2026 00:00:00 +0000\n",
        "gzip": true,
        "mode": 0o644
    });
    let deb = write_deb_fixture(&dir, "changelog", &spec);
    let run = run_deb_verifier_with(&deb, &manifest, &[]);
    assert_eq!(
        run.status.code(),
        Some(0),
        "optional changelog should be allowed: {}",
        String::from_utf8_lossy(&run.stderr)
    );
}

#[test]
fn invalid_deb_artifacts_are_rejected_by_black_box_verifier() {
    let dir = TestDir::new("invalid");
    let manifest = fixture_manifest(&dir);
    let mut cases: Vec<(&str, serde_json::Value)> = Vec::new();

    let mut spec = valid_deb_spec();
    spec["files"]
        .as_object_mut()
        .unwrap()
        .remove("usr/share/man/man1/racktui.1.gz");
    cases.push(("missing-man", spec));

    let mut spec = valid_deb_spec();
    spec["files"]
        .as_object_mut()
        .unwrap()
        .remove("usr/share/doc/racktui/copyright");
    cases.push(("missing-copyright", spec));

    let mut spec = valid_deb_spec();
    spec["files"]["usr/bin/racktui"]["mode"] = serde_json::json!(0o4755);
    cases.push(("setuid-binary", spec));

    let mut spec = valid_deb_spec();
    spec["files"]["usr/bin/racktui"]["uid"] = serde_json::json!(1000);
    cases.push(("non-root-binary", spec));

    let mut spec = valid_deb_spec();
    spec["files"]["etc/racktui/config.toml"] =
        serde_json::json!({"content": "mouse = true\n", "mode": 0o644});
    cases.push(("config-file", spec));

    let mut spec = valid_deb_spec();
    spec["files"]["usr/share/racktui/vault"] =
        serde_json::json!({"content": "secret\n", "mode": 0o600});
    cases.push(("vault-file", spec));

    let mut spec = valid_deb_spec();
    spec["directories"] = serde_json::json!({"etc/racktui": {"mode": 0o755, "uid": 0, "gid": 0}});
    cases.push(("unexpected-directory", spec));

    let mut spec = valid_deb_spec();
    spec["directories"] = serde_json::json!({"usr/bin": {"mode": 0o755, "uid": 1000, "gid": 0}});
    cases.push(("non-root-directory", spec));

    let mut spec = valid_deb_spec();
    spec["directories"] = serde_json::json!({"usr/bin": {"mode": 0o700, "uid": 0, "gid": 0}});
    cases.push(("insecure-directory-mode", spec));

    let mut spec = valid_deb_spec();
    spec["directories"] = serde_json::json!({"usr/bin": {"mode": 0o2755, "uid": 0, "gid": 0}});
    cases.push(("setgid-directory", spec));

    let mut spec = valid_deb_spec();
    spec["control_files"] =
        serde_json::json!({"postinst": {"content": "#!/bin/sh\n", "mode": 0o755}});
    cases.push(("maintainer-script", spec));

    let mut spec = valid_deb_spec();
    spec["control"]["Section"] = serde_json::json!("misc");
    cases.push(("bad-section", spec));

    let mut spec = valid_deb_spec();
    spec["control"]["Priority"] = serde_json::json!("extra");
    cases.push(("bad-priority", spec));

    let mut spec = valid_deb_spec();
    spec["control"]["Maintainer"] = serde_json::json!("Other Maintainer <other@example.com>");
    cases.push(("wrong-maintainer", spec));

    let mut spec = valid_deb_spec();
    spec["control"]["Architecture"] = serde_json::json!("i386");
    cases.push(("bad-architecture", spec));

    let mut spec = valid_deb_spec();
    spec["control"].as_object_mut().unwrap().remove("Depends");
    cases.push(("missing-depends", spec));

    let mut spec = valid_deb_spec();
    spec["control"]["Depends"] = serde_json::json!("libc6 (>= 2.34)");
    cases.push(("missing-libgcc-dep", spec));

    let mut spec = valid_deb_spec();
    spec["control"]["Depends"] = serde_json::json!("libc6 (>= 2.34), libgcc-s1, libssl3, rustc");
    cases.push(("forbidden-dependency", spec));

    let mut spec = valid_deb_spec();
    spec["control"]["Depends"] = serde_json::json!("libc6 (>= 2.34), libgcc-s1, wl-clipboard");
    cases.push(("forbidden-clipboard-dependency", spec));

    let mut spec = valid_deb_spec();
    spec["control"]["Version"] = serde_json::json!(format!("{FIXTURE_VERSION}-9"));
    cases.push(("bad-version", spec));

    let mut spec = valid_deb_spec();
    spec["control"]["Description"] = serde_json::json!("a generic package\n no useful details");
    cases.push(("bad-description", spec));

    let mut spec = valid_deb_spec();
    spec["files"]["usr/bin/racktui"] = serde_json::json!({
        "content": fake_binary_script("racktui 9.9.9"),
        "mode": 0o755
    });
    cases.push(("wrong-version-output", spec));

    for (name, spec) in cases {
        let deb = write_deb_fixture(&dir, name, &spec);
        let run = run_deb_verifier_with(&deb, &manifest, &[]);
        assert_rejected(&run, name);
    }

    let valid = write_deb_fixture(&dir, "valid-copy", &valid_deb_spec());
    let wrong_name_dir = dir.path().join("wrong-filename");
    fs::create_dir_all(&wrong_name_dir).unwrap();
    let wrong_name =
        wrong_name_dir.join(format!("racktui_{FIXTURE_VERSION}_{}.deb", host_deb_arch()));
    fs::copy(&valid, &wrong_name).unwrap();
    let run = run_deb_verifier_with(&wrong_name, &manifest, &[]);
    assert_rejected(&run, "wrong-filename");
}

#[test]
fn verifier_checks_elf_needed_libraries_against_declared_depends() {
    let dir = TestDir::new("elf-needed");
    let manifest = fixture_manifest(&dir);

    let good_elf = synthetic_elf_with_needed(&["libc.so.6", "libm.so.6", "libgcc_s.so.1"]);
    let mut spec = valid_deb_spec();
    spec["files"]["usr/bin/racktui"] =
        serde_json::json!({"hex": hex_encode(&good_elf), "mode": 0o755});
    let deb = write_deb_fixture(&dir, "good-needed", &spec);
    let run = run_deb_verifier_with(&deb, &manifest, &["--no-exec"]);
    assert_eq!(
        run.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&run.stderr)
    );

    let forbidden_elf = synthetic_elf_with_needed(&["libc.so.6", "libgcc_s.so.1", "libssl.so.3"]);
    let mut spec = valid_deb_spec();
    spec["files"]["usr/bin/racktui"] =
        serde_json::json!({"hex": hex_encode(&forbidden_elf), "mode": 0o755});
    let deb = write_deb_fixture(&dir, "forbidden-needed", &spec);
    let run = run_deb_verifier_with(&deb, &manifest, &["--no-exec"]);
    assert_rejected(&run, "forbidden-needed");

    let unknown_elf = synthetic_elf_with_needed(&["libc.so.6", "libz.so.1"]);
    let mut spec = valid_deb_spec();
    spec["files"]["usr/bin/racktui"] =
        serde_json::json!({"hex": hex_encode(&unknown_elf), "mode": 0o755});
    let deb = write_deb_fixture(&dir, "unknown-needed", &spec);
    let run = run_deb_verifier_with(&deb, &manifest, &["--no-exec"]);
    assert_rejected(&run, "unknown-needed");
}

#[test]
fn container_verifier_validates_manifest_expectations_before_starting_engine() {
    let script = repo_root().join("scripts/verify_deb_container.sh");
    assert!(
        fs::metadata(&script).unwrap().permissions().mode() & 0o111 != 0,
        "container verifier must be executable"
    );
    let no_args = Command::new("sh").arg(&script).output().unwrap();
    assert!(!no_args.status.success());
    assert!(!String::from_utf8_lossy(&no_args.stderr).trim().is_empty());

    if !command_available("dpkg-deb", "--version") {
        return;
    }
    let dir = TestDir::new("container-script");
    let _manifest = fixture_manifest(&dir);
    let deb = write_deb_fixture(&dir, "valid", &valid_deb_spec());

    let else_manifest = dir.path().join("other-Cargo.toml");
    fs::write(
        &else_manifest,
        "[package]\nname = \"racktui\"\nversion = \"9.9.9\"\nauthors = [\"Fixture Maintainer <fixture@example.com>\"]\n[package.metadata.deb]\nmaintainer = \"Fixture Maintainer <fixture@example.com>\"\nrevision = \"1\"\n",
    )
    .unwrap();
    let run = Command::new("sh")
        .arg(&script)
        .arg(&deb)
        .env("MANIFEST", &else_manifest)
        .env("CONTAINER", "/bin/false")
        .output()
        .expect("run container verifier with mismatched manifest");
    assert!(
        !run.status.success(),
        "container verifier must reject artifact that disagrees with manifest expectations"
    );
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains("filename") || stderr.contains("9.9.9") || stderr.contains("Version"),
        "expected independent metadata rejection, got stderr: {stderr}"
    );
}
