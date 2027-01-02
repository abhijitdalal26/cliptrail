//! Short-lived replay matching. Keep no text, paths or pixel buffers.
use crate::state::lock;
use clipd_core::RawContent;
use std::hash::{BuildHasher, RandomState};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

static KEY: LazyLock<RandomState> = LazyLock::new(RandomState::new);
static RECEIPT: Mutex<Option<Receipt>> = Mutex::new(None);

#[derive(PartialEq)]
pub enum Fingerprint {
    Text(u64),
    Files(u64),
    Image(Vec<u8>),
}

impl Fingerprint {
    pub fn text(text: &str) -> Self {
        Self::Text(KEY.hash_one(text))
    }
    pub fn files(paths: &[String]) -> Self {
        Self::Files(KEY.hash_one(paths))
    }
}

struct Receipt {
    id: String,
    fingerprint: Fingerprint,
    at: Instant,
    seen: bool,
}

pub fn write(
    id: &str,
    fingerprint: Fingerprint,
    send: impl FnOnce() -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let mut slot = lock(&RECEIPT);
    send()?;
    *slot = Some(Receipt {
        id: id.into(),
        fingerprint,
        at: Instant::now(),
        seen: false,
    });
    Ok(())
}

#[derive(Debug, PartialEq)]
pub enum Action {
    Capture,
    Ignore,
    Bump(String),
}

pub fn classify(content: &RawContent, fixed: bool) -> Action {
    check(&mut lock(&RECEIPT), content, fixed, Instant::now())
}

fn check(slot: &mut Option<Receipt>, content: &RawContent, fixed: bool, now: Instant) -> Action {
    let Some(r) = slot else {
        return Action::Capture;
    };
    let matched = now.duration_since(r.at) <= Duration::from_millis(800)
        && match (&r.fingerprint, content) {
            (Fingerprint::Text(_), RawContent::Text { text, .. }) => {
                r.fingerprint == Fingerprint::text(text)
            }
            (Fingerprint::Files(_), RawContent::Files(paths)) => {
                r.fingerprint == Fingerprint::files(paths)
            }
            (
                Fingerprint::Image(hash),
                RawContent::Image {
                    width,
                    height,
                    rgba,
                },
            ) => *hash == clipd_core::pipeline::image_hash(*width, *height, rgba),
            _ => false,
        };
    if !matched {
        *slot = None;
        return Action::Capture;
    }
    let echo = r.seen;
    r.seen = true;
    if fixed || echo {
        Action::Ignore
    } else {
        Action::Bump(r.id.clone())
    }
}

#[test]
fn replay_then_echo_then_external_copy() {
    let now = Instant::now();
    let samples = [
        (
            Fingerprint::text("sample"),
            RawContent::Text {
                text: "sample".into(),
                html: None,
            },
        ),
        (
            Fingerprint::files(&["a".into(), "b".into()]),
            RawContent::Files(vec!["a".into(), "b".into()]),
        ),
        (
            Fingerprint::Image(clipd_core::pipeline::image_hash(1, 1, &[1; 4])),
            RawContent::Image {
                width: 1,
                height: 1,
                rgba: vec![1; 4],
            },
        ),
    ];
    for (fingerprint, content) in samples {
        let mut slot = Some(Receipt {
            id: "id".into(),
            fingerprint,
            at: now,
            seen: false,
        });
        assert_eq!(
            check(&mut slot, &content, false, now),
            Action::Bump("id".into())
        );
        assert_eq!(check(&mut slot, &content, false, now), Action::Ignore);
        assert_eq!(
            check(&mut slot, &content, false, now + Duration::from_secs(1)),
            Action::Capture
        );
        assert!(slot.is_none());
    }
    let mut slot = Some(Receipt {
        id: "id".into(),
        fingerprint: Fingerprint::text("a"),
        at: now,
        seen: false,
    });
    let raw = RawContent::Text {
        text: "a".into(),
        html: None,
    };
    assert_eq!(check(&mut slot, &raw, true, now), Action::Ignore);
    assert_eq!(
        check(&mut slot, &RawContent::Files(vec![]), true, now),
        Action::Capture
    );
    assert_eq!(check(&mut slot, &raw, true, now), Action::Capture);
    for delay in [0, 1, 799, 800, 801, 1200] {
        for fixed in [false, true] {
            let mut slot = Some(Receipt {
                id: "id".into(),
                fingerprint: Fingerprint::text("a"),
                at: now,
                seen: false,
            });
            for attempt in 0..4 {
                let expected = if delay > 800 {
                    Action::Capture
                } else if fixed || attempt > 0 {
                    Action::Ignore
                } else {
                    Action::Bump("id".into())
                };
                assert_eq!(
                    check(&mut slot, &raw, fixed, now + Duration::from_millis(delay)),
                    expected
                );
            }
        }
    }
}
