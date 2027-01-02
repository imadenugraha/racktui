use std::process::Command;

use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use racktui::crypto::{
    BACKUP_CODE_COUNT, Envelope, MIN_PASSWORD_LEN, create_export, create_vault,
    generate_master_password,
};
use racktui::model::{Folder, Host, VaultData};

fn sample_data() -> VaultData {
    let mut data = VaultData::default();
    let mut host = Host::new("web-1".into());
    host.address = "10.0.0.5".into();
    host.user = "deploy".into();
    data.hosts.push(host);
    data.folders.push(Folder::new("prod".into(), None));
    data
}

#[test]
fn vault_key_mlock_failure_helper() {
    if std::env::var_os("RACKTUI_TEST_MLOCK_FAIL").is_none() || unsafe { libc::geteuid() } == 0 {
        return;
    }
    let limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    assert_eq!(
        unsafe { libc::setrlimit(libc::RLIMIT_MEMLOCK, &limit) },
        0,
        "setrlimit RLIMIT_MEMLOCK failed"
    );
    let data = VaultData::default();
    match create_vault(&data, "correct horse battery") {
        Ok(_) => panic!("create_vault must fail closed when mlock fails"),
        Err(error) => assert!(
            format!("{error:#}").contains("mlock"),
            "expected mlock error, got: {error:#}"
        ),
    }
}

#[test]
fn vault_key_mlock_failure_fails_closed() {
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    let exe = std::env::current_exe().unwrap();
    let status = Command::new(exe)
        .args([
            "--exact",
            "vault_spec::vault_key_mlock_failure_helper",
            "--nocapture",
        ])
        .env("RACKTUI_TEST_MLOCK_FAIL", "1")
        .status()
        .unwrap();
    assert!(status.success(), "mlock failure helper failed: {status}");
}

#[test]
fn master_password_roundtrip_and_wrong_password_rejected() {
    let data = sample_data();
    let (env, _key, codes) = create_vault(&data, "correct horse battery").unwrap();
    assert_eq!(codes.len(), BACKUP_CODE_COUNT);

    let bytes = env.to_bytes().unwrap();
    let parsed = Envelope::parse(&bytes).unwrap();
    assert!(parsed.unlock_password("wrong password!!").is_err());

    let (_key, unlocked) = parsed.unlock_password("correct horse battery").unwrap();
    assert_eq!(unlocked.hosts.len(), 1);
    assert_eq!(unlocked.hosts[0].label, "web-1");
    assert_eq!(unlocked.folders[0].name, "prod");
}

#[test]
fn short_master_password_rejected() {
    let short = "x".repeat(MIN_PASSWORD_LEN - 1);
    assert!(create_vault(&sample_data(), &short).is_err());
}

#[test]
fn generate_master_password_meets_strength_rules() {
    let pw = generate_master_password();
    assert_eq!(pw.chars().count(), 20);
    assert!(pw.chars().any(|c| c.is_ascii_uppercase()));
    assert!(pw.chars().any(|c| c.is_ascii_lowercase()));
    assert!(pw.chars().any(|c| c.is_ascii_digit()));
    assert!(pw.chars().any(|c| !c.is_ascii_alphanumeric()));
    assert_ne!(pw, generate_master_password());
}

#[test]
fn backup_codes_unlock_vault() {
    let data = sample_data();
    let (_env, _key, codes) = create_vault(&data, "correct horse battery").unwrap();
    assert_eq!(codes.len(), 10);
    assert!(codes.iter().all(|c| c.contains('-')));

    let env = Envelope::parse(&_env.to_bytes().unwrap()).unwrap();
    let (_k, unlocked, idx) = env.unlock_backup_code(&codes[4]).unwrap();
    assert_eq!(idx, 4);
    assert_eq!(unlocked.hosts[0].address, "10.0.0.5");
    assert!(
        env.unlock_backup_code("AAAA-BBBB-CCCC-DDDD-EEEE-FF")
            .is_err()
    );
}

#[test]
fn rotation_invalidates_old_password_and_codes() {
    let data = sample_data();
    let (env, _key, old_codes) = create_vault(&data, "correct horse battery").unwrap();
    let (new_env, _new_key, new_codes) = env.reencrypt(&data, "another long password").unwrap();

    assert!(new_env.unlock_password("correct horse battery").is_err());
    assert!(new_env.unlock_backup_code(&old_codes[0]).is_err());
    assert!(new_env.unlock_backup_code(&new_codes[0]).is_ok());
    assert!(new_env.unlock_password("another long password").is_ok());
    assert_eq!(new_env.backup_wraps.len(), BACKUP_CODE_COUNT);
}

#[test]
fn export_has_no_backup_codes_and_roundtrips() {
    let data = sample_data();
    let env = create_export(&data, "export passphrase").unwrap();
    assert_eq!(env.kind, "export");
    assert!(env.backup_wraps.is_empty());
    let (_key, unlocked) = env.unlock_password("export passphrase").unwrap();
    assert_eq!(unlocked.hosts[0].label, "web-1");
}

#[test]
fn export_passphrase_enforces_minimum() {
    assert!(create_export(&sample_data(), "short").is_err());
}

#[test]
fn tampered_ciphertext_rejected() {
    let data = sample_data();
    let (mut env, _key, _codes) = create_vault(&data, "correct horse battery").unwrap();
    let mut ct = B64.decode(&env.data_ciphertext).unwrap();
    ct[0] ^= 1;
    env.data_ciphertext = B64.encode(ct);
    assert!(env.unlock_password("correct horse battery").is_err());
}

#[test]
fn parse_rejects_bad_magic_or_version() {
    let data = sample_data();
    let (mut env, _key, _codes) = create_vault(&data, "correct horse battery").unwrap();
    env.magic = "not-racktui".into();
    assert!(Envelope::parse(&env.to_bytes().unwrap()).is_err());

    env.magic = "racktui-vault".into();
    env.version = 999;
    assert!(Envelope::parse(&env.to_bytes().unwrap()).is_err());
    assert!(Envelope::parse(b"not json").is_err());
}

#[test]
fn parse_rejects_duplicate_or_out_of_range_backup_wrap_ids() {
    let data = sample_data();
    let (mut env, _key, _codes) = create_vault(&data, "correct horse battery").unwrap();
    env.backup_wraps[1].id = env.backup_wraps[0].id;
    assert!(Envelope::parse(&env.to_bytes().unwrap()).is_err());

    let (mut env, _key, _codes) = create_vault(&data, "correct horse battery").unwrap();
    env.backup_wraps[0].id = BACKUP_CODE_COUNT as u32;
    assert!(Envelope::parse(&env.to_bytes().unwrap()).is_err());
}

#[test]
fn with_data_preserves_unlock_paths() {
    let data = sample_data();
    let (env, key, codes) = create_vault(&data, "correct horse battery").unwrap();
    let mut updated = data.clone();
    updated.hosts[0].label = "web-updated".into();

    let saved = env.with_data(&updated, &key).unwrap();
    let unlocked = saved.unlock_password("correct horse battery").unwrap().1;
    assert_eq!(unlocked.hosts[0].label, "web-updated");
    let unlocked_by_code = saved.unlock_backup_code(&codes[1]).unwrap().1;
    assert_eq!(unlocked_by_code.hosts[0].label, "web-updated");
}
