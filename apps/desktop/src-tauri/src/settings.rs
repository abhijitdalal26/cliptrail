//! User settings persisted as `settings.json` in the data dir.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Default global hotkey for the quick picker. Change here to change the default.
/// macOS uses Cmd (Win/Linux Ctrl): Spotlight is Cmd+Space, so Cmd+Shift+Space
/// is the classic clipboard-picker slot.
#[cfg(target_os = "macos")]
pub const DEFAULT_PICKER_SHORTCUT: &str = "Cmd+Shift+Space";
#[cfg(not(target_os = "macos"))]
pub const DEFAULT_PICKER_SHORTCUT: &str = "Ctrl+Shift+Space";
/// Default global hotkey for the dashboard (rarely bound by other apps).
/// Not Cmd+Alt+H on macOS: that is "Hide Others" in nearly every app.
#[cfg(target_os = "macos")]
pub const DEFAULT_DASHBOARD_SHORTCUT: &str = "Cmd+Ctrl+H";
#[cfg(not(target_os = "macos"))]
pub const DEFAULT_DASHBOARD_SHORTCUT: &str = "Ctrl+Alt+H";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum PickerLocation {
    #[default]
    Monitor,
    Cursor,
    Primary,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub picker_location: PickerLocation,
    /// Stable local clip IDs only. Never persist aliases or bodies here.
    pub favorite_slots: [Option<String>; 3],
    pub picker_shortcut: String,
    /// None = no dashboard hotkey.
    pub dashboard_shortcut: Option<String>,
    pub theme: Theme,
    /// Delete unpinned clips older than this many days. None = keep forever.
    pub retention_days: Option<u32>,
    /// Copied images that encode to a PNG bigger than this many megabytes
    /// are kept thumbnail-only. 0 = no limit.
    pub max_image_mb: u32,
    pub storage_limit_mb: u32,
    /// Lifetime of sensitive clips (OTPs, keys) in minutes.
    pub sensitive_ttl_minutes: u32,
    /// Lowercased executable / process names whose copies are never stored.
    pub excluded_apps: Vec<String>,
    /// Strip tracking parameters from copied links before they are stored.
    pub clean_links: bool,
    pub device_only: bool,
    pub mcp_live_clipboard: bool,
    /// Absolute epoch milliseconds, or i64::MAX for an indefinite pause.
    pub pause_until: Option<i64>,
    pub skip_next: bool,
    pub withheld: bool,
    pub text_only: bool,
    pub ignore_images: bool,
    pub ignore_files: bool,
    pub text_only_apps: Vec<String>,
    pub keep_copy_dates: bool,
    pub plain_destinations: Vec<String>,
    pub fixed_reuse_order: bool,
    /// Run the LAN sync hub so paired devices share history.
    pub sync_enabled: bool,
    /// TCP port of the sync hub.
    pub sync_port: u16,
    /// Background update check (contacts GitHub). None = never asked yet,
    /// the dashboard offers it once; Some(false) = declined.
    pub auto_update_check: Option<bool>,
    /// Show the notification-area / menu-bar icon. Off: ClipTrail keeps
    /// running and opens from its hotkeys or by launching it again.
    pub show_tray_icon: bool,
    /// The first-launch welcome card was dismissed.
    pub welcome_seen: bool,
    /// The user's order of the sidebar categories (kind names). Empty =
    /// the default order; kinds missing here are shown after these.
    pub kind_order: Vec<String>,
    /// The user's start-at-login choice, so a reinstall (whose uninstaller
    /// removes the login item) can restore it. None = not recorded yet.
    /// Owned by the backend: the dashboard's settings edits never change it.
    pub start_at_login: Option<bool>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            picker_location: PickerLocation::Monitor,
            favorite_slots: Default::default(),
            picker_shortcut: DEFAULT_PICKER_SHORTCUT.into(),
            dashboard_shortcut: Some(DEFAULT_DASHBOARD_SHORTCUT.into()),
            theme: Theme::System,
            retention_days: None,
            max_image_mb: 8,
            storage_limit_mb: 0,
            sensitive_ttl_minutes: 60 * 24,
            excluded_apps: clipd_core::pipeline::DEFAULT_EXCLUDED_APPS
                .iter()
                .map(|s| s.to_string())
                .collect(),
            clean_links: false,
            device_only: false,
            mcp_live_clipboard: false,
            pause_until: None,
            skip_next: false,
            withheld: false,
            text_only: false,
            ignore_images: false,
            ignore_files: false,
            text_only_apps: vec![],
            keep_copy_dates: false,
            plain_destinations: Vec::new(),
            fixed_reuse_order: false,
            sync_enabled: true,
            sync_port: clipd_sync::DEFAULT_PORT,
            auto_update_check: None,
            show_tray_icon: true,
            welcome_seen: false,
            kind_order: Vec::new(),
            start_at_login: None,
        }
    }
}

