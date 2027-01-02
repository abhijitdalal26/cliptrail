//! ClipTrail app. Desktop: clipboard watcher → clipd-core pipeline, plus the
//! dashboard window, the quick picker, the tray icon and global hotkeys.
//! Android (`mobile`): the same UI and core in one window; capture comes
//! from Kotlin services through JNI into this same library.
//!
//! Rule: never log clip content. Log ids, kinds, sizes.

// Compiled everywhere so its tests run on the desktop CI; used on Android.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod apkupdate;
#[cfg(desktop)]
mod assistants;
#[cfg(desktop)]
mod capture_rules;
mod commands;
#[cfg(desktop)]
mod fileproto;
#[cfg(all(desktop, target_os = "windows"))]
pub(crate) mod firewall;
mod imageproto;
mod maintenance;
#[cfg(mobile)]
mod mobile;
#[cfg(desktop)]
mod ocr;
#[cfg(desktop)]
mod reuse;
#[cfg(desktop)]
mod session;
mod settings;
#[cfg(desktop)]
mod sheet;
#[cfg(desktop)]
mod shortcuts;
mod state;
#[cfg(desktop)]
mod storage;
#[cfg(desktop)]
mod sync;
#[cfg(desktop)]
mod tray;
#[cfg(desktop)]
mod updater;
#[cfg(desktop)]
mod windows;

/// No tray on mobile.
#[cfg(mobile)]
mod tray {
    pub fn refresh(_app: &tauri::AppHandle) {}
    pub fn set_visible(_app: &tauri::AppHandle, _visible: bool) {}
}

#[cfg(desktop)]
use clipd_core::IngestOutcome;
use clipd_core::{RawClip, RawContent};
#[cfg(desktop)]
use tauri::{AppHandle, Emitter, Manager};

#[cfg(desktop)]
use state::{AppState, guard, lock};

/// Passed by the login item so the app starts in the tray.
#[cfg(desktop)]
const HIDDEN_ARG: &str = "--hidden";

/// Show the quick picker (centre mode). Wayland compositors have no global
/// shortcut API an app can register itself; the desktop file and docs
/// suggest binding a DE-level shortcut to `cliptrail --picker`, which
/// reaches the running instance through single_instance.
#[cfg(desktop)]
const PICKER_ARG: &str = "--picker";

#[cfg(mobile)]
#[tauri::mobile_entry_point]
pub fn run() {
    mobile::run();
}

/// `cliptrail --mcp`: the MCP server an AI assistant starts (stdin/stdout;
/// see `assistants`). Never returns.
#[cfg(desktop)]
pub fn run_mcp() -> ! {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()),
        )
        .init();
    match clipd_mcp::serve(&clipd_core::default_data_dir()) {
        Ok(()) => std::process::exit(0),
        Err(e) => {
            eprintln!("cliptrail --mcp: {e:#}");
            std::process::exit(1)
        }
    }
}

/// `cliptrail --firewall-authorize-local`: short-lived elevated Windows helper.
#[cfg(all(desktop, target_os = "windows"))]
pub fn run_firewall_helper() -> Result<(), String> {
    firewall::run_elevated_helper()
}

