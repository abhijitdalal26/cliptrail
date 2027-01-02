//! Polling clipboard watcher: `changeCount` ticks on the general
//! pasteboard every POLL_MS; a move means someone copied. A short settle
//! delay coalesces apps that write the clipboard in bursts.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::Result;
use clipd_core::RawClip;
use objc2_app_kit::NSPasteboard;

const POLL_MS: u64 = 250;
/// One changeCount move can be a burst of several writes (one per UTI);
/// wait for it to settle so we read the final state once.
const SETTLE_MS: u64 = 75;

pub(crate) fn spawn<F>(on_clip: F) -> Result<crate::WatcherHandle>
where
    F: Fn(RawClip) + Send + 'static,
{
    // Take the baseline before spawning so the first poll sees intervening writes.
    let baseline = NSPasteboard::generalPasteboard().changeCount();
    crate::WatcherHandle::start(
        move |ready| {
            let stop = Arc::new(AtomicBool::new(false));
            let _ = ready.send(Ok(Arc::clone(&stop)));
            run(Box::new(on_clip), stop, baseline)
        },
        |stop| {
            stop.store(true, Ordering::Relaxed);
            Ok(())
        },
    )
}

fn run(on_clip: Box<dyn Fn(RawClip) + Send>, stop: Arc<AtomicBool>, mut last: isize) {
    let pb = NSPasteboard::generalPasteboard();
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(POLL_MS));
        let cc = pb.changeCount();
        if cc == last {
            continue;
        }
        let Some((sequence, clip)) =
            super::pasteboard::read_snapshot(Some(Duration::from_millis(SETTLE_MS)))
        else {
            // Still changing after retry. Poll again without consuming it.
            continue;
        };
        last = sequence;
        match clip {
            Some(clip) => {
                if catch_unwind(AssertUnwindSafe(|| on_clip(clip))).is_err() {
                    tracing::warn!("on_clip callback panicked; watcher continues");
                }
            }
            None => tracing::debug!("pasteboard change read as empty/excluded"),
        }
    }
}
