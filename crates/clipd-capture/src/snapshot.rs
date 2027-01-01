//! The producer can replace clipboard data during attribution or format
//! negotiation. Never carry any part of a failed read into the next one.

pub(crate) fn stable<G: Eq, T>(
    mut generation: impl FnMut() -> Option<G>,
    mut read: impl FnMut() -> T,
) -> Option<(G, T)> {
    for _ in 0..2 {
        let before = generation()?;
        let item = read();
        if generation()? == before {
            return Some((before, item));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn rechecks_source_and_privacy_when_content_changes() {
        for private in [false, true] {
            let version = Cell::new(1);
            let item = stable(
                || Some(version.get()),
                || {
                    let owner = version.get();
                    let excluded = private && owner == 2;
                    version.set(2);
                    (!excluded).then(|| (owner, version.get()))
                },
            );
            assert_eq!(item, Some((2, (!private).then_some((2, 2)))));
        }
    }

    #[test]
    fn change_during_retry_drops_both_snapshots() {
        let version = Cell::new(1);
        let item = stable(
            || Some(version.get()),
            || {
                let owner = version.get();
                version.set(owner + 1);
                (owner, version.get())
            },
        );
        assert!(item.is_none());
        assert_eq!(version.get(), 3);
    }

    #[test]
    fn unavailable_counter_never_confirms_a_snapshot() {
        assert!(stable(|| None::<u32>, || panic!("unexpected clipboard read")).is_none());
        let mut counts = [Some(1), None].into_iter();
        assert!(stable(|| counts.next().unwrap(), || 1).is_none());
    }
}
