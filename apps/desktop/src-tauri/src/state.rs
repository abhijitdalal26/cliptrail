//! Shared app state: the pipeline, settings, capture pause, paste target.
//!
//! [`Core`] (pipeline, settings, pause) is what every platform needs. On
//! Android it is process-wide (see `mobile::core`), because the Kotlin
//! capture services ingest through it while no UI is running.
//! [`AppState`] wraps it for Tauri and adds desktop-only window state.

use std::ops::Deref;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
#[cfg(desktop)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Once, RwLock};
#[cfg(desktop)]
use std::time::Instant;

#[cfg(desktop)]
use clipd_capture::{ForeignWindow, WatcherHandle};
use clipd_core::{Millis, Pipeline, PipelineConfig};
use clipd_sync::KeyStore;
use serde::Serialize;
#[cfg(desktop)]
use tauri_plugin_global_shortcut::Shortcut;

use crate::settings::Settings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pause {
    Off,
    Until(Millis),
    Indefinite,
}

#[derive(Debug, Clone, Serialize)]
pub struct CaptureState {
    pub paused: bool,
    pub skip_next: bool,
    pub withheld: bool,
    /// Unix ms when capture resumes on its own; None = until resumed.
    pub until: Option<Millis>,
}

#[cfg(desktop)]
#[derive(Default)]
pub struct Hotkeys {
    pub picker: Option<Shortcut>,
    pub dashboard: Option<Shortcut>,
    pub favorites: Vec<(Shortcut, String)>,
}

/// Pipeline + settings + capture pause: everything capture and the UI share.
pub struct Core {
    pub data_dir: PathBuf,
    pipeline: RwLock<Option<Arc<Pipeline>>>,
    init_error: Mutex<Option<String>>,
    pub settings: Mutex<Settings>,
    /// Excluded apps the core ships by default (shown in Settings).
    pub default_excluded: Mutex<Vec<String>>,
    init_once: Once,
    /// No settings file existed when this process started: a fresh install.
    first_run: std::sync::atomic::AtomicBool,
    /// Holds the key of the encrypted local databases. `None`: the
    /// platform default for this data dir (OS keychain on desktop).
    keystore: Option<Arc<dyn KeyStore>>,
}

pub struct AppState {
    pub searches: Mutex<std::collections::HashMap<String, Arc<std::sync::atomic::AtomicU64>>>,
    core: Arc<Core>,
    /// Window to paste into when the picker confirms.
    #[cfg(desktop)]
    pub paste_target: Mutex<Option<ForeignWindow>>,
    /// Foreground window seen while hovering the tray icon (clicking the tray
    /// focuses the taskbar, so we capture the real target before that).
    #[cfg(desktop)]
    pub hover_target: Mutex<Option<(ForeignWindow, Instant)>>,
    /// When the picker was last hidden (to make tray clicks toggle cleanly).
    #[cfg(desktop)]
    pub picker_generation: std::sync::atomic::AtomicU64,
    #[cfg(desktop)]
    pub picker_hidden_at: Mutex<Option<Instant>>,
    #[cfg(desktop)]
    pub main_effect: AtomicBool,
    #[cfg(desktop)]
    pub picker_effect: AtomicBool,
    #[cfg(desktop)]
    pub watcher: Mutex<Option<WatcherHandle>>,
    #[cfg(desktop)]
    pub hotkeys: Mutex<Hotkeys>,
    /// When ClipTrail last wrote a *transformed* clip (clean link, prettified
    /// JSON…) to the clipboard. The watcher sees our own writes come back;
    /// plain write-backs keep the clip's original source app, transformed
    /// text is new content and is credited to ClipTrail.
    #[cfg(desktop)]
    pub transform_write: Mutex<Option<Instant>>,
    /// Why a global hotkey from the settings isn't registered (e.g. another
    /// app owns it). Shown in Settings and on the dashboard.
    #[cfg(desktop)]
    pub hotkey_error: Mutex<Option<String>>,
}

impl Deref for AppState {
    type Target = Core;
    fn deref(&self) -> &Core {
        &self.core
    }
}

/// Lock a mutex, recovering from poisoning (a panicked holder never leaves
/// our state half-written in a way that matters here).
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// Run `f`, turning a panic into an error. Keeps the app alive while the
/// core / capture crates still have unimplemented stubs.
pub fn guard<T>(what: &str, f: impl FnOnce() -> anyhow::Result<T>) -> Result<T, String> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(format!("{what}: {e:#}")),
        Err(_) => Err(format!("{what}: not available (internal panic)")),
    }
}

impl AppState {
    /// The shared core, for work that must happen off the UI thread.
    #[cfg(desktop)]
    pub fn core_arc(&self) -> Arc<Core> {
        self.core.clone()
    }