impl Settings {
    pub fn patch(&mut self, patch: serde_json::Value) -> Result<(), String> {
        let mut merged = serde_json::to_value(&*self).map_err(|_| "Invalid settings")?;
        for (field, value) in patch.as_object().ok_or("Expected settings fields")? {
            if matches!(
                field.as_str(),
                "sync_port"
                    | "sync_enabled"
                    | "start_at_login"
                    | "pause_until"
                    | "skip_next"
                    | "withheld"
            ) || merged.get(field).is_none()
            {
                return Err("Unsupported settings field".into());
            }
            merged[field] = value.clone();
        }
        let next: Settings =
            serde_json::from_value(merged).map_err(|_| "Invalid settings value")?;
        if next.text_only_apps.len() > 64
            || next.text_only_apps.iter().any(|s| {
                s.trim().is_empty()
                    || s.len() > 255
                    || s.contains(['/', '\\', ':'])
                    || s.chars().any(char::is_control)
            })
        {
            return Err("Use up to 64 application names without paths".into());
        }
        *self = next;
        Ok(())
    }

    pub fn path(data_dir: &Path) -> PathBuf {
        data_dir.join("settings.json")
    }

    /// Load settings, or None when the file doesn't exist yet.
    pub fn load(data_dir: &Path) -> Result<Option<Settings>> {
        let path = Self::path(data_dir);
        match std::fs::read(&path) {
            Ok(bytes) => Ok(Some(
                serde_json::from_slice(&bytes).context("settings.json is not valid")?,
            )),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e).context("reading settings.json"),
        }
    }

    pub fn save(&self, data_dir: &Path) -> Result<()> {
        std::fs::create_dir_all(data_dir).context("creating data dir")?;
        let path = Self::path(data_dir);
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?).context("writing settings")?;
        std::fs::rename(&tmp, &path).context("replacing settings.json")?;
        Ok(())
    }

    /// Normalize user input: lowercase + dedupe excluded apps, clamp numbers.
    pub fn normalized(mut self) -> Settings {
        let mut apps: Vec<String> = self
            .excluded_apps
            .iter()
            .map(|a| a.trim().to_lowercase())
            .filter(|a| !a.is_empty())
            .collect();
        apps.sort();
        apps.dedup();
        self.excluded_apps = apps;
        for name in &mut self.text_only_apps {
            *name = name.trim().to_lowercase();
        }
        self.text_only_apps.sort();
        self.text_only_apps.dedup();
        self.sensitive_ttl_minutes = self.sensitive_ttl_minutes.clamp(1, 60 * 24 * 30);
        self.retention_days = self.retention_days.filter(|d| *d > 0);
        self.max_image_mb = self.max_image_mb.min(2048);
        if self.sync_port < 1024 {
            self.sync_port = clipd_sync::DEFAULT_PORT;
        }
        self.picker_shortcut = self.picker_shortcut.trim().to_string();
        self.dashboard_shortcut = self
            .dashboard_shortcut
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let mut seen = Vec::new();
        for k in std::mem::take(&mut self.kind_order) {
            if clipd_core::Kind::parse(&k).is_some() && !seen.contains(&k) {
                seen.push(k);
            }
        }
        self.kind_order = seen;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_from_older_versions_get_new_defaults() {
        // v0.1.2 wrote neither field: keep the tray icon, show the welcome once.
        let s: Settings = serde_json::from_str(r#"{"picker_shortcut":"Ctrl+Shift+V"}"#).unwrap();
        assert_eq!(s.favorite_slots, [None, None, None]);
        assert_eq!(s.picker_shortcut, "Ctrl+Shift+V");
        assert!(s.excluded_apps.iter().any(|a| a == "bitwarden.exe"));
        assert!(s.show_tray_icon);
        assert!(!s.welcome_seen);
        assert!(s.kind_order.is_empty());
        // Not recorded yet: the first launch of this version records it.
        assert_eq!(s.start_at_login, None);
    }

    #[test]
    fn patches_preserve_other_fields_and_reject_owned_settings() {
        let mut s = Settings {
            sync_enabled: false,
            ..Settings::default()
        };
        s.patch(serde_json::json!({"excluded_apps":["private"]}))
            .unwrap();
        s.patch(serde_json::json!({"theme":"dark"})).unwrap();
        assert_eq!(s.excluded_apps, ["private"]);
        assert!(s.patch(serde_json::json!({"sync_enabled":true})).is_err());
        assert!(!s.sync_enabled);
        assert!(!s.mcp_live_clipboard);
    }

    #[test]
    fn kind_order_keeps_known_kinds_once() {
        let s = Settings {
            kind_order: vec![
                "image".into(),
                "bogus".into(),
                "link".into(),
                "image".into(),
            ],
            ..Settings::default()
        }
        .normalized();
        assert_eq!(s.kind_order, ["image", "link"]);
    }
}