#[cfg(desktop)]
pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,cliptrail_desktop_lib=info".into()),
        )
        .init();

    let args: Vec<String> = std::env::args().collect();
    let start_hidden = args.iter().any(|a| a == HIDDEN_ARG);
    let want_picker = args.iter().any(|a| a == PICKER_ARG);

    tauri::Builder::default()
        // Must be first: a second launch reaches the running instance here
        // (`cliptrail --picker` opens the picker, anything else the dashboard).
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if args.iter().any(|a| a == PICKER_ARG) {
                windows::toggle_picker(app, windows::PickerMode::Center, None);
            } else {
                windows::show_dashboard(app);
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![HIDDEN_ARG]),
        ))
        .plugin(shortcuts::plugin())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .register_asynchronous_uri_scheme_protocol(imageproto::SCHEME, imageproto::handle)
        .register_asynchronous_uri_scheme_protocol(fileproto::SCHEME, fileproto::handle)
        .manage(AppState::new(clipd_core::default_data_dir()))
        .manage(sync::SyncState::default())
        .manage(updater::UpdaterState::default())
        .setup(move |app| {
            // Menu-bar app on macOS: no Dock icon / Cmd+Tab entry (LSUIElement
            // in Info.plist covers cold start; the runtime call covers dev).
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let handle = app.handle().clone();
            let state = app.state::<AppState>();
            state.init();

            // Start at login. Fresh install: on, as other clipboard managers
            // do (the welcome card shows the toggle, one click to undo).
            // Reinstall: the uninstaller removed the login item, so put it
            // back if the user had it on. Not in dev builds, which would
            // register the debug binary.
            if !cfg!(debug_assertions) {
                use tauri_plugin_autostart::ManagerExt as _;
                let al = app.autolaunch();
                let enabled = al.is_enabled().unwrap_or(false);
                let wanted = if state.is_first_run() {
                    Some(true)
                } else {
                    state.settings().start_at_login
                };
                match wanted {
                    Some(true) if !enabled => match al.enable() {
                        Ok(()) => state.remember_autostart(true),
                        Err(e) => tracing::warn!("couldn't enable start at login: {e}"),
                    },
                    Some(_) => {}
                    // Installs from before the choice was recorded.
                    None => state.remember_autostart(enabled),
                }
            }

            windows::create_windows(&handle, start_hidden && !want_picker)?;
            tray::create(&handle)?;

            if want_picker {
                windows::toggle_picker(&handle, windows::PickerMode::Center, None);
            }

            shortcuts::apply_at_launch(&handle, &state.settings());

            start_watcher(&handle);
            maintenance::spawn(handle.clone());
            sync::start_if_enabled(&handle);
            updater::spawn(handle.clone());
            Ok(())
        })
        .invoke_handler(session::guarded(tauri::generate_handler![
            ocr::search_image_text,
            ocr::cancel_image_search,
            commands::list_clips,
            commands::get_clip,
            commands::stats,
            commands::day_counts,
            commands::source_apps,
            commands::set_alias,
            commands::set_pinned,
            commands::list_collections,
            commands::create_collection,
            commands::update_collection,
            commands::reorder_collections,
            commands::delete_collection,
            commands::set_clip_collection,
            commands::delete_clip,
            commands::list_trash,
            commands::restore_clip,
            commands::purge_clip,
            commands::empty_trash,
            commands::save_image,
            commands::clear_count,
            commands::clear_history,
            commands::copy_clip,
            commands::copy_joined,
            commands::copy_draft,
            commands::save_draft,
            sheet::copy_table,
            storage::storage_usage,
            session::private_session,
            session::session_activity,
            commands::saved_searches,
            commands::local_labels,
            capture_rules::preview_capture,
            commands::copy_dates,
            commands::local_deadline,
            commands::file_queue,
            commands::review_filing,
            commands::paste_clip,
            commands::picker_format,
            commands::transform_clip,
            commands::clip_actions,
            commands::hide_picker,
            commands::show_dashboard,
            commands::open_url,
            commands::reveal_path,
            commands::open_data_dir,
            assistants::ai_session,
            assistants::ai_authorize,
            commands::ai_clients,
            commands::ai_connect,
            commands::ai_disconnect,
            commands::ai_connect_all,
            commands::ai_disconnect_all,
            commands::ai_config_snippet,
            commands::get_autostart,
            commands::set_autostart,
            commands::quit_app,
            commands::capture_state,
            commands::skip_next_copy,
            commands::pause_capture,
            commands::resume_capture,
            commands::accessibility_state,
            commands::open_accessibility_settings,
            commands::window_effects,
            commands::set_window_theme,
            commands::suspend_hotkeys,
            commands::backend_status,
            commands::retry_watcher,
            commands::lock_status,
            commands::lock_unlock,
            commands::lock_enable,
            commands::lock_change,
            commands::lock_disable,
            commands::get_settings,
            commands::update_settings,
            sync::sync_status,
            sync::sync_set_enabled,
            sync::sync_set_port,
            sync::sync_restart,
            sync::sync_reconnect,
            sync::phone_create_offer,
            sync::phone_revoke,
            sync::phone_cancel_offer,
            sync::phone_send,
            sync::phone_policy,
            sync::phone_clear_transfers,
            sync::sync_create_offer,
            sync::sync_cancel_offer,
            sync::sync_revoke,
            sync::sync_relay_check,
            sync::sync_relay_add,
            sync::sync_relay_remove,
            updater::update_check,
            updater::update_pending,
            updater::update_install,
        ]))
        .build(tauri::generate_context!())
        .expect("error while building ClipTrail")
        .run(|_app, _event| {
            // Launching ClipTrail again from Finder/Launchpad reopens the
            // dashboard (the way back when the menu-bar icon is hidden).
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = _event {
                windows::show_dashboard(_app);
            }
        });
}

#[cfg(desktop)]
fn start_watcher(app: &AppHandle) {
    let state = app.state::<AppState>();
    let mut slot = lock(&state.watcher);
    if slot.as_ref().is_some_and(|h| h.is_running()) {
        return;
    }
    slot.take();
    let app2 = app.clone();
    match guard("clipboard watcher", || {
        clipd_capture::spawn_watcher(move |raw| on_raw_clip(&app2, raw))
    }) {
        Ok(h) => *slot = Some(h),
        Err(e) => tracing::error!("{e}"),
    }
}

/// "Clean tracking parameters from links": rewrite a copied bare link before
/// it is stored (the clip keeps the cleaned URL; the HTML flavor would still
/// carry the old one, so it is dropped when the text changed).
pub(crate) fn clean_copied_link(raw: &mut RawClip) {
    let RawContent::Text { text, html } = &mut raw.content else {
        return;
    };
    if clipd_core::classify_text(text).kind != clipd_core::Kind::Link {
        return;
    }
    if let Ok(clean) = clipd_core::apply_transform(clipd_core::Transform::CleanUrl, text)
        && clean != text.trim()
    {
        *text = clean;
        *html = None;
    }
}