    #[cfg(desktop)]
    pub fn new(data_dir: PathBuf) -> AppState {
        AppState::with_core(Arc::new(Core::new(data_dir, None)))
    }

    pub fn with_core(core: Arc<Core>) -> AppState {
        AppState {
            searches: Default::default(),
            core,
            #[cfg(desktop)]
            paste_target: Mutex::new(None),
            #[cfg(desktop)]
            hover_target: Mutex::new(None),
            #[cfg(desktop)]
            picker_generation: Default::default(),
            #[cfg(desktop)]
            picker_hidden_at: Mutex::new(None),
            #[cfg(desktop)]
            main_effect: AtomicBool::new(false),
            #[cfg(desktop)]
            picker_effect: AtomicBool::new(false),
            #[cfg(desktop)]
            watcher: Mutex::new(None),
            #[cfg(desktop)]
            hotkeys: Mutex::new(Hotkeys::default()),
            #[cfg(desktop)]
            transform_write: Mutex::new(None),
            #[cfg(desktop)]
            hotkey_error: Mutex::new(None),
        }
    }

    #[cfg(desktop)]
    pub fn effect(&self, label: &str) -> bool {
        match label {
            "main" => self.main_effect.load(Ordering::Relaxed),
            "picker" => self.picker_effect.load(Ordering::Relaxed),
            _ => false,
        }
    }
}

