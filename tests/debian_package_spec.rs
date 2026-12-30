use std::collections::BTreeMap;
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
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

fn python3() -> &'static str {
    if Path::new("/usr/bin/python3").exists() {
        "/usr/bin/python3"
    } else {
        "python3"
    }
}

fn write_executable(path: &Path, content: &str) {
    fs::write(path, content).unwrap();
    let mut perms = fs::metadata(path).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).unwrap();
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

fn cargo_manifest() -> toml::Value {
    toml::from_str(&read_repo_file("Cargo.toml")).unwrap()
}

fn cargo_package_fields() -> (String, String) {
    let manifest = cargo_manifest();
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
            "Depends": "libc6 (>= 2.34), libgcc-s1",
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

fn run_deb_verifier(deb: &Path) -> Output {
    run_deb_verifier_with(deb, &[])
}

fn run_deb_verifier_with(deb: &Path, extra_args: &[&str]) -> Output {
    Command::new(python3())
        .arg(repo_root().join("scripts/verify_deb.py"))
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
    let deb = write_deb_fixture(&dir, "valid", &valid_deb_spec());
    let run = run_deb_verifier(&deb);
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
fn invalid_deb_artifacts_are_rejected_by_black_box_verifier() {
    let dir = TestDir::new("invalid");
    let (version, _) = cargo_package_fields();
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
    spec["control"].as_object_mut().unwrap().remove("Depends");
    cases.push(("missing-depends", spec));

    let mut spec = valid_deb_spec();
    spec["control"]["Depends"] = serde_json::json!("libc6 (>= 2.34)");
    cases.push(("missing-libgcc-dep", spec));

    let mut spec = valid_deb_spec();
    spec["control"]["Depends"] = serde_json::json!("libc6 (>= 2.34), libgcc-s1, libssl3, rustc");
    cases.push(("forbidden-dependency", spec));

    let mut spec = valid_deb_spec();
    spec["control"]["Version"] = serde_json::json!(format!("{version}-9"));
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
        let run = run_deb_verifier(&deb);
        assert_rejected(&run, name);
    }

    let valid = write_deb_fixture(&dir, "valid-copy", &valid_deb_spec());
    let wrong_name_dir = dir.path().join("wrong-filename");
    fs::create_dir_all(&wrong_name_dir).unwrap();
    let wrong_name = wrong_name_dir.join(format!("racktui_{version}_{}.deb", host_deb_arch()));
    fs::copy(&valid, &wrong_name).unwrap();
    let run = run_deb_verifier(&wrong_name);
    assert_rejected(&run, "wrong-filename");
}

#[test]
fn verifier_checks_elf_needed_libraries_against_declared_depends() {
    let dir = TestDir::new("elf-needed");

    let good_elf = synthetic_elf_with_needed(&["libc.so.6", "libm.so.6", "libgcc_s.so.1"]);
    let mut spec = valid_deb_spec();
    spec["files"]["usr/bin/racktui"] =
        serde_json::json!({"hex": hex_encode(&good_elf), "mode": 0o755});
    let deb = write_deb_fixture(&dir, "good-needed", &spec);
    let run = run_deb_verifier_with(&deb, &["--no-exec"]);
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
    let run = run_deb_verifier_with(&deb, &["--no-exec"]);
    assert_rejected(&run, "forbidden-needed");

    let unknown_elf = synthetic_elf_with_needed(&["libc.so.6", "libz.so.1"]);
    let mut spec = valid_deb_spec();
    spec["files"]["usr/bin/racktui"] =
        serde_json::json!({"hex": hex_encode(&unknown_elf), "mode": 0o755});
    let deb = write_deb_fixture(&dir, "unknown-needed", &spec);
    let run = run_deb_verifier_with(&deb, &["--no-exec"]);
    assert_rejected(&run, "unknown-needed");
}

fn clean_roff(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('-') => out.push('-'),
            Some(' ') => out.push(' '),
            Some('&') => {}
            Some('f') => {
                if chars.peek() == Some(&'(') {
                    chars.next();
                    chars.next();
                    chars.next();
                } else {
                    chars.next();
                }
            }
            Some(_) => {}
            None => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn parse_roff(source: &str) -> (String, BTreeMap<String, String>) {
    let mut title = String::new();
    let mut sections: BTreeMap<String, String> = BTreeMap::new();
    let mut current: Option<String> = None;

    let append = |key: &str, text: &str, sections: &mut BTreeMap<String, String>| {
        if text.is_empty() {
            return;
        }
        let body = sections.entry(key.to_string()).or_default();
        if !body.is_empty() {
            body.push(' ');
        }
        body.push_str(text);
    };

    for raw in source.lines() {
        let line = raw.trim_end();
        if line.starts_with(".\\\"") || line.starts_with("\\\"") {
            continue;
        }
        if let Some(rest) = line.strip_prefix(".TH ") {
            title = clean_roff(rest);
            continue;
        }
        if let Some(rest) = line.strip_prefix(".SH ") {
            let heading = clean_roff(rest).to_uppercase();
            sections.entry(heading.clone()).or_default();
            current = Some(heading);
            continue;
        }
        if matches!(
            line,
            ".PP" | ".TP" | ".br" | ".sp" | ".RS" | ".RE" | ".nf" | ".fi"
        ) {
            if let Some(key) = current.as_ref() {
                append(key, " ", &mut sections);
            }
            continue;
        }
        let text = if let Some(macro_line) = line.strip_prefix('.') {
            let rest = macro_line
                .split_once(' ')
                .map(|(_, body)| body)
                .unwrap_or("");
            clean_roff(rest)
        } else {
            clean_roff(line)
        };
        if let Some(key) = current.as_ref() {
            append(key, &text, &mut sections);
        }
    }
    (title, sections)
}

fn is_name_email(value: &str) -> bool {
    let Some(start) = value.rfind('<') else {
        return false;
    };
    let Some(email) = value[start + 1..].strip_suffix('>') else {
        return false;
    };
    !value[..start].trim().is_empty()
        && email.contains('@')
        && !email.contains('<')
        && !email.contains('>')
        && !email.contains(' ')
}

#[test]
fn man_page_documents_cli_paths_security_and_shortcuts() {
    let (title, sections) = parse_roff(&read_repo_file("racktui.1"));
    let title_tokens = title.split_whitespace().collect::<Vec<_>>();
    assert_eq!(title_tokens.first().copied(), Some("RACKTUI"));
    assert_eq!(title_tokens.get(1).copied(), Some("1"));

    for heading in [
        "NAME",
        "SYNOPSIS",
        "DESCRIPTION",
        "OPTIONS",
        "FILES",
        "ENVIRONMENT",
        "SECURITY",
        "SHORTCUTS",
    ] {
        assert!(
            sections.contains_key(heading),
            "man page missing {heading} section: {:?}",
            sections.keys().collect::<Vec<_>>()
        );
    }
    assert!(sections["NAME"].contains("racktui"));
    assert!(sections["DESCRIPTION"].to_lowercase().contains("launch"));
    assert!(sections["DESCRIPTION"].to_lowercase().contains("vault"));

    for flag in ["--version", "-V", "--help", "-h"] {
        assert!(
            sections["OPTIONS"].contains(flag),
            "OPTIONS missing {flag}: {}",
            sections["OPTIONS"]
        );
    }
    for path in [
        "~/.config/racktui/config.toml",
        "~/.local/share/racktui/vault",
    ] {
        assert!(
            sections["FILES"].contains(path),
            "FILES missing {path}: {}",
            sections["FILES"]
        );
    }
    for variable in ["XDG_CONFIG_HOME", "XDG_DATA_HOME"] {
        assert!(
            sections["ENVIRONMENT"].contains(variable),
            "ENVIRONMENT missing {variable}: {}",
            sections["ENVIRONMENT"]
        );
    }
    for term in ["Master Password", "Backup Code", "0600"] {
        assert!(
            sections["SECURITY"].contains(term),
            "SECURITY missing {term}: {}",
            sections["SECURITY"]
        );
    }
    for shortcut in ["Ctrl+L", "Ctrl+E", "Ctrl+B", "?"] {
        assert!(
            sections["SHORTCUTS"].contains(shortcut),
            "SHORTCUTS missing {shortcut}: {}",
            sections["SHORTCUTS"]
        );
    }
    assert!(
        sections["SHORTCUTS"]
            .split_whitespace()
            .any(|word| word == "q"),
        "SHORTCUTS missing quit shortcut: {}",
        sections["SHORTCUTS"]
    );
}

fn depends_terms(value: &toml::Value) -> Vec<String> {
    match value {
        toml::Value::String(text) => text
            .split(',')
            .map(|term| term.trim().to_string())
            .filter(|term| !term.is_empty())
            .collect(),
        toml::Value::Array(items) => items.iter().flat_map(depends_terms).collect(),
        _ => Vec::new(),
    }
}

fn parse_mode(value: &toml::Value) -> Option<u32> {
    match value {
        toml::Value::String(text) => u32::from_str_radix(text, 8).ok(),
        toml::Value::Integer(number) => u32::try_from(*number).ok(),
        _ => None,
    }
}

fn asset_parts(asset: &toml::Value) -> Option<(String, String, Option<u32>)> {
    if let Some(parts) = asset.as_array() {
        if parts.len() < 2 || parts.len() > 3 {
            return None;
        }
        let source = parts[0].as_str()?.to_string();
        let dest = parts[1].as_str()?.to_string();
        let mode = match parts.get(2) {
            Some(value) => Some(parse_mode(value)?),
            None => None,
        };
        return Some((source, dest, mode));
    }
    let table = asset.as_table()?;
    let source = table.get("source")?.as_str()?.to_string();
    let dest = table.get("dest")?.as_str()?.to_string();
    let mode = match table.get("mode") {
        Some(value) => Some(parse_mode(value)?),
        None => None,
    };
    Some((source, dest, mode))
}

fn effective_dest(source: &str, dest: &str) -> String {
    let mut dest = dest.trim_start_matches('/').to_string();
    if dest.ends_with('/') {
        let file_name = Path::new(source)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        dest.push_str(file_name);
    }
    dest
}

#[test]
fn cargo_manifest_defines_valid_debian_package_contract() {
    let manifest = cargo_manifest();
    let package = &manifest["package"];
    assert_eq!(package["name"].as_str(), Some("racktui"));
    assert_eq!(package["license"].as_str(), Some("Apache-2.0"));

    let description = package["description"].as_str().expect("short description");
    let description_lower = description.to_lowercase();
    for word in ["terminal", "server", "vault"] {
        assert!(
            description_lower.contains(word),
            "short description should mention {word}: {description}"
        );
    }

    let readme = package["readme"].as_str().expect("readme path");
    let readme_path = repo_root().join(readme);
    assert!(
        readme_path.is_file(),
        "readme {} missing",
        readme_path.display()
    );
    assert!(!fs::read_to_string(&readme_path).unwrap().trim().is_empty());

    let authors = package["authors"].as_array().expect("authors array");
    assert!(!authors.is_empty());
    let author = authors[0].as_str().expect("author string");
    assert!(is_name_email(author), "invalid author: {author}");

    let deb = &package["metadata"]["deb"];
    let maintainer = deb["maintainer"].as_str().expect("maintainer");
    assert!(
        is_name_email(maintainer),
        "invalid maintainer: {maintainer}"
    );
    assert_eq!(maintainer, author);

    let copyright = deb["copyright"].as_str().expect("copyright");
    assert!(!copyright.trim().is_empty());

    let (license_path, skip_lines) = match &deb["license-file"] {
        toml::Value::String(path) => (path.as_str(), 0usize),
        toml::Value::Array(parts) => {
            let path = parts
                .first()
                .and_then(|value| value.as_str())
                .expect("license-file path");
            let skip = parts
                .get(1)
                .map(|value| {
                    value
                        .as_str()
                        .and_then(|text| text.parse::<usize>().ok())
                        .or_else(|| {
                            value
                                .as_integer()
                                .and_then(|number| usize::try_from(number).ok())
                        })
                        .expect("license-file skip count")
                })
                .unwrap_or(0);
            (path, skip)
        }
        other => panic!("unsupported license-file metadata: {other:?}"),
    };
    let license_path = repo_root().join(license_path);
    assert!(license_path.is_file(), "license file missing");
    let license = fs::read_to_string(&license_path).unwrap();
    assert!(
        skip_lines < license.lines().count(),
        "skip count past license"
    );
    for marker in [
        "Apache License",
        "Version 2.0",
        "TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION",
        "END OF TERMS AND CONDITIONS",
    ] {
        assert!(license.contains(marker), "LICENSE missing {marker}");
    }

    let extended = deb
        .get("extended-description")
        .or_else(|| deb.get("extended-description-file"))
        .is_some();
    assert!(
        extended,
        "package needs an extended description or readme fallback"
    );
    if let Some(text) = deb
        .get("extended-description")
        .and_then(|value| value.as_str())
    {
        assert!(text.to_lowercase().contains("vault"));
    }

    assert_eq!(deb["section"].as_str(), Some("utils"));
    assert_eq!(deb["priority"].as_str(), Some("optional"));
    let revision = deb["revision"].as_str().expect("revision");
    assert!(!revision.is_empty() && revision.chars().all(|ch| ch.is_ascii_digit()));

    let depends = depends_terms(&deb["depends"]);
    assert!(
        depends.iter().any(|term| term == "$auto"),
        "depends must derive runtime deps with $auto: {depends:?}"
    );
    assert!(
        depends
            .iter()
            .any(|term| term.to_lowercase() == "libgcc-s1"),
        "depends must explicitly declare libgcc-s1: {depends:?}"
    );

    let assets = deb["assets"].as_array().expect("assets array");
    let mut has_binary = false;
    let mut has_man_page = false;
    for asset in assets {
        let (source, dest, mode) =
            asset_parts(asset).unwrap_or_else(|| panic!("unsupported asset entry: {asset:?}"));
        let dest = effective_dest(&source, &dest);
        if dest == "usr/bin/racktui" {
            assert!(
                source.starts_with("target/release/"),
                "binary asset must use cargo-deb target/release prefix: {source}"
            );
            assert_eq!(mode, Some(0o755), "binary asset must be executable");
            has_binary = true;
        } else if dest.starts_with("usr/share/man/man1/racktui.1") {
            assert!(
                repo_root().join(&source).is_file(),
                "man page asset source missing: {source}"
            );
            assert_eq!(mode, Some(0o644), "man page asset must be readable");
            has_man_page = true;
        } else {
            panic!("unexpected packaged asset destination: {dest}");
        }
    }
    assert!(has_binary, "missing /usr/bin/racktui asset: {assets:?}");
    assert!(has_man_page, "missing man page asset: {assets:?}");

    for forbidden in [
        "maintainer-scripts",
        "systemd-units",
        "conf-files",
        "triggers-file",
        "changelog",
    ] {
        assert!(
            deb.get(forbidden).is_none(),
            "package must not configure {forbidden}"
        );
    }
}

#[test]
fn make_help_and_pinned_cargo_deb_guard_work() {
    if !command_available("make", "--version") {
        return;
    }
    let help = Command::new("make")
        .current_dir(repo_root())
        .args(["-s", "help"])
        .output()
        .expect("run make help");
    assert!(
        help.status.success(),
        "make help failed: {}",
        String::from_utf8_lossy(&help.stderr)
    );
    let help_text = String::from_utf8_lossy(&help.stdout);
    for target in ["deb", "deb-container", "deb-check", "deb-check-container"] {
        assert!(help_text.contains(target), "make help missing {target}");
    }

    let dir = TestDir::new("make-deb");
    let bin_dir = dir.path().join("bin");
    fs::create_dir_all(&bin_dir).unwrap();
    let cargo_path = bin_dir.join("cargo");
    let log_path = dir.path().join("cargo.log");
    write_executable(
        &cargo_path,
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexit 0\n",
            log_path.display()
        ),
    );
    write_executable(
        &bin_dir.join("cargo-deb"),
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then printf 'cargo-deb %s\\n' \"${FAKE_CARGO_DEB_VERSION:-3.8.0}\"; exit 0; fi\nexit 1\n",
    );
    let path = format!(
        "{}:{}",
        bin_dir.display(),
        std::env::var("PATH").unwrap_or_default()
    );

    let run_make = |version: &str| {
        Command::new("make")
            .current_dir(repo_root())
            .args(["-s", "deb", &format!("CARGO={}", cargo_path.display())])
            .env("PATH", &path)
            .env("FAKE_CARGO_DEB_VERSION", version)
            .env_remove("CARGO_DEB_VERSION")
            .output()
            .expect("run make deb")
    };

    let wrong = run_make("3.7.0");
    assert!(
        !wrong.status.success(),
        "make deb must reject unpinned cargo-deb: stdout: {} stderr: {}",
        String::from_utf8_lossy(&wrong.stdout),
        String::from_utf8_lossy(&wrong.stderr)
    );
    assert!(
        !log_path.exists() || fs::read_to_string(&log_path).unwrap().trim().is_empty(),
        "cargo must not run when cargo-deb version is wrong"
    );

    let right = run_make("3.8.0");
    assert!(
        right.status.success(),
        "make deb failed with pinned cargo-deb: stdout: {} stderr: {}",
        String::from_utf8_lossy(&right.stdout),
        String::from_utf8_lossy(&right.stderr)
    );
    assert_eq!(
        fs::read_to_string(&log_path).unwrap().trim(),
        "deb --locked"
    );
}

#[test]
fn container_verifier_defaults_to_bookworm_and_trixie_and_rejects_bad_filename() {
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
    let valid = write_deb_fixture(&dir, "valid", &valid_deb_spec());
    let engine = dir.path().join("fake-engine");
    let log_path = dir.path().join("engine.log");
    write_executable(
        &engine,
        &format!(
            "#!/bin/sh\ncat >/dev/null\nprintf '%s\\n' \"$*\" >> '{}'\nexit 0\n",
            log_path.display()
        ),
    );

    let run = Command::new("sh")
        .arg(&script)
        .arg(&valid)
        .env("CONTAINER", &engine)
        .env("FAKE_ENGINE_LOG", &log_path)
        .output()
        .expect("run container verifier with fake engine");
    assert!(
        run.status.success(),
        "container verifier failed: stdout: {} stderr: {}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    let log = fs::read_to_string(&log_path).unwrap();
    let lines = log.lines().collect::<Vec<_>>();
    assert_eq!(lines.len(), 2, "default container images: {log}");
    assert!(lines[0].contains("debian:bookworm"));
    assert!(lines[1].contains("debian:trixie"));

    let (version, _) = cargo_package_fields();
    let bad = dir
        .path()
        .join(format!("racktui_{version}_{}.deb", host_deb_arch()));
    fs::copy(&valid, &bad).unwrap();
    let run = Command::new("sh")
        .arg(&script)
        .arg(&bad)
        .env("CONTAINER", &engine)
        .env("FAKE_ENGINE_LOG", &log_path)
        .output()
        .expect("run container verifier on bad filename");
    assert!(
        !run.status.success(),
        "container verifier must reject non-conventional filename"
    );
}
