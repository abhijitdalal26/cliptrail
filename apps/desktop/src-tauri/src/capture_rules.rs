//! Watcher policy and local examples use the same decision function.
use crate::{settings::Settings, state::AppState};
use clipd_core::pipeline::matches_source;
use tauri::Manager;

pub use clipd_core::pipeline::Format;
pub fn blocked(s: &Settings, source: Option<&str>, format: Format) -> Option<&'static str> {
    let source = source.unwrap_or_default();
    if matches_source(&s.excluded_apps, source) {
        return Some("The source application is excluded.");
    }
    s.formats.blocked(source, format)
}

#[tauri::command]
pub fn preview_capture(
    app: tauri::AppHandle,
    source: String,
    format: Format,
) -> Result<String, String> {
    let state = app.state::<AppState>();
    let _ = state.pipeline()?;
    let capture = state.capture_state();
    let settings = state.settings();
    let decision = if capture.paused {
        "Skipped. Capture is paused."
    } else if capture.skip_next {
        "Skipped. Skip next copy is armed. This preview does not consume it."
    } else if let Some(reason) = blocked(&settings, Some(&source), format) {
        return Ok(format!("Skipped. {reason}"));
    } else if matches!(format, Format::Image) && crate::storage::at_limit(settings.storage_limit_mb)
    {
        "Skipped. The image storage limit has been reached."
    } else if settings.device_only {
        "Eligible for local capture on this device only."
    } else {
        "Eligible for capture. Ordinary clips may sync to paired devices."
    };
    Ok(decision.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn formats_prioritize_exclusions_and_handle_unknown_owners() {
        let mut s = Settings {
            formats: clipd_core::pipeline::FormatRules {
                text_only_apps: vec!["editor*".into()],
                ignore_files: true,
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(blocked(&s, Some("bitwarden.exe"), Format::Text).is_some());
        assert!(blocked(&s, Some("/opt/Editor.exe"), Format::Image).is_some());
        assert!(blocked(&s, Some("editor"), Format::Text).is_none());
        assert!(blocked(&s, None, Format::Image).is_none());
        assert!(blocked(&s, None, Format::Files).is_some());
        s.formats.text_only = true;
        assert!(blocked(&s, None, Format::Image).is_some());
        assert!(
            s.patch(serde_json::json!({"text_only_apps":["/home/path"]}))
                .is_err()
        );
        assert_eq!(s.formats.text_only_apps, ["editor*"]);
    }
}
