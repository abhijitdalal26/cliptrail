//! Global hotkeys (picker + optional dashboard), rebindable from Settings.

use std::str::FromStr;

use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

use crate::settings::Settings;
use crate::state::{AppState, Hotkeys, lock};
use crate::windows::{self, PickerMode};

pub fn plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri_plugin_global_shortcut::Builder::new()
        .with_handler(|app, shortcut, event| {
            if event.state() != ShortcutState::Pressed {
                return;
            }
            let state = app.state::<AppState>();
            let (is_picker, is_dash, favorite) = {
                let h = lock(&state.hotkeys);
                (
                    h.picker.as_ref() == Some(shortcut),
                    h.dashboard.as_ref() == Some(shortcut),
                    h.favorites
                        .iter()
                        .find(|(key, _)| key == shortcut)
                        .map(|(_, id)| id.clone()),
                )
            };
            if is_picker {
                windows::toggle_picker(app, PickerMode::Center, None);
            } else if is_dash {
                windows::toggle_dashboard(app);
            } else if let Some(id) = favorite {
                crate::tray::copy_favorite(app, id);
            }
        })
        .build()
}

fn parse(s: &str) -> Result<Shortcut, String> {
    Shortcut::from_str(s).map_err(|_| format!("“{s}” isn't a valid shortcut"))
}

/// Saved bindings can become unavailable between sessions. Keep every
/// working binding and report the failures together in Settings.
pub fn apply_at_launch(app: &AppHandle, s: &Settings) {
    let gs = app.global_shortcut();
    let state = app.state::<AppState>();
    let _ = gs.unregister_all();
    *lock(&state.hotkeys) = Hotkeys::default();
    let (active, errors) = launch_bindings(s, |key| gs.register(key).is_ok());
    *lock(&state.hotkeys) = active;
    if !errors.is_empty() {
        tracing::warn!(count = errors.len(), "global shortcuts unavailable");
    }
    *lock(&state.hotkey_error) = (!errors.is_empty()).then(|| errors.join(". "));
}

const SLOT_KEYS: [&str; 3] = ["Ctrl+Alt+Shift+1", "Ctrl+Alt+Shift+2", "Ctrl+Alt+Shift+3"];

fn launch_bindings(
    s: &Settings,
    mut register: impl FnMut(Shortcut) -> bool,
) -> (Hotkeys, Vec<String>) {
    let mut errors = Vec::new();
    let mut claimed = Vec::new();
    let mut bind = |label: &str, name: &str| {
        let Ok(key) = parse(name) else {
            errors.push(format!("{label}: invalid shortcut"));
            return None;
        };
        // Reserve a higher-priority combination even if registration fails.
        // A picker press must never unexpectedly copy a favorite.
        if claimed.contains(&key) {
            errors.push(format!(
                "{label}: {name} conflicts with a ClipTrail shortcut"
            ));
            return None;
        }
        claimed.push(key);
        if !register(key) {
            errors.push(format!("{label}: {name} is unavailable"));
            return None;
        }
        Some(key)
    };
    let picker = bind("Picker", &s.picker_shortcut);
    let dashboard = s
        .dashboard_shortcut
        .as_deref()
        .and_then(|name| bind("Dashboard", name));
    let mut favorites = Vec::new();
    for (i, (name, id)) in SLOT_KEYS.into_iter().zip(&s.favorite_slots).enumerate() {
        if let Some(id) = id
            && let Some(key) = bind(&format!("Favorite {}", i + 1), name)
        {
            favorites.push((key, id.clone()));
        }
    }
    (
        Hotkeys {
            picker,
            dashboard,
            favorites,
        },
        errors,
    )
}

fn favorite_keys(
    s: &Settings,
    picker: Shortcut,
    dashboard: Option<Shortcut>,
) -> Result<Vec<(Shortcut, String)>, String> {
    let mut keys = Vec::new();
    for (name, id) in SLOT_KEYS.into_iter().zip(&s.favorite_slots) {
        let Some(id) = id else { continue };
        let key = parse(name)?;
        if key == picker || dashboard == Some(key) {
            return Err(format!("{name} conflicts with a ClipTrail shortcut"));
        }
        keys.push((key, id.clone()));
    }
    Ok(keys)
}

