use racktui::domain::{
    HostKeyVerdict, host_key_verdict, parse_port, parse_tags, trust_known_host, tunnel_route,
    validate_tunnel, visible_host_indices,
};
use racktui::model::{Folder, Host, KnownHost, Tunnel, TunnelKind, VaultData};

fn sample() -> VaultData {
    let f1 = Folder::new("prod".into(), None);
    let f2 = Folder::new("staging".into(), None);
    let mut h1 = Host::new("db-primary".into());
    h1.address = "10.0.0.10".into();
    h1.user = "deploy".into();
    h1.folder_id = Some(f1.id.clone());
    h1.tags = vec!["critical".into(), "MySQL".into()];

    let mut h2 = Host::new("web-edge".into());
    h2.address = "web.example.com".into();
    h2.user = "ubuntu".into();
    h2.folder_id = Some(f2.id.clone());
    h2.tags = vec!["web".into()];

    let mut h3 = Host::new("scratch".into());
    h3.address = "192.168.1.5".into();
    h3.user = "dev".into();
    h3.tags = vec!["lab".into()];

    let mut data = VaultData::default();
    data.hosts = vec![h1, h2, h3];
    data.folders = vec![f1, f2];
    data
}

#[test]
fn visible_hosts_respect_folder_and_case_insensitive_query() {
    let data = sample();
    let prod_id = data.folders[0].id.clone();

    assert_eq!(visible_host_indices(&data, None, ""), vec![0, 1, 2]);
    assert_eq!(visible_host_indices(&data, Some(&prod_id), ""), vec![0]);
    assert_eq!(visible_host_indices(&data, None, "MYSQL"), vec![0]);
    assert_eq!(visible_host_indices(&data, None, "web.example"), vec![1]);
    assert_eq!(visible_host_indices(&data, None, "deploy"), vec![0]);
    assert_eq!(visible_host_indices(&data, None, "lab"), vec![2]);
    assert!(visible_host_indices(&data, Some(&prod_id), "web").is_empty());
}

#[test]
fn parse_tags_trims_dedupes_and_parses_ports() {
    assert_eq!(
        parse_tags(" prod, Web ,prod,, WEB , critical "),
        vec![
            "prod".to_string(),
            "Web".to_string(),
            "critical".to_string()
        ]
    );
    assert!(parse_tags("  ,  ").is_empty());

    assert_eq!(parse_port("22", false).unwrap(), 22);
    assert_eq!(parse_port(" 2222 ", false).unwrap(), 2222);
    assert!(parse_port("0", false).is_err());
    assert_eq!(parse_port("0", true).unwrap(), 0);
    assert!(parse_port("65536", false).is_err());
    assert!(parse_port("abc", false).is_err());
}

