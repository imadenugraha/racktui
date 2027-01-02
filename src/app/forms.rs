use std::path::PathBuf;

use anyhow::{Result, anyhow, bail};
use russh::keys::ssh_key::LineEnding;
use russh::keys::{Algorithm, PrivateKey};
use zeroize::{Zeroize, Zeroizing};

use crate::crypto::{MIN_PASSWORD_LEN, create_export};
use crate::domain::{parse_port, parse_tags, trust_known_host, validate_tunnel};
use crate::model::*;
use crate::sftp;
use crate::storage;

use super::*;

fn export_passphrase_form(path: PathBuf) -> FormState {
    FormState::new(
        "Export passphrase (cannot be recovered)",
        FormPurpose::ExportPassphrase(path),
        vec![
            FormField::masked("passphrase (min 12)", ""),
            FormField::masked("confirm passphrase", ""),
        ],
    )
}

impl App {
    pub(super) fn submit_current_form(&mut self) {
        self.pending_paste.clear();
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        let Overlay::Form(form) = &main.overlay else {
            return;
        };
        let mut form = form.clone();
        main.overlay = Overlay::None;
        match self.apply_form(&form) {
            Ok(()) => {}
            Err(e) => {
                form.error = Some(format!("{e:#}"));
                if let Mode::Main(main) = &mut self.mode {
                    main.overlay = Overlay::Form(form);
                }
            }
        }
    }

