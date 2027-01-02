//! Opt-in, per-unlock guard. Re-enter through cold start so cached webviews,
//! grants, open database handles and unwrapped keys leave the process.
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use tauri::{AppHandle, Manager};

const IDLE_MS: i64 = 5 * 60_000;
static ACTIVE: AtomicBool = AtomicBool::new(false);
static LAST: AtomicI64 = AtomicI64::new(0);
static CLOSING: AtomicBool = AtomicBool::new(false);

pub fn disable() {
    ACTIVE.store(false, Ordering::SeqCst);
}

#[tauri::command]
pub fn private_session(app: AppHandle, enabled: Option<bool>) -> Result<bool, String> {
    if let Some(on) = enabled {
        if on {
            let ks = app
                .state::<crate::state::AppState>()
                .core_arc()
                .keystore()?;
            if clipd_sync::lock::state(ks.as_ref()).ok()
                != Some(clipd_sync::lock::LockState::Unlocked)
            {
                return Err("Enable and unlock the passphrase first".into());
            }
            LAST.store(clipd_core::now_millis(), Ordering::SeqCst);
        }
        ACTIVE.store(on, Ordering::SeqCst);
    }
    Ok(ACTIVE.load(Ordering::SeqCst))
}

#[tauri::command]
pub fn session_activity() {
    if ACTIVE.load(Ordering::SeqCst) {
        LAST.store(clipd_core::now_millis(), Ordering::SeqCst);
    }
}

pub fn check_idle(app: &AppHandle) {
    if ACTIVE.load(Ordering::SeqCst) && due(clipd_core::now_millis(), LAST.load(Ordering::SeqCst)) {
        conceal(app);
    }
}

fn due(now: i64, last: i64) -> bool {
    now < last || now.saturating_sub(last) >= IDLE_MS
}

pub fn closing() -> bool {
    CLOSING.load(Ordering::SeqCst)
}

pub fn conceal(app: &AppHandle) {
    if !ACTIVE.swap(false, Ordering::SeqCst) || CLOSING.swap(true, Ordering::SeqCst) {
        return;
    }
    crate::assistants::end_session();
    for window in app.webview_windows().values() {
        let _ = window.hide();
    }
    app.request_restart();
}

#[test]
fn timeout_also_handles_sleep_and_clock_rollback() {
    assert!(!due(IDLE_MS, 1));
    assert!(due(IDLE_MS + 1, 1));
    assert!(due(0, 1));
    for last in [i64::MIN, -1, 0, 1, i64::MAX - IDLE_MS, i64::MAX] {
        for now in [
            i64::MIN,
            -1,
            0,
            i64::MAX,
            last,
            last.saturating_sub(1),
            last.saturating_add(IDLE_MS - 1),
            last.saturating_add(IDLE_MS),
        ] {
            let elapsed = i128::from(now) - i128::from(last);
            assert_eq!(due(now, last), !(0..i128::from(IDLE_MS)).contains(&elapsed));
        }
    }
}