#[test]
fn host_key_verdict_and_trust_are_scoped_per_key_type() {
    let mut known = vec![KnownHost {
        address: "10.0.0.10".into(),
        port: 2222,
        key_type: "ssh-ed25519".into(),
        fingerprint: "SHA256:old".into(),
    }];
    assert_eq!(
        host_key_verdict(&known, "10.0.0.10", 2222, "ssh-ed25519", "SHA256:old"),
        HostKeyVerdict::Trusted
    );
    assert_eq!(
        host_key_verdict(&known, "10.0.0.10", 2222, "ssh-ed25519", "SHA256:new"),
        HostKeyVerdict::Mismatch
    );
    assert_eq!(
        host_key_verdict(&known, "10.0.0.11", 2222, "ssh-ed25519", "SHA256:old"),
        HostKeyVerdict::Unknown
    );
    assert_eq!(
        host_key_verdict(&known, "10.0.0.10", 22, "ssh-ed25519", "SHA256:old"),
        HostKeyVerdict::Unknown
    );
    assert_eq!(
        host_key_verdict(&known, "10.0.0.10", 2222, "ssh-rsa", "SHA256:old"),
        HostKeyVerdict::Unknown
    );
    assert_eq!(
        host_key_verdict(&known, "10.0.0.10", 2222, "ssh-rsa", "SHA256:rsa"),
        HostKeyVerdict::Unknown
    );

    trust_known_host(
        &mut known,
        KnownHost {
            address: "10.0.0.10".into(),
            port: 2222,
            key_type: "ssh-ed25519".into(),
            fingerprint: "SHA256:new".into(),
        },
    );
    assert_eq!(known.len(), 1);
    assert_eq!(
        host_key_verdict(&known, "10.0.0.10", 2222, "ssh-ed25519", "SHA256:new"),
        HostKeyVerdict::Trusted
    );

    trust_known_host(
        &mut known,
        KnownHost {
            address: "10.0.0.10".into(),
            port: 2222,
            key_type: "ssh-rsa".into(),
            fingerprint: "SHA256:rsa".into(),
        },
    );
    assert_eq!(known.len(), 2);
    assert_eq!(
        host_key_verdict(&known, "10.0.0.10", 2222, "ssh-ed25519", "SHA256:new"),
        HostKeyVerdict::Trusted
    );
    assert_eq!(
        host_key_verdict(&known, "10.0.0.10", 2222, "ssh-rsa", "SHA256:rsa"),
        HostKeyVerdict::Trusted
    );
    assert_eq!(
        host_key_verdict(&known, "10.0.0.10", 2222, "ssh-rsa", "SHA256:other-rsa"),
        HostKeyVerdict::Mismatch
    );

    trust_known_host(
        &mut known,
        KnownHost {
            address: "10.0.0.10".into(),
            port: 2222,
            key_type: "ssh-rsa".into(),
            fingerprint: "SHA256:rotated-rsa".into(),
        },
    );
    assert_eq!(known.len(), 2);
    assert_eq!(
        host_key_verdict(&known, "10.0.0.10", 2222, "ssh-ed25519", "SHA256:new"),
        HostKeyVerdict::Trusted
    );
    assert_eq!(
        host_key_verdict(&known, "10.0.0.10", 2222, "ssh-rsa", "SHA256:rsa"),
        HostKeyVerdict::Mismatch
    );
    assert_eq!(
        host_key_verdict(&known, "10.0.0.10", 2222, "ssh-rsa", "SHA256:rotated-rsa"),
        HostKeyVerdict::Trusted
    );

    trust_known_host(
        &mut known,
        KnownHost {
            address: "10.0.0.11".into(),
            port: 22,
            key_type: "ssh-ed25519".into(),
            fingerprint: "SHA256:other".into(),
        },
    );
    assert_eq!(known.len(), 3);
}

#[test]
fn tunnel_validation_rules() {
    let mut host = Host::new("bastion".into());
    host.address = "10.0.0.10".into();
    host.user = "deploy".into();
    let hosts = vec![host];
    let host_id = hosts[0].id.clone();

    let mut t = Tunnel::new("db".into(), host_id.clone());
    t.target_host = "db.internal".into();
    t.target_port = 5432;
    assert!(validate_tunnel(&t, &hosts).is_ok());

    t.name = "  ".into();
    assert!(validate_tunnel(&t, &hosts).is_err());
    t.name = "db".into();

    t.host_id = "missing".into();
    assert!(validate_tunnel(&t, &hosts).is_err());
    t.host_id = host_id;

    t.bind_addr = "".into();
    assert!(validate_tunnel(&t, &hosts).is_err());
    t.bind_addr = "127.0.0.1".into();

    t.target_host = "".into();
    assert!(validate_tunnel(&t, &hosts).is_err());
    t.target_host = "db.internal".into();
    t.target_port = 0;
    assert!(validate_tunnel(&t, &hosts).is_err());

    t.target_port = 5432;
    t.bind_port = 0;
    assert!(validate_tunnel(&t, &hosts).is_ok());

    t.kind = TunnelKind::Dynamic;
    t.target_host = "".into();
    t.target_port = 0;
    assert!(validate_tunnel(&t, &hosts).is_ok());

    t.kind = TunnelKind::Remote;
    assert!(validate_tunnel(&t, &hosts).is_err());
    t.target_host = "127.0.0.1".into();
    t.target_port = 3000;
    assert!(validate_tunnel(&t, &hosts).is_ok());
}

#[test]
fn tunnel_route_formatting() {
    let mut t = Tunnel::new("fwd".into(), "host-id".into());
    t.bind_addr = "127.0.0.1".into();
    t.bind_port = 5432;
    t.target_host = "db.internal".into();
    t.target_port = 5432;

    t.kind = TunnelKind::Local;
    assert_eq!(tunnel_route(&t), "127.0.0.1:5432 -> db.internal:5432");
    t.kind = TunnelKind::Remote;
    assert_eq!(tunnel_route(&t), "127.0.0.1:5432 -> db.internal:5432");
    t.kind = TunnelKind::Dynamic;
    assert_eq!(tunnel_route(&t), "socks5 127.0.0.1:5432");
}