    fn apply_form(&mut self, form: &FormState) -> Result<()> {
        let purpose = form.purpose.clone();
        let val = |i: usize| form.value(i).trim().to_string();
        match purpose {
            FormPurpose::NewHost | FormPurpose::EditHost(_) => {
                let label = val(0);
                let address = val(1);
                let port = parse_port(&val(2), false)?;
                let user = val(3);
                let auth = match val(4).as_str() {
                    "password" => AuthMethod::Password,
                    "agent" => AuthMethod::Agent,
                    _ => AuthMethod::Key,
                };
                if label.is_empty() {
                    bail!("label is required");
                }
                if address.is_empty() {
                    bail!("address is required");
                }
                if user.is_empty() {
                    bail!("user is required");
                }
                let password = if form.value(5).is_empty() {
                    None
                } else {
                    Some(Zeroizing::new(form.value(5).to_string()))
                };
                let key_id = if val(6).is_empty() {
                    None
                } else {
                    Some(val(6))
                };
                let folder_id = if val(7).is_empty() {
                    None
                } else {
                    Some(val(7))
                };
                let tags = parse_tags(&val(8));
                let Mode::Main(main) = &mut self.mode else {
                    bail!("not unlocked")
                };
                if let FormPurpose::EditHost(id) = &purpose {
                    let host = main
                        .data
                        .hosts
                        .iter_mut()
                        .find(|h| &h.id == id)
                        .ok_or_else(|| anyhow!("host not found"))?;
                    host.label = label;
                    host.address = address;
                    host.port = port;
                    host.user = user;
                    host.auth = auth;
                    if let Some(mut old) = host.password.take() {
                        old.zeroize();
                    }
                    host.password = password.map(|password| password.to_string());
                    host.key_id = key_id;
                    host.folder_id = folder_id;
                    host.tags = tags;
                    let id = host.id.clone();
                    main.save_or_error(&self.paths, "host updated");
                    if let Some(pos) = main
                        .visible_host_indices()
                        .iter()
                        .position(|i| main.data.hosts[*i].id == id)
                    {
                        main.host_sel = pos;
                    }
                } else {
                    let mut host = Host::new(label);
                    host.address = address;
                    host.port = port;
                    host.user = user;
                    host.auth = auth;
                    host.password = password.map(|password| password.to_string());
                    host.key_id = key_id;
                    host.folder_id = folder_id.clone();
                    host.tags = tags;
                    let id = host.id.clone();
                    main.data.hosts.push(host);
                    if folder_id.is_some() {
                        main.selected_folder = folder_id;
                    }
                    main.save_or_error(&self.paths, "host added");
                    if let Some(pos) = main
                        .visible_host_indices()
                        .iter()
                        .position(|i| main.data.hosts[*i].id == id)
                    {
                        main.host_sel = pos;
                    }
                }
                Ok(())
            }
            FormPurpose::NewFolder(parent) => {
                let name = val(0);
                if name.is_empty() {
                    bail!("folder name is required");
                }
                let Mode::Main(main) = &mut self.mode else {
                    bail!("not unlocked")
                };
                let dup = main
                    .data
                    .folders
                    .iter()
                    .any(|f| f.parent_id == parent && f.name.eq_ignore_ascii_case(&name));
                if dup {
                    bail!("folder already exists here");
                }
                let folder = Folder::new(name.clone(), parent.clone());
                let id = folder.id.clone();
                main.data.folders.push(folder);
                main.selected_folder = Some(id);
                main.folder_focus = true;
                main.save_or_error(&self.paths, "folder created");
                Ok(())
            }
            FormPurpose::RenameFolder(id) => {
                let name = val(0);
                if name.is_empty() {
                    bail!("folder name is required");
                }
                let Mode::Main(main) = &mut self.mode else {
                    bail!("not unlocked")
                };
                let parent = main
                    .data
                    .folders
                    .iter()
                    .find(|f| f.id == id)
                    .and_then(|f| f.parent_id.clone());
                let dup = main.data.folders.iter().any(|f| {
                    f.id != id && f.parent_id == parent && f.name.eq_ignore_ascii_case(&name)
                });
                if dup {
                    bail!("folder already exists here");
                }
                if let Some(f) = main.data.folders.iter_mut().find(|f| f.id == id) {
                    f.name = name;
                }
                main.save_or_error(&self.paths, "folder renamed");
                Ok(())
            }
            FormPurpose::GenerateKey => {
                let name = val(0);
                if name.is_empty() {
                    bail!("key name is required");
                }
                let mut rng = rand::rng();
                let key = PrivateKey::random(&mut rng, Algorithm::Ed25519)?;
                let private = key.to_openssh(LineEnding::LF)?.to_string();
                let public = key.public_key().to_openssh()?;
                let rec = SshKeyRecord {
                    id: uuid::Uuid::new_v4().to_string(),
                    name,
                    algorithm: key.algorithm().to_string(),
                    private_key: private,
                    public_key: public,
                    passphrase: None,
                };
                let Mode::Main(main) = &mut self.mode else {
                    bail!("not unlocked")
                };
                main.data.keys.push(rec);
                main.key_sel = main.data.keys.len() - 1;
                main.save_or_error(&self.paths, "key generated");
                Ok(())
            }
            FormPurpose::ImportKey => {
                let name = val(0);
                if name.is_empty() {
                    bail!("key name is required");
                }
                let path = Self::expand_path(&val(1));
                let text = std::fs::read_to_string(&path)
                    .map_err(|e| anyhow!("read {}: {e}", path.display()))?;
                let mut key = PrivateKey::from_openssh(&text)
                    .map_err(|e| anyhow!("unsupported/invalid private key: {e}"))?;
                let passphrase = if form.value(2).is_empty() {
                    None
                } else {
                    Some(form.value(2).to_string())
                };
                if key.is_encrypted() {
                    let pass = passphrase
                        .as_deref()
                        .ok_or_else(|| anyhow!("key is encrypted; passphrase required"))?;
                    key = key
                        .decrypt(pass.as_bytes())
                        .map_err(|_| anyhow!("wrong passphrase for key"))?;
                }
                let public = key.public_key().to_openssh()?;
                let rec = SshKeyRecord {
                    id: uuid::Uuid::new_v4().to_string(),
                    name,
                    algorithm: key.algorithm().to_string(),
                    private_key: text,
                    public_key: public,
                    passphrase,
                };
                let Mode::Main(main) = &mut self.mode else {
                    bail!("not unlocked")
                };
                main.data.keys.push(rec);
                main.key_sel = main.data.keys.len() - 1;
                main.save_or_error(&self.paths, "key imported");
                Ok(())
            }
            FormPurpose::NewTunnel | FormPurpose::EditTunnel(_) => {
                let name = val(0);
                let host_id = val(1);
                let kind = match val(2).as_str() {
                    "remote" => TunnelKind::Remote,
                    "dynamic" => TunnelKind::Dynamic,
                    _ => TunnelKind::Local,
                };
                let bind_addr = val(3);
                let bind_port = parse_port(&val(4), true)?;
                let target_host = val(5);
                let target_port = parse_port(&val(6), true)?;
                if host_id.is_empty() {
                    bail!("host is required");
                }
                let mut candidate = Tunnel::new(name, host_id);
                candidate.kind = kind;
                candidate.bind_addr = bind_addr;
                candidate.bind_port = bind_port;
                candidate.target_host = target_host;
                candidate.target_port = target_port;
                let Mode::Main(main) = &mut self.mode else {
                    bail!("not unlocked")
                };
                if let FormPurpose::EditTunnel(id) = &purpose {
                    let existing = main
                        .data
                        .tunnels
                        .iter()
                        .find(|t| &t.id == id)
                        .ok_or_else(|| anyhow!("tunnel not found"))?;
                    if main.running_tunnels.contains_key(&existing.id) {
                        bail!("stop the tunnel before editing it");
                    }
                    candidate.id = existing.id.clone();
                }
                validate_tunnel(&candidate, &main.data.hosts)?;
                if let FormPurpose::EditTunnel(_) = &purpose {
                    if let Some(t) = main.data.tunnels.iter_mut().find(|t| t.id == candidate.id) {
                        *t = candidate;
                    }
                } else {
                    main.data.tunnels.push(candidate);
                    main.tunnel_sel = main.data.tunnels.len() - 1;
                }
                main.save_or_error(&self.paths, "tunnel saved");
                Ok(())
            }
            FormPurpose::SftpMkdir => {
                let name = val(0);
                if name.is_empty() {
                    bail!("directory name is required");
                }
                if name.contains('/') {
                    bail!("name must not contain '/'");
                }
                let Mode::Main(main) = &mut self.mode else {
                    bail!("not unlocked")
                };
                let Some(handle) = main.transfer.handle.clone() else {
                    bail!("not connected to a host");
                };
                let path = sftp::join_path(&main.transfer.remote_path, &name);
                sftp::spawn_op(
                    main.transfer.session_id,
                    handle,
                    sftp::SftpOp::Mkdir(path),
                    self.tx.clone(),
                );
                main.set_status(format!("creating directory {name}..."));
                Ok(())
            }
            FormPurpose::SftpRenameLocal(path) => {
                let name = val(0);
                if name.is_empty() || name.contains('/') {
                    bail!("invalid name");
                }
                let target = path
                    .parent()
                    .map(|p| p.join(&name))
                    .ok_or_else(|| anyhow!("invalid path"))?;
                if target.exists() {
                    bail!("target already exists");
                }
                std::fs::rename(&path, &target)?;
                let Mode::Main(main) = &mut self.mode else {
                    bail!("not unlocked")
                };
                main.transfer.reload_local();
                main.set_status(format!("renamed to {}", target.display()));
                Ok(())
            }
            FormPurpose::SftpRenameRemote(old) => {
                let name = val(0);
                if name.is_empty() || name.contains('/') {
                    bail!("invalid name");
                }
                let Mode::Main(main) = &mut self.mode else {
                    bail!("not unlocked")
                };
                let Some(handle) = main.transfer.handle.clone() else {
                    bail!("not connected to a host");
                };
                let parent = sftp::parent_path(&old);
                let target = sftp::join_path(&parent, &name);
                sftp::spawn_op(
                    main.transfer.session_id,
                    handle,
                    sftp::SftpOp::Rename(old, target),
                    self.tx.clone(),
                );
                main.set_status("renaming...");
                Ok(())
            }
            FormPurpose::TransferConnectHost => {
                let host_id = val(0);
                let Mode::Main(main) = &mut self.mode else {
                    bail!("not unlocked")
                };
                let Some(host) = main.data.hosts.iter().find(|h| h.id == host_id).cloned() else {
                    bail!("host not found");
                };
                let key = host
                    .key_id
                    .as_ref()
                    .and_then(|id| main.data.keys.iter().find(|k| &k.id == id).cloned());
                let known = main.data.known_hosts.clone();
                let old_handle = main.transfer.transfer_reset();
                main.pending_transfer = None;
                main.transfer.host_id = Some(host.id.clone());
                main.transfer.host_label = host.label.clone();
                main.transfer.connecting = true;
                let session_id = main.transfer.session_id;
                main.set_status(format!("connecting sftp to {}...", host.label));
                let abort =
                    sftp::spawn_connect(session_id, old_handle, host, key, known, self.tx.clone());
                main.transfer.connect_abort = Some(abort);
                Ok(())
            }
            FormPurpose::ExportPath => {
                let raw = val(0);
                if raw.is_empty() {
                    bail!("path is required");
                }
                let path = Self::expand_path(&raw);
                if path.exists() {
                    let Mode::Main(main) = &mut self.mode else {
                        bail!("not unlocked")
                    };
                    main.overlay = Overlay::Confirm(ConfirmModal {
                        title: "Overwrite export".into(),
                        message: format!("{} already exists. Overwrite?", path.display()),
                        action: ConfirmAction::ExportOverwrite(path),
                    });
                } else {
                    let Mode::Main(main) = &mut self.mode else {
                        bail!("not unlocked")
                    };
                    main.overlay = Overlay::Form(export_passphrase_form(path));
                }
                Ok(())
            }
            FormPurpose::ExportPassphrase(path) => {
                let pass = Zeroizing::new(form.value(0).to_string());
                if pass.chars().count() < MIN_PASSWORD_LEN {
                    bail!("passphrase must be at least {MIN_PASSWORD_LEN} characters");
                }
                if pass.as_str() != form.value(1) {
                    bail!("passphrases do not match");
                }
                let Mode::Main(main) = &self.mode else {
                    bail!("not unlocked")
                };
                let env = create_export(&main.data, &pass)?;
                let bytes = env.to_bytes()?;
                storage::write_private(&path, &bytes)?;
                let Mode::Main(main) = &mut self.mode else {
                    bail!("not unlocked")
                };
                main.set_status(format!("exported vault to {}", path.display()));
                Ok(())
            }
        }
    }

