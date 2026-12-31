//! Racktui — server management TUI with an encrypted vault.
//!
//! Capability seams live in `crypto`, `storage`, `domain`, `ssh`, `sftp`,
//! `tunnel`, `clipboard`, and the TUI (`app`, `ui`). Maintained specs live in `docs/specs/`:
//! change the spec and add a failing test at the public seam before changing
//! behavior.

pub mod app;
pub mod clipboard;
pub mod crypto;
pub mod domain;
pub mod forms;
pub mod model;
pub mod sftp;
pub mod ssh;
pub mod storage;
pub mod terminal;
pub mod tunnel;
pub mod ui;
pub mod ui_events;
