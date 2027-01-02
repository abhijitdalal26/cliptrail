//! Background housekeeping: expire sensitive clips, apply the retention
//! setting, auto-resume a timed pause, keep the tray tooltip fresh.

use std::sync::Mutex;
use std::time::Duration;

use clipd_core::Millis;
use tauri::{AppHandle, Emitter, Manager};

use crate::commands::notify_updated;
use crate::state::{AppState, guard, lock};
use crate::tray;

const TICK: Duration = Duration::from_secs(20);
/// Prune / retention every N ticks (~5 minutes).
const PRUNE_EVERY: u32 = 15;
const DAY_MS: Millis = 86_400_000;
const RETENTION_BATCH: u32 = 500;
static RETENTION_JOB: Mutex<()> = Mutex::new(());

#[cfg(mobile)]
static UI_STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A tile, share target or foreground service can be the only entry point
/// for the lifetime of an Android process. Hand cleanup to the UI worker
/// once Tauri starts. Reads always enforce deadlines independently.
#[cfg(mobile)]
pub fn spawn_headless(core: std::sync::Arc<crate::state::Core>) {
    static START: std::sync::Once = std::sync::Once::new();
    START.call_once(|| {
        if let Err(e) = std::thread::Builder::new()
            .name("cliptrail-native-expiry".into())
            .spawn(move || {
                while !UI_STARTED.load(std::sync::atomic::Ordering::Acquire) {
                    if let Ok(p) = core.pipeline()
                        && let Err(e) = guard("native expiry", || p.prune())
                    {
                        tracing::warn!("{e}");
                    }
                    std::thread::sleep(TICK * PRUNE_EVERY);
                }
            })
        {
            tracing::warn!("could not start native expiry: {e}");
        }
    });
}

pub fn spawn(app: AppHandle) {
    #[cfg(mobile)]
    UI_STARTED.store(true, std::sync::atomic::Ordering::Release);
    std::thread::Builder::new()
        .name("cliptrail-maintenance".into())
        .spawn(move || {
            std::thread::sleep(Duration::from_secs(5));
            let mut was_paused = app.state::<AppState>().is_paused();
            #[cfg(desktop)]
            let mut previous_error = None;
            #[cfg(desktop)]
            let mut last_tick = std::time::SystemTime::now();
            let mut tick = 0u32;
            loop {
                #[cfg(desktop)]
                {
                    crate::session::check_idle(&app);
                    let now = std::time::SystemTime::now();
                    let resumed = delayed(last_tick, now);
                    // A Win32 listener can exit between wake events. start_watcher
                    // serializes restarts and leaves a running thread untouched.
                    if (cfg!(windows) || resumed) && app.state::<AppState>().pipeline().is_ok() {
                        crate::start_watcher(&app);
                        if resumed && app.state::<AppState>().settings().sync_enabled {
                            let handle = app.clone();
                            tauri::async_runtime::spawn(async move {
                                let _ = crate::sync::sync_reconnect(handle).await;
                            });
                        }
                    }
                    if resumed {
                        tick = 0;
                    }
                    last_tick = now;
                }
                if tick.is_multiple_of(PRUNE_EVERY) {
                    prune(&app);
                    apply_retention(&app);
                    #[cfg(desktop)]
                    if app.state::<AppState>().settings().storage_limit_mb > 0 {
                        let _ = crate::storage::refresh(&app);
                    }
                    tray::refresh(&app);
                }
                let state = app.state::<AppState>();
                #[cfg(desktop)]
                {
                    let error = crate::commands::backend_status(app.clone());
                    if error != previous_error {
                        previous_error = error;
                        let _ = app.emit("backend-changed", ());
                        tray::refresh(&app);
                    }
                }
                let paused = state.is_paused();
                if paused != was_paused {
                    // A timed pause ran out.
                    let _ = app.emit("capture-changed", state.capture_state());
                    tray::refresh(&app);
                    was_paused = paused;
                }
                tick = tick.wrapping_add(1);
                std::thread::sleep(TICK);
            }
        })
        .expect("spawn maintenance thread");
}

fn prune(app: &AppHandle) {
    let Ok(p) = app.state::<AppState>().pipeline() else {
        return;
    };
    if let Err(e) = guard("trash", || p.purge_old_trash()) {
        tracing::warn!("{e}");
    }
    match guard("prune", || p.prune()) {
        Ok(0) => {}
        Ok(n) => {
            tracing::info!(removed = n, "pruned expired clips");
            notify_updated(app);
        }
        Err(e) => tracing::warn!("{e}"),
    }
}

/// Delete clips older than the retention window, except pinned ones and
/// clips saved to a collection.
pub fn apply_retention(app: &AppHandle) {
    // A settings change can race with the periodic job. Serialize the two
    // and read the current policy after acquiring the lock.
    let _job = lock(&RETENTION_JOB);
    let state = app.state::<AppState>();
    let Some(days) = state.settings().retention_days else {
        return;
    };
    let Ok(p) = state.pipeline() else { return };
    let cutoff = clipd_core::now_millis() - days as Millis * DAY_MS;

    let mut removed = 0usize;
    loop {
        let count = match guard("retention", || {
            p.retain_batch(cutoff, RETENTION_BATCH, || {
                // A settings change may itself be opening the database. Defer this batch rather than waiting with a write lock.
                state
                    .settings
                    .try_lock()
                    .is_ok_and(|settings| settings.retention_days == Some(days))
            })
        }) {
            Ok(n) => n,
            Err(e) => {
                tracing::warn!("{e}");
                break;
            }
        };
        removed += count;
        if count < RETENTION_BATCH as usize {
            break;
        }
    }
    if removed > 0 {
        tracing::info!(removed, days, "applied retention");
        notify_updated(app);
    }
}

#[cfg(desktop)]
fn delayed(previous: std::time::SystemTime, now: std::time::SystemTime) -> bool {
    now.duration_since(previous)
        .is_ok_and(|elapsed| elapsed > TICK * 3)
}

#[cfg(desktop)]
#[test]
fn resume_detects_long_gaps_without_retriggering_on_normal_ticks() {
    let start = std::time::UNIX_EPOCH;
    let awake = start + Duration::from_secs(8 * 3600);
    assert!(delayed(start, awake));
    assert!(!delayed(awake, awake + TICK));
    assert!(!delayed(awake, start));
}