/// True when `app` (an executable name from the capture backend) is this
/// process, i.e. ClipTrail itself put the content on the clipboard.
#[cfg(desktop)]
fn is_own_exe(app: &str) -> bool {
    static OWN: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    OWN.get_or_init(|| {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
    })
    .as_deref()
    .is_some_and(|own| own.eq_ignore_ascii_case(app))
}

#[cfg(any(windows, target_os = "linux"))]
struct ScreenshotSlot;

#[cfg(any(windows, target_os = "linux"))]
static MATCHING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(any(windows, target_os = "linux"))]
impl Drop for ScreenshotSlot {
    fn drop(&mut self) {
        MATCHING.store(false, std::sync::atomic::Ordering::Release);
    }
}

/// A copied image may be a screenshot the OS also saved to disk: find that
/// file (it can land a moment after the clipboard) and link the clip to it.
#[cfg(any(windows, target_os = "linux"))]
fn link_screenshot(
    app: AppHandle,
    id: String,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    permit: ScreenshotSlot,
) {
    let captured = std::time::SystemTime::now();
    let _ = std::thread::Builder::new()
        .name("cliptrail-screenshot".into())
        .spawn(move || {
            let _permit = permit;
            let Some(path) =
                clipd_capture::screenshot::wait_for_screenshot(width, height, &rgba, captured)
            else {
                return;
            };
            let Ok(p) = app.state::<AppState>().pipeline() else {
                return;
            };
            match p.link_image_file(&id, &path.to_string_lossy()) {
                Ok(true) => {
                    tracing::debug!(%id, "image linked to its screenshot file");
                    commands::notify_updated(&app);
                }
                Ok(false) => {}
                Err(e) => tracing::warn!("linking screenshot: {e}"),
            }
        });
}

#[cfg(desktop)]
fn on_raw_clip(app: &AppHandle, raw: RawClip) {
    let state = app.state::<AppState>();
    if state.is_paused() {
        tracing::debug!("capture paused; dropped a clipboard change");
        return;
    }
    let Ok(p) = state.pipeline() else { return };
    let capture = state.capture_state();
    if capture.skip_next || capture.withheld {
        let skipped = state.skip_change();
        let _ = app.emit("capture-changed", state.capture_state());
        tray::refresh(app);
        if skipped.unwrap_or(true) {
            return;
        }
    }
    let settings = state.settings();
    let format = capture_rules::Format::from(&raw.content);
    if capture_rules::blocked(&settings, raw.source_app.as_deref(), format).is_some() {
        return;
    }
    match reuse::classify(&raw.content, settings.fixed_reuse_order) {
        reuse::Action::Ignore => return,
        reuse::Action::Bump(id) => {
            if p.store().note_reuse(&id, raw.captured_at).unwrap_or(false) {
                commands::notify_updated(app);
            }
            return;
        }
        reuse::Action::Capture => {}
    }
    if matches!(&raw.content, clipd_core::RawContent::Image { .. })
        && storage::at_limit(settings.storage_limit_mb)
    {
        let _ = app.emit("image-budget", ());
        return;
    }
    let mut raw = raw;
    let own = raw.source_app.as_deref().is_some_and(is_own_exe);
    let copied_at = raw.captured_at;
    if own {
        // Our own write-back coming round. A plain write-back bumps the
        // existing clip; `None` keeps its original source app. Transformed
        // text is new content, credited to ClipTrail.
        let transformed = lock(&state.transform_write)
            .take()
            .is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(3));
        if !transformed {
            raw.source_app = None;
        }
    }
    if settings.clean_links {
        clean_copied_link(&mut raw);
    }
    #[cfg(any(windows, target_os = "linux"))]
    let shot = match &raw.content {
        clipd_core::RawContent::Image {
            width,
            height,
            rgba,
        } if rgba.len() <= 48 * 1024 * 1024
            && !MATCHING.swap(true, std::sync::atomic::Ordering::AcqRel) =>
        {
            Some((*width, *height, rgba.clone(), ScreenshotSlot))
        }
        _ => None,
    };
    match guard("ingest", || p.ingest(raw)) {
        Ok(outcome @ (IngestOutcome::Stored { .. } | IngestOutcome::Bumped { .. })) => {
            if let IngestOutcome::Stored { id, kind } | IngestOutcome::Bumped { id, kind } =
                &outcome
            {
                tracing::debug!(%id, kind = kind.as_str(), "clip ingested");
                if settings.keep_copy_dates
                    && !own
                    && p.store().record_copy_date(id, copied_at).is_err()
                {
                    tracing::warn!("Could not record local copy date");
                }
                #[cfg(any(windows, target_os = "linux"))]
                if let Some((w, h, rgba, permit)) = shot {
                    link_screenshot(app.clone(), id.clone(), w, h, rgba, permit);
                }
            }
            let _ = app.emit("clips-changed", &outcome);
            tray::refresh(app);
            sync::local_change(app);
        }
        Ok(IngestOutcome::Skipped { reason }) => tracing::debug!(%reason, "clip skipped"),
        Err(e) => tracing::warn!("{e}"),
    }
}
