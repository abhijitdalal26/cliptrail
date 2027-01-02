//! Opt-in, per-unlock guard. Re-enter through cold start so cached webviews,
//! grants, open database handles and unwrapped keys leave the process.
use crate::state::lock;
use std::sync::Mutex;
use tauri::{AppHandle, Manager, Wry, ipc::Invoke};

const IDLE_MS: i64 = 5 * 60_000;
enum Session {
    Off,
    Active(i64),
    Closing,
}
static SESSION: Mutex<Session> = Mutex::new(Session::Off);

impl Session {
    // Return true only to the caller responsible for restarting.
    fn expire(&mut self, now: i64, activity: bool) -> bool {
        if let Self::Active(last) = self {
            if due(now, *last) {
                *self = Self::Closing;
                return true;
            }
            if activity {
                *last = now;
            }
        }
        false
    }
}

pub fn disable() {
    let mut session = lock(&SESSION);
    if matches!(*session, Session::Active(_)) {
        *session = Session::Off;
    }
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
        }
        let mut session = lock(&SESSION);
        if !matches!(*session, Session::Closing) {
            *session = if on {
                Session::Active(clipd_core::now_millis())
            } else {
                Session::Off
            };
        }
    }
    Ok(matches!(*lock(&SESSION), Session::Active(_)))
}

#[tauri::command]
pub fn session_activity(app: AppHandle) {
    check(&app, true);
}

pub fn check_idle(app: &AppHandle) {
    check(app, false);
}

fn check(app: &AppHandle, activity: bool) -> bool {
    let mut session = lock(&SESSION);
    let restart = session.expire(clipd_core::now_millis(), activity);
    let blocked = matches!(*session, Session::Closing);
    drop(session);
    if restart {
        restart_locked(app);
    }
    blocked
}

// Protocol workers do not control windows. Reject reads independently
// of when the UI thread hides them and restarts.
pub fn preview_allowed() -> bool {
    match *lock(&SESSION) {
        Session::Off => true,
        Session::Closing => false,
        Session::Active(last) => !due(clipd_core::now_millis(), last),
    }
}

pub fn blocked(app: &AppHandle) -> bool {
    check(app, false)
}

// The first command after wake can arrive before the maintenance tick.
pub fn guarded(
    dispatch: impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static,
) -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    move |invoke| {
        if blocked(invoke.message.webview_ref().app_handle()) {
            invoke.resolver.reject("Private session ended");
            return true;
        }
        dispatch(invoke)
    }
}

fn due(now: i64, last: i64) -> bool {
    now < last || now.saturating_sub(last) >= IDLE_MS
}

pub fn conceal(app: &AppHandle) {
    {
        let mut session = lock(&SESSION);
        if !matches!(*session, Session::Active(_)) {
            return;
        }
        *session = Session::Closing;
    }
    restart_locked(app);
}

fn restart_locked(app: &AppHandle) {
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

#[test]
fn first_input_after_sleep_cannot_renew_an_expired_session() {
    for activity in [true, false] {
        let mut session = Session::Active(10);
        assert!(!session.expire(20, activity));
        let last = if activity { 20 } else { 10 };
        for now in [last - 1, last + IDLE_MS, last + 8 * 3_600_000] {
            let mut expired = Session::Active(last);
            assert!(expired.expire(now, activity));
            assert!(!expired.expire(now + 1, true));
            assert!(matches!(expired, Session::Closing));
        }
        assert!(matches!(session, Session::Active(t) if t == last));
    }
    assert!(!Session::Off.expire(i64::MAX, true));
}
