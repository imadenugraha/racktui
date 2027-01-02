use crossterm::event::{KeyCode, KeyEvent};

use crate::model::*;
use crate::tunnel;

use super::*;

impl App {
    fn tunnel_form(main: &MainState, tunnel: Option<&Tunnel>) -> FormState {
        let first_host = main
            .data
            .hosts
            .first()
            .map(|h| h.id.clone())
            .unwrap_or_default();
        let fields = vec![
            FormField::text("name", tunnel.map(|t| t.name.clone()).unwrap_or_default()),
            FormField::choice(
                "host",
                main.host_options(),
                tunnel.map(|t| t.host_id.clone()).unwrap_or(first_host),
            ),
            FormField::choice(
                "kind",
                choice_options(&[
                    ("local", "local"),
                    ("remote", "remote"),
                    ("dynamic", "dynamic"),
                ]),
                tunnel.map(|t| t.kind.label()).unwrap_or("local"),
            ),
            FormField::text(
                "bind addr",
                tunnel
                    .map(|t| t.bind_addr.clone())
                    .unwrap_or_else(|| "127.0.0.1".into()),
            ),
            FormField::text(
                "bind port",
                tunnel
                    .map(|t| t.bind_port.to_string())
                    .unwrap_or_else(|| "8080".into()),
            ),
            FormField::text(
                "target host",
                tunnel
                    .map(|t| t.target_host.clone())
                    .unwrap_or_else(|| "127.0.0.1".into()),
            ),
            FormField::text(
                "target port",
                tunnel
                    .map(|t| t.target_port.to_string())
                    .unwrap_or_else(|| "80".into()),
            ),
        ];
        let (title, purpose) = match tunnel {
            Some(t) => (
                format!("Edit tunnel {}", t.name),
                FormPurpose::EditTunnel(t.id.clone()),
            ),
            None => ("New tunnel".into(), FormPurpose::NewTunnel),
        };
        FormState::new(title, purpose, fields)
    }

    pub(super) fn handle_tunnels_key(&mut self, key: KeyEvent) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        match key.code {
            KeyCode::Up => {
                main.tunnel_sel = main.tunnel_sel.saturating_sub(1);
            }
            KeyCode::Down => {
                if main.tunnel_sel + 1 < main.data.tunnels.len() {
                    main.tunnel_sel += 1;
                }
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                if let Some(t) = main.selected_tunnel().cloned() {
                    self.toggle_tunnel(&t.id);
                } else {
                    main.set_error("no tunnel selected");
                }
            }
            KeyCode::Char('n') => {
                if main.data.hosts.is_empty() {
                    main.set_error("add a host before creating tunnels");
                } else {
                    let form = Self::tunnel_form(main, None);
                    main.overlay = Overlay::Form(form);
                }
            }
            KeyCode::Char('e') => {
                if let Some(t) = main.selected_tunnel().cloned() {
                    if main.data.hosts.is_empty() {
                        main.set_error("add a host before creating tunnels");
                    } else {
                        let form = Self::tunnel_form(main, Some(&t));
                        main.overlay = Overlay::Form(form);
                    }
                } else {
                    main.set_error("no tunnel selected");
                }
            }
            KeyCode::Char('d') => {
                if let Some(t) = main.selected_tunnel().cloned() {
                    main.overlay = Overlay::Confirm(ConfirmModal {
                        title: "Delete tunnel".into(),
                        message: format!("Delete tunnel '{}'?", t.name),
                        action: ConfirmAction::DeleteTunnel(t.id),
                    });
                } else {
                    main.set_error("no tunnel selected");
                }
            }
            _ => {}
        }
    }

    fn toggle_tunnel(&mut self, id: &str) {
        let Mode::Main(main) = &mut self.mode else {
            return;
        };
        if let Some(running) = main.running_tunnels.remove(id) {
            running.abort.abort();
            main.tunnel_notes.remove(id);
            main.set_status("tunnel stopped");
            return;
        }
        let Some(tunnel) = main.data.tunnels.iter().find(|t| t.id == id).cloned() else {
            return;
        };
        let Some(host) = main
            .data
            .hosts
            .iter()
            .find(|h| h.id == tunnel.host_id)
            .cloned()
        else {
            main.set_error("tunnel host not found");
            return;
        };
        let key = host
            .key_id
            .as_ref()
            .and_then(|kid| main.data.keys.iter().find(|k| &k.id == kid).cloned());
        let known = main.data.known_hosts.clone();
        let abort = tunnel::spawn_tunnel(tunnel.clone(), host, key, known, self.tx.clone());
        main.tunnel_notes.remove(id);
        main.running_tunnels.insert(
            id.to_string(),
            RunningTunnel {
                abort,
                message: "starting...".into(),
                active: false,
            },
        );
        main.set_status(format!("starting tunnel '{}'", tunnel.name));
    }
}