impl Core {
    pub fn new(data_dir: PathBuf, keystore: Option<Arc<dyn KeyStore>>) -> Core {
        Core {
            keystore,
            data_dir,
            pipeline: RwLock::new(None),
            init_error: Mutex::new(None),
            settings: Mutex::new(Settings::default()),
            default_excluded: Mutex::new(Vec::new()),
            init_once: Once::new(),
            first_run: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// Load settings (creating them on first run) and open the pipeline.
    /// Runs once; later calls are no-ops (Android initializes the core from
    /// whichever component the OS starts first).
    pub fn init(&self) {
        self.init_once.call_once(|| self.load());
    }

    fn load(&self) {
        let loaded = Settings::load(&self.data_dir);
        let settings = match loaded {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!("cannot load settings: {e:#}");
                lock(&self.settings).sync_enabled = false;
                *lock(&self.init_error) = Some(
                    "Cannot read settings.json. Repair the file and restart ClipTrail to resume."
                        .into(),
                );
                return;
            }
        };

        let base = guard("config", || {
            PipelineConfig::with_defaults(self.data_dir.clone())
        });
        let settings = match (&base, settings) {
            (Ok(cfg), None) => {
                // First run: seed settings from the core defaults.
                self.first_run
                    .store(true, std::sync::atomic::Ordering::Relaxed);
                let s = Settings {
                    excluded_apps: cfg.excluded_apps.clone(),
                    sensitive_ttl_minutes: (cfg.sensitive_ttl_ms / 60_000).max(1) as u32,
                    ..Settings::default()
                }
                .normalized();
                if let Err(e) = s.save(&self.data_dir) {
                    tracing::warn!("couldn't save settings: {e:#}");
                }
                s
            }
            (_, Some(s)) => s.normalized(),
            (Err(_), None) => Settings::default(),
        };
        if let Ok(cfg) = &base {
            *lock(&self.default_excluded) = cfg.excluded_apps.clone();
        }
        *lock(&self.settings) = settings.clone();

        match self.open_pipeline(&settings) {
            Ok(p) => {
                *self.pipeline.write().unwrap_or_else(|p| p.into_inner()) = Some(p);
                *lock(&self.init_error) = None;
            }
            Err(e) => {
                tracing::error!("pipeline unavailable: {e}");
                *lock(&self.init_error) = Some(e);
            }
        }
    }

    fn open_pipeline(&self, s: &Settings) -> Result<Arc<Pipeline>, String> {
        guard("opening the clip store", || {
            let mut cfg = PipelineConfig::with_defaults(self.data_dir.clone())?;
            if !clipd_core::dbkey::has_db_key(&cfg.data_dir) {
                let ks = self
                    .keystore
                    .clone()
                    .unwrap_or_else(|| clipd_sync::default_keystore(&cfg.data_dir, &cfg.device_id));
                clipd_sync::unlock_data_dir(&cfg.data_dir, ks.as_ref())?;
            }
            cfg.excluded_apps = s.excluded_apps.clone();
            cfg.device_only = s.device_only;
            cfg.sensitive_ttl_ms = s.sensitive_ttl_minutes as Millis * 60_000;
            cfg.max_image_bytes = if s.max_image_mb == 0 {
                usize::MAX
            } else {
                s.max_image_mb as usize * 1024 * 1024
            };
            Ok(Arc::new(Pipeline::open(cfg)?))
        })
    }

    /// The keystore secrets live in: the injected one (Android, tests) or
    /// the platform default for this data dir.
    #[cfg(desktop)]
    pub fn keystore(&self) -> Result<Arc<dyn KeyStore>, String> {
        if let Some(k) = &self.keystore {
            return Ok(k.clone());
        }
        let id = clipd_sync::local_device_id(&self.data_dir).map_err(|e| format!("{e:#}"))?;
        Ok(clipd_sync::default_keystore(&self.data_dir, &id))
    }

    /// Reopen the pipeline with new config (excluded apps / sensitive TTL).
    #[cfg(desktop)]
    pub fn reload_pipeline(&self) -> Result<(), String> {
        let settings = lock(&self.settings);
        self.verify_settings(&settings)?;
        let p = self.open_pipeline(&settings)?;
        *self.pipeline.write().unwrap_or_else(|p| p.into_inner()) = Some(p);
        *lock(&self.init_error) = None;
        Ok(())
    }

    pub fn pipeline(&self) -> Result<Arc<Pipeline>, String> {
        self.pipeline
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
            .ok_or_else(|| {
                lock(&self.init_error)
                    .clone()
                    .unwrap_or_else(|| "clip store is not ready".into())
            })
    }

    pub fn init_error(&self) -> Option<String> {
        lock(&self.init_error).clone()
    }

    /// True when this launch created the settings (fresh install).
    pub fn is_first_run(&self) -> bool {
        self.first_run.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn settings(&self) -> Settings {
        lock(&self.settings).clone()
    }

    fn verify_settings(&self, current: &Settings) -> Result<(), String> {
        match Settings::load(&self.data_dir) {
            Ok(Some(s)) if s.clone().normalized() == *current => Ok(()),
            Ok(None) if self.is_first_run() => Ok(()),
            _ => Err(
                "Settings changed or cannot be read. Check settings.json and restart ClipTrail."
                    .into(),
            ),
        }
    }

    pub fn change_settings(
        &self,
        change: impl FnOnce(&mut Settings) -> Result<(), String>,
        mut apply: impl FnMut(&Settings, &Settings) -> Result<(), String>,
    ) -> Result<(Settings, Settings), String> {
        let mut current = lock(&self.settings);
        self.verify_settings(&current)?;
        let old = current.clone();
        let mut next = old.clone();
        change(&mut next)?;
        let next = next.normalized();
        if next == old {
            return Ok((old, next));
        }
        let staged = if next.device_only != old.device_only
            || next.excluded_apps != old.excluded_apps
            || next.sensitive_ttl_minutes != old.sensitive_ttl_minutes
            || next.max_image_mb != old.max_image_mb
        {
            Some(self.open_pipeline(&next)?)
        } else {
            None
        };
        if let Err(error) = apply(&old, &next).and_then(|()| {
            next.save(&self.data_dir)
                .map_err(|_| "Couldn't save settings".to_string())
        }) {
            apply(&next, &old).map_err(|_| {
                "Settings failed and shortcuts could not be restored. Restart ClipTrail."
                    .to_string()
            })?;
            return Err(error);
        }
        if let Some(p) = staged {
            *self.pipeline.write().unwrap_or_else(|p| p.into_inner()) = Some(p);
            *lock(&self.init_error) = None;
        }
        *current = next.clone();
        Ok((old, next))
    }

    /// Record the start-at-login choice (see `Settings::start_at_login`).
    #[cfg(any(desktop, test))]
    pub fn remember_autostart(&self, on: bool) {
        if let Err(e) = self.change_settings(
            |s| {
                s.start_at_login = Some(on);
                Ok(())
            },
            |_, _| Ok(()),
        ) {
            tracing::warn!("couldn't save settings: {e:#}");
        }
    }

    pub fn capture_state(&self) -> CaptureState {
        let s = lock(&self.settings);
        let pause = match s.pause_until {
            Some(i64::MAX) => Pause::Indefinite,
            Some(t) if t > clipd_core::now_millis() => Pause::Until(t),
            _ => Pause::Off,
        };
        CaptureState {
            paused: pause != Pause::Off,
            until: if let Pause::Until(t) = pause {
                Some(t)
            } else {
                None
            },
            skip_next: s.skip_next,
            withheld: s.withheld,
        }
    }

    #[cfg(desktop)]
    pub fn skip_change(&self) -> Result<bool, String> {
        let (before, _) = self.change_settings(
            |s| {
                s.withheld = s.skip_next;
                s.skip_next = false;
                Ok(())
            },
            |_, _| Ok(()),
        )?;
        Ok(before.skip_next)
    }

    pub fn is_paused(&self) -> bool {
        self.capture_state().paused
    }

    pub fn set_pause(&self, p: Pause) -> Result<(), String> {
        self.change_settings(
            |s| {
                s.pause_until = match p {
                    Pause::Off => None,
                    Pause::Until(t) => Some(t),
                    Pause::Indefinite => Some(i64::MAX),
                };
                Ok(())
            },
            |_, _| Ok(()),
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_history_reopens_with_source_and_privacy_intact() {
        use clipd_core::{IngestOutcome, ListQuery, RawClip, RawContent, dbkey};
        let dir = std::env::temp_dir().join(format!(
            "ct-offline-{}-{}",
            std::process::id(),
            clipd_core::now_millis()
        ));
        let keys = Arc::new(clipd_sync::MemoryKeyStore::default());
        let samples = [
            (
                "chrome.exe",
                "https://example.org/synthetic",
                Some("<a>synthetic</a>"),
            ),
            ("Code.exe", "fn synthetic() { println!(\"hello\"); }", None),
            ("WindowsTerminal.exe", "cargo test --locked", None),
            (
                "EXCEL.EXE",
                "City\tTotal\r\nPune\t12",
                Some("<table><tr><td>City</td></tr></table>"),
            ),
            ("WINWORD.EXE", "अक्षर 📝", Some("<b>अक्षर 📝</b>")),
        ];
        let mut ids = Vec::new();
        {
            let core = Core::new(dir.clone(), Some(keys.clone()));
            core.init();
            let pipeline = core.pipeline().unwrap();
            let capture = |app: &str, text: &str, html: Option<&str>| {
                pipeline
                    .ingest(RawClip {
                        source_app: Some(app.to_owned()),
                        source_url: None,
                        captured_at: clipd_core::now_millis(),
                        content: RawContent::Text {
                            text: text.to_owned(),
                            html: html.map(str::to_owned),
                        },
                    })
                    .unwrap()
            };
            for (app, body, rich) in samples {
                let IngestOutcome::Stored { id, .. } = capture(app, body, rich) else {
                    panic!("ordinary sample skipped")
                };
                ids.push(id);
            }
            assert!(matches!(
                capture("bitwarden.exe", "excluded sample", None),
                IngestOutcome::Skipped { .. }
            ));
            let IngestOutcome::Stored { id, .. } = capture("chrome.exe", "123456", None) else {
                panic!("OTP not classified")
            };
            assert!(pipeline.store().get(&id).unwrap().unwrap().summary.masked);
            core.set_pause(Pause::Indefinite).unwrap();
        }
        assert_eq!(
            dbkey::db_file_state(&dir.join("clips.db")).unwrap(),
            dbkey::DbFile::Encrypted
        );
        {
            let core = Core::new(dir.clone(), Some(keys));
            core.init();
            assert!(core.is_paused());
            let pipeline = core.pipeline().unwrap();
            let store = pipeline.store();
            for (id, (app, body, rich)) in ids.iter().zip(samples) {
                let row = store.get(id).unwrap().unwrap();
                assert_eq!(row.summary.source_app.as_deref(), Some(app));
                assert_eq!(row.text.as_deref(), Some(body));
                assert_eq!(row.html.as_deref(), rich);
            }
            assert_eq!(store.stats().unwrap().total, 6);
            for term in ["123456", "excluded sample"] {
                assert!(
                    store
                        .list(&ListQuery {
                            search: Some(term.into()),
                            ..Default::default()
                        })
                        .unwrap()
                        .is_empty()
                );
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_settings_write_is_retryable_and_pause_survives_restart() {
        let dir = std::env::temp_dir().join(format!("ct-pause-{}", std::process::id()));
        let core = Core::new(dir.clone(), None);
        *lock(&core.settings) = Settings::default().normalized();
        core.settings().save(&dir).unwrap();
        let tmp = dir.join("settings.json.tmp");
        std::fs::create_dir(&tmp).unwrap();
        assert!(core.set_pause(Pause::Indefinite).is_err());
        assert!(!core.is_paused());
        std::fs::remove_dir(tmp).unwrap();
        core.set_pause(Pause::Indefinite).unwrap();
        let restarted = Core::new(dir.clone(), None);
        *lock(&restarted.settings) = Settings::load(&dir).unwrap().unwrap();
        assert!(restarted.is_paused());
        restarted.set_pause(Pause::Until(1)).unwrap();
        restarted
            .change_settings(
                |s| {
                    s.skip_next = true;
                    Ok(())
                },
                |_, _| Ok(()),
            )
            .unwrap();
        assert!(restarted.skip_change().unwrap());
        assert!(restarted.capture_state().withheld);
        assert!(!restarted.skip_change().unwrap());
        assert!(!restarted.capture_state().withheld);
        assert!(!restarted.is_paused());
        std::fs::write(Settings::path(&dir), "{").unwrap();
        let broken = Core::new(dir.clone(), None);
        broken.init();
        assert!(!broken.is_first_run() && !broken.settings().sync_enabled);
        assert!(broken.pipeline().is_err());
        broken.remember_autostart(true);
        assert_eq!(std::fs::read(Settings::path(&dir)).unwrap(), b"{");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