    pub(super) fn confirm_modal_yes(&mut self) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        let action = match std::mem::replace(&mut main.overlay, Overlay::None) {
            Overlay::Confirm(c) => c.action,
            _ => return,
        };
        match action {
            ConfirmAction::DeleteHost(id) => {
                main.data.hosts.retain(|h| h.id != id);
                let len = main.visible_host_indices().len();
                main.host_sel = main.host_sel.min(len.saturating_sub(1));
                main.save_or_error(&self.paths, "host deleted");
            }
            ConfirmAction::DeleteKey(id) => {
                main.data.keys.retain(|k| k.id != id);
                for h in &mut main.data.hosts {
                    if h.key_id.as_deref() == Some(id.as_str()) {
                        h.key_id = None;
                    }
                }
                main.key_sel = main.key_sel.min(main.data.keys.len().saturating_sub(1));
                main.save_or_error(&self.paths, "key deleted");
            }
            ConfirmAction::DeleteTunnel(id) => {
                if let Some(running) = main.running_tunnels.remove(&id) {
                    running.abort.abort();
                }
                main.tunnel_notes.remove(&id);
                main.data.tunnels.retain(|t| t.id != id);
                main.tunnel_sel = main
                    .tunnel_sel
                    .min(main.data.tunnels.len().saturating_sub(1));
                main.save_or_error(&self.paths, "tunnel deleted");
            }
            ConfirmAction::DeleteFolder(id) => {
                let has_children = main
                    .data
                    .folders
                    .iter()
                    .any(|f| f.parent_id.as_deref() == Some(id.as_str()));
                let has_hosts = main
                    .data
                    .hosts
                    .iter()
                    .any(|h| h.folder_id.as_deref() == Some(id.as_str()));
                if has_children || has_hosts {
                    main.set_error("folder is not empty");
                } else {
                    main.data.folders.retain(|f| f.id != id);
                    main.selected_folder = None;
                    main.host_sel = 0;
                    main.save_or_error(&self.paths, "folder deleted");
                }
            }
            ConfirmAction::SftpDeleteLocal(path) => {
                let res = if path.is_dir() {
                    std::fs::remove_dir(&path)
                } else {
                    std::fs::remove_file(&path)
                };
                match res {
                    Ok(()) => {
                        main.transfer.reload_local();
                        main.set_status(format!("deleted {}", path.display()));
                    }
                    Err(e) => main.set_error(format!("delete failed: {e}")),
                }
            }
            ConfirmAction::SftpDeleteRemote { path, is_dir } => {
                let Some(handle) = main.transfer.handle.clone() else {
                    main.set_error("not connected to a host");
                    return;
                };
                let op = if is_dir {
                    sftp::SftpOp::DeleteDir(path)
                } else {
                    sftp::SftpOp::DeleteFile(path)
                };
                sftp::spawn_op(main.transfer.session_id, handle, op, self.tx.clone());
            }
            ConfirmAction::ExportOverwrite(path) => {
                main.overlay = Overlay::Form(export_passphrase_form(path));
            }
        }
    }

    pub(super) fn host_key_modal_answer(&mut self, accept: bool) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        let modal = match std::mem::replace(&mut main.overlay, Overlay::None) {
            Overlay::HostKey(m) => m,
            _ => return,
        };
        let delivered = modal
            .reply
            .map(|reply| reply.send(accept).is_ok())
            .unwrap_or(false);
        if accept {
            if !delivered {
                main.set_error(format!(
                    "host key not trusted for {}:{}: connection closed; retry",
                    modal.address, modal.port
                ));
                self.show_next_prompt();
                return;
            }
            trust_known_host(
                &mut main.data.known_hosts,
                KnownHost {
                    address: modal.address.clone(),
                    port: modal.port,
                    key_type: modal.key_type.clone(),
                    fingerprint: modal.fingerprint.clone(),
                },
            );
            main.save_or_error(
                &self.paths,
                format!("trusted host key for {}:{}", modal.address, modal.port),
            );
        } else {
            main.set_error(format!(
                "host key rejected for {}:{}",
                modal.address, modal.port
            ));
        }
        self.show_next_prompt();
    }

    fn show_next_prompt(&mut self) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        if matches!(main.overlay, Overlay::None)
            && let Some(next) = main.pending_prompts.pop_front()
        {
            main.overlay = Overlay::HostKey(next);
        }
    }

    pub(super) fn submit_change_password_step(&mut self) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        let Overlay::ChangePassword(flow) = &mut main.overlay else {
            return;
        };
        let step = flow.step;
        let generated = flow.secret.generated;
        match step {
            PwStep::Current => {
                let input = Zeroizing::new(flow.secret.take_text());
                match main.envelope.unlock_password(&input) {
                    Ok(_) => {
                        flow.step = PwStep::New;
                        flow.secret = SecretInput::default();
                        flow.error = None;
                    }
                    Err(_) => {
                        flow.error = Some("wrong master password".into());
                        flow.secret = SecretInput::default();
                    }
                }
            }
            PwStep::New => {
                if flow.secret.text.chars().count() < MIN_PASSWORD_LEN {
                    flow.error = Some(format!(
                        "master password must be at least {MIN_PASSWORD_LEN} characters"
                    ));
                    return;
                }
                flow.first_new.zeroize();
                flow.first_new = flow.secret.take_text();
                flow.step = PwStep::Confirm;
                flow.secret = confirm_secret(&flow.first_new, generated);
                flow.error = None;
            }
            PwStep::Confirm => {
                let input = Zeroizing::new(flow.secret.take_text());
                if input.as_str() != flow.first_new {
                    flow.error = Some("passwords do not match".into());
                    flow.secret = SecretInput::default();
                    return;
                }
                match main.envelope.reencrypt(&main.data, &input) {
                    Ok((env, key, codes)) => {
                        let write = env
                            .to_bytes()
                            .and_then(|b| storage::write_private(&self.paths.vault(), &b));
                        match write {
                            Ok(()) => {
                                main.envelope = env;
                                main.key = key;
                                main.overlay = Overlay::ShowCodes(CodesOverlay::new(codes));
                                main.set_status("master password changed; save new backup codes");
                            }
                            Err(e) => {
                                if let Overlay::ChangePassword(flow) = &mut main.overlay {
                                    flow.error = Some(format!("save vault failed: {e:#}"));
                                }
                            }
                        }
                    }
                    Err(e) => {
                        if let Overlay::ChangePassword(flow) = &mut main.overlay {
                            flow.error = Some(format!("{e:#}"));
                        }
                    }
                }
            }
        }
    }
}