/// Register the hotkeys from `s`, replacing the current ones. On failure
/// nothing new stays registered and the error says which key failed.
pub fn apply(app: &AppHandle, s: &Settings) -> Result<(), String> {
    let picker = parse(&s.picker_shortcut)?;
    let dashboard = s.dashboard_shortcut.as_deref().map(parse).transpose()?;
    if dashboard.as_ref() == Some(&picker) {
        return Err("The picker and dashboard shortcuts must be different".into());
    }

    let favorites = favorite_keys(s, picker, dashboard)?;
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let state = app.state::<AppState>();
    *lock(&state.hotkeys) = Hotkeys::default();

    gs.register(picker)
        .map_err(|_| format!("{} is already in use by another app", s.picker_shortcut))?;
    if let Some(d) = dashboard
        && gs.register(d).is_err()
    {
        let _ = gs.unregister(picker);
        return Err(format!(
            "{} is already in use by another app",
            s.dashboard_shortcut.as_deref().unwrap_or_default()
        ));
    }
    for (key, _) in &favorites {
        if gs.register(*key).is_err() {
            let _ = gs.unregister_all();
            return Err(format!("{key} is already in use by another app"));
        }
    }
    *lock(&state.hotkeys) = Hotkeys {
        favorites,
        picker: Some(picker),
        dashboard,
    };
    *lock(&state.hotkey_error) = None;
    Ok(())
}

/// Settings is recording a new hotkey: release ours so the keys reach the
/// recorder (pressing the current picker combo would otherwise open the
/// picker). `false` registers them again from the saved settings.
pub fn suspend(app: &AppHandle, suspended: bool) {
    let state = app.state::<AppState>();
    if suspended {
        let _ = app.global_shortcut().unregister_all();
        *lock(&state.hotkeys) = Hotkeys::default();
    } else if lock(&state.hotkeys).picker.is_none() {
        let settings = state.settings();
        apply_at_launch(app, &settings);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_bindings_leave_other_actions_and_slot_numbers_intact() {
        let s = Settings {
            favorite_slots: ["first", "second", "third"].map(|id| Some(id.into())),
            ..Settings::default()
        };
        let picker = parse(&s.picker_shortcut).unwrap();
        let dashboard = parse(s.dashboard_shortcut.as_deref().unwrap()).unwrap();
        let [first, second, third] = SLOT_KEYS.map(|key| parse(key).unwrap());
        for unavailable in [picker, dashboard, first, second, third] {
            let (active, errors) = launch_bindings(&s, |key| key != unavailable);
            assert_eq!(errors.len(), 1);
            assert_eq!(active.picker, (picker != unavailable).then_some(picker));
            assert_eq!(
                active.dashboard,
                (dashboard != unavailable).then_some(dashboard)
            );
            let expected = [(first, "first"), (second, "second"), (third, "third")]
                .into_iter()
                .filter(|(key, _)| *key != unavailable)
                .map(|(key, id)| (key, id.to_owned()))
                .collect::<Vec<_>>();
            assert_eq!(active.favorites, expected);
        }
    }

    #[test]
    fn failed_picker_cannot_fall_through_to_duplicate_favorite() {
        let s = Settings {
            picker_shortcut: "Shift+Ctrl+Alt+1".into(),
            dashboard_shortcut: Some("invalid key".into()),
            favorite_slots: [Some("private-id".into()), None, Some("third".into())],
            ..Settings::default()
        };
        let mut attempts = Vec::new();
        let (active, errors) = launch_bindings(&s, |key| {
            attempts.push(key);
            attempts.len() > 1
        });
        let [first, _, third] = SLOT_KEYS.map(|key| parse(key).unwrap());
        assert_eq!(attempts, [first, third]);
        assert_eq!(active.favorites, vec![(third, "third".into())]);
        assert_eq!(errors.len(), 3);
        assert!(errors.iter().all(|e| !e.contains("private-id")));
    }

    #[test]
    fn empty_slots_do_not_shift_keys_or_claim_shortcuts() {
        let mut s = Settings::default();
        let picker = parse(&s.picker_shortcut).unwrap();
        assert!(favorite_keys(&s, picker, None).unwrap().is_empty());
        s.favorite_slots[2] = Some("stable-id".into());
        let third = parse("Shift+Ctrl+Alt+3").unwrap();
        assert_eq!(
            favorite_keys(&s, picker, None).unwrap(),
            vec![(third, "stable-id".into())]
        );
        assert!(favorite_keys(&s, third, None).is_err());
        assert!(favorite_keys(&s, picker, Some(third)).is_err());
    }
}
