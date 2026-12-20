//! The desktop app's own settings (connection, theme, answer defaults, zoom). Chats, pins,
//! knowledge and Learn progress live in the gateway; this file holds only what is per-device.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::net::Conn;
use crate::theme::ThemePref;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Let the gate decide (quick first, thorough when needed).
    #[default]
    Auto,
    /// Quick answer only.
    Fast,
    /// Thorough answer.
    Slow,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Mode::Auto => "Auto",
            Mode::Fast => "Quick",
            Mode::Slow => "Thorough",
        }
    }
    /// The gateway's `force_mode` value.
    pub fn force(self) -> Option<&'static str> {
        match self {
            Mode::Auto => None,
            Mode::Fast => Some("fast"),
            Mode::Slow => Some("slow"),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Prefs {
    #[serde(default)]
    pub conn: Conn,
    #[serde(default)]
    pub theme: ThemePref,
    #[serde(default)]
    pub mode: Mode,
    #[serde(default)]
    pub show_reasoning: bool,
    #[serde(default)]
    pub advanced: bool,
    #[serde(default = "one")]
    pub zoom: f32,
    #[serde(default = "yes")]
    pub notify: bool,
    #[serde(default = "yes")]
    pub paced: bool,
    #[serde(default)]
    pub last_conv: Option<String>,
}
fn one() -> f32 {
    1.0
}
fn yes() -> bool {
    true
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            conn: Conn::default(),
            theme: ThemePref::System,
            mode: Mode::Auto,
            show_reasoning: false,
            advanced: false,
            zoom: 1.0,
            notify: true,
            paced: true,
            last_conv: None,
        }
    }
}

pub fn dir() -> PathBuf {
    if let Ok(d) = std::env::var("NAFS_DESKTOP_HOME") {
        return PathBuf::from(d);
    }
    if cfg!(target_os = "windows")
        && let Ok(a) = std::env::var("APPDATA")
    {
        return PathBuf::from(a).join("Nafs-Aql");
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    if cfg!(target_os = "macos") {
        PathBuf::from(home).join("Library/Application Support/Nafs-Aql")
    } else {
        PathBuf::from(home).join(".config/nafs-aql")
    }
}

impl Prefs {
    pub fn load() -> Prefs {
        let mut p: Prefs = std::fs::read_to_string(dir().join("desktop.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        // Environment wins, so a test can point at another gateway without touching the file.
        if let Ok(b) = std::env::var("NAFS_GATEWAY") {
            p.conn.base = b;
        }
        if let Ok(t) = std::env::var("NAFS_TOKEN") {
            p.conn.token = t;
        }
        p.zoom = p.zoom.clamp(0.9, 2.0);
        p
    }
    pub fn save(&self) {
        let d = dir();
        let _ = std::fs::create_dir_all(&d);
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let tmp = d.join("desktop.json.tmp");
            if std::fs::write(&tmp, s).is_ok() {
                let _ = std::fs::rename(tmp, d.join("desktop.json"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_or_partial_files_still_load() {
        let p: Prefs = serde_json::from_str(r#"{"theme":"dark"}"#).unwrap();
        assert_eq!(p.theme, ThemePref::Dark);
        assert_eq!(p.zoom, 1.0);
        assert!(p.notify && p.paced);
        assert_eq!(Mode::Slow.force(), Some("slow"));
    }
}
