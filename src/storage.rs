use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow};
use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "default_auto_lock")]
    pub auto_lock_secs: u64,
    #[serde(default = "default_mouse")]
    pub mouse: bool,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default)]
    pub last_local_dir: Option<String>,
}

fn default_auto_lock() -> u64 {
    300
}
fn default_mouse() -> bool {
    true
}
fn default_theme() -> String {
    "default".into()
}

impl Default for Config {
    fn default() -> Self {
        Self {
            auto_lock_secs: default_auto_lock(),
            mouse: default_mouse(),
            theme: default_theme(),
            last_local_dir: None,
        }
    }
}

pub struct Paths {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
}

impl Paths {
    pub fn discover() -> Result<Self> {
        let dirs = ProjectDirs::from("", "", "racktui")
            .ok_or_else(|| anyhow!("cannot determine config directory"))?;
        Ok(Self {
            config_dir: dirs.config_dir().to_path_buf(),
            data_dir: dirs.data_dir().to_path_buf(),
        })
    }

    pub fn vault(&self) -> PathBuf {
        self.data_dir.join("vault")
    }
    pub fn config(&self) -> PathBuf {
        self.config_dir.join("config.toml")
    }
    pub fn lock(&self) -> PathBuf {
        self.data_dir.join("racktui.lock")
    }

    pub fn ensure_dirs(&self) -> Result<()> {
        fs::create_dir_all(&self.config_dir)?;
        fs::create_dir_all(&self.data_dir)?;
        Ok(())
    }

    pub fn load_config(&self) -> Config {
        match fs::read_to_string(self.config()) {
            Ok(s) => toml::from_str(&s).unwrap_or_default(),
            Err(_) => Config::default(),
        }
    }

    pub fn backup_vault(&self) -> Result<Option<PathBuf>> {
        let vault = self.vault();
        if !vault.exists() {
            return Ok(None);
        }
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let backup = self.data_dir.join(format!("vault.bak-{secs}"));
        let bytes = fs::read(&vault)?;
        write_private(&backup, &bytes)?;
        Ok(Some(backup))
    }
}

pub fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    {
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(&tmp)
            .with_context(|| format!("open {}", tmp.display()))?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    fs::rename(&tmp, path).with_context(|| format!("rename into {}", path.display()))?;
    Ok(())
}

pub fn parse_config_template() -> &'static str {
    "auto_lock_secs = 300\nmouse = true\ntheme = \"default\"\n"
}

/// Prevent two Racktui processes from writing the same vault.
pub struct InstanceLock {
    _file: File,
}

impl InstanceLock {
    pub fn acquire(paths: &Paths) -> Result<Self> {
        paths.ensure_dirs()?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .mode(0o600)
            .open(paths.lock())?;
        // SAFETY: valid open file descriptor.
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc != 0 {
            return Err(anyhow!(
                "another racktui instance is already running (lock: {})",
                paths.lock().display()
            ));
        }
        Ok(Self { _file: file })
    }
}

pub fn disable_core_dumps() {
    let lim = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: valid pointer to a rlimit struct.
    unsafe {
        libc::setrlimit(libc::RLIMIT_CORE, &lim);
    }
}

pub fn copy_to_clipboard(text: &str) {
    // OSC 52 works in most modern terminals without extra tools.
    print!("\x1b]52;c;{}\x07", B64.encode(text.as_bytes()));
    let _ = std::io::stdout().flush();
}

pub fn clear_clipboard() {
    print!("\x1b]52;c;\x07");
    let _ = std::io::stdout().flush();
    // Best-effort native clipboard clear; errors ignored.
    if let Ok(mut child) = std::process::Command::new("wl-copy")
        .arg("--clear")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
    if let Ok(mut child) = std::process::Command::new("xclip")
        .args(["-selection", "clipboard", "-i"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
}
