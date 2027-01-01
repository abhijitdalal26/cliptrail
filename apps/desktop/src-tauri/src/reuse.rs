//! A short receipt covers callbacks arriving during a write and plain-text
//! echoes from clipboard managers. Never retain the clipboard body.
use std::hash::{BuildHasher, RandomState};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use crate::state::lock;
use clipd_core::RawContent;

static KEY: LazyLock<RandomState> = LazyLock::new(RandomState::new);
static RECEIPT: Mutex<Option<Receipt>> = Mutex::new(None);

struct Receipt {
    hash: u64,
    at: Instant,
    seen: bool,
}

pub fn write(text: &str, send: impl FnOnce() -> anyhow::Result<()>) -> anyhow::Result<()> {
    let mut slot = lock(&RECEIPT);
    send()?;
    *slot = Some(Receipt {
        hash: KEY.hash_one(text),
        at: Instant::now(),
        seen: false,
    });
    Ok(())
}

pub fn suppress(content: &RawContent, fixed: bool) -> bool {
    let hash = match content {
        RawContent::Text { text, .. } => Some(KEY.hash_one(text)),
        _ => None,
    };
    check(&mut lock(&RECEIPT), hash, fixed, Instant::now())
}

fn check(slot: &mut Option<Receipt>, hash: Option<u64>, fixed: bool, now: Instant) -> bool {
    let Some(r) = slot else { return false };
    if Some(r.hash) != hash || now.duration_since(r.at) > Duration::from_millis(800) {
        *slot = None;
        return false;
    }
    let echo = r.seen;
    r.seen = true;
    fixed || echo
}

#[test]
fn replay_then_echo_then_external_copy() {
    let now = Instant::now();
    for fixed in [true, false] {
        let mut slot = Some(Receipt {
            hash: 1,
            at: now,
            seen: false,
        });
        assert_eq!(check(&mut slot, Some(1), fixed, now), fixed);
        assert!(check(&mut slot, Some(1), fixed, now));
        assert!(!check(
            &mut slot,
            Some(1),
            fixed,
            now + Duration::from_secs(1)
        ));
        assert!(slot.is_none());
    }
    let mut slot = Some(Receipt {
        hash: 1,
        at: now,
        seen: false,
    });
    assert!(!check(&mut slot, Some(2), true, now));
    assert!(!check(&mut slot, Some(1), true, now));
}
