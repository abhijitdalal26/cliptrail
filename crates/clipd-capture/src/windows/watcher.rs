//! Event-driven clipboard watcher: a message-only window registered with
//! `AddClipboardFormatListener`, debounced with a window timer.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

use anyhow::Result;
use clipd_core::RawClip;
use windows_sys::Win32::Foundation::{GetLastError, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::DataExchange::{
    AddClipboardFormatListener, RemoveClipboardFormatListener,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, GWLP_USERDATA, GetWindowLongPtrW, KillTimer, PostMessageW, PostQuitMessage,
    SetTimer, SetWindowLongPtrW, WM_CLIPBOARDUPDATE, WM_CLOSE, WM_DESTROY, WM_TIMER,
};

use super::clipboard::read_snapshot;
use super::{create_message_window, default_proc, run_message_loop};

/// Bursts of formats from one copy are coalesced into a single read.
const DEBOUNCE_MS: u32 = 75;
/// If the clipboard is locked by someone else for a long time, try again.
const REOPEN_DELAY_MS: u32 = 250;
const MAX_REOPENS: u8 = 3;
const TIMER_ID: usize = 1;

struct State {
    on_clip: Box<dyn Fn(RawClip) + Send>,
    last_sequence: Cell<Option<u32>>,
    reopens: Cell<u8>,
}

pub(crate) fn spawn<F>(on_clip: F) -> Result<crate::WatcherHandle>
where
    F: Fn(RawClip) + Send + 'static,
{
    crate::WatcherHandle::start(
        move |ready| run(Box::new(on_clip), ready),
        |hwnd| {
            // WM_CLOSE -> DestroyWindow -> WM_DESTROY -> PostQuitMessage.
            if unsafe { PostMessageW(*hwnd as HWND, WM_CLOSE, 0, 0) } == 0 {
                return Err(std::io::Error::last_os_error().into());
            }
            Ok(())
        },
    )
}

fn run(on_clip: Box<dyn Fn(RawClip) + Send>, ready: crate::lifecycle::Ready<isize>) {
    let state = Box::new(State {
        on_clip,
        last_sequence: Cell::new(None),
        reopens: Cell::new(0),
    });
    let hwnd = match create_message_window() {
        Ok(h) => h,
        Err(e) => {
            let _ = ready.send(Err(e.to_string()));
            return;
        }
    };
    unsafe {
        let address = &*state as *const State as isize;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, address);
        if GetWindowLongPtrW(hwnd, GWLP_USERDATA) != address {
            DestroyWindow(hwnd);
            let _ = ready.send(Err("Could not initialize clipboard watcher window".into()));
            return;
        }
        if AddClipboardFormatListener(hwnd) == 0 {
            let err = GetLastError();
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            DestroyWindow(hwnd);
            let _ = ready.send(Err(format!(
                "AddClipboardFormatListener failed (error {err})"
            )));
            return;
        }
    }
    let _ = ready.send(Ok(hwnd as isize));
    run_message_loop();
    // Window is gone; stop wnd_proc from seeing a dangling pointer.
    drop(state);
}

fn schedule(hwnd: HWND, delay: u32) {
    // A thread pumping messages without a functioning timer appears healthy
    // but never delivers a clip. Exit so the desktop can replace this worker.
    unsafe {
        if SetTimer(hwnd, TIMER_ID, delay, None) == 0 {
            tracing::warn!("clipboard timer unavailable; stopping watcher");
            DestroyWindow(hwnd);
        }
    }
}

pub(super) unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State;
        match msg {
            WM_CLIPBOARDUPDATE if !state.is_null() => {
                let state = &*state;
                state.reopens.set(0);
                schedule(hwnd, DEBOUNCE_MS);
                0
            }
            WM_TIMER if wparam == TIMER_ID && !state.is_null() => {
                KillTimer(hwnd, TIMER_ID);
                handle_update(hwnd, &*state);
                0
            }
            WM_CLOSE if !state.is_null() => {
                DestroyWindow(hwnd);
                0
            }
            WM_DESTROY if !state.is_null() => {
                RemoveClipboardFormatListener(hwnd);
                KillTimer(hwnd, TIMER_ID);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                PostQuitMessage(0);
                0
            }
            _ => default_proc(hwnd, msg, wparam, lparam),
        }
    }
}

fn handle_update(hwnd: HWND, state: &State) {
    // read_snapshot closes the clipboard before invoking the callback.
    match read_snapshot(hwnd) {
        Ok(Some((seq, clip))) => {
            // A delayed-render update may already be queued for the generation
            // we just obtained on retry.
            if state.last_sequence.replace(Some(seq)) == Some(seq) {
                return;
            }
            let Some(clip) = clip else { return };
            if catch_unwind(AssertUnwindSafe(|| (state.on_clip)(clip))).is_err() {
                tracing::warn!("on_clip callback panicked; watcher continues");
            }
        }
        Ok(None) => {}
        Err(e) => {
            let tries = state.reopens.get();
            if tries < MAX_REOPENS {
                state.reopens.set(tries + 1);
                schedule(hwnd, REOPEN_DELAY_MS);
                tracing::debug!(error = %e, tries, "clipboard busy; will retry");
            } else {
                tracing::debug!(error = %e, "giving up on clipboard change");
            }
        }
    }
}
