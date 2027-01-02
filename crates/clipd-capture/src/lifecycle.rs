//! Platform watchers report readiness with the resource used to wake them.
//! The event loop and native cleanup stay on the watcher thread.

use anyhow::{Context, Result, anyhow};
use std::sync::mpsc;
use std::thread::JoinHandle;

pub(crate) type Ready<T> = mpsc::Sender<Result<T, String>>;

/// Running watcher. Dropping it (or calling `stop`) stops the thread.
pub struct WatcherHandle {
    thread: Option<JoinHandle<()>>,
    wake: Box<dyn Fn() -> Result<()> + Send + Sync>,
}

impl WatcherHandle {
    pub(crate) fn start<T: Send + Sync + 'static>(
        run: impl FnOnce(Ready<T>) + Send + 'static,
        wake: impl Fn(&T) -> Result<()> + Send + Sync + 'static,
    ) -> Result<Self> {
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("clipd-clipboard-watcher".into())
            .spawn(move || run(tx))
            .context("spawning clipboard watcher thread")?;
        match rx.recv() {
            Ok(Ok(resource)) => Ok(Self {
                thread: Some(thread),
                wake: Box::new(move || wake(&resource)),
            }),
            failure => {
                let _ = thread.join();
                match failure {
                    Ok(Err(message)) => Err(anyhow!(message)),
                    _ => Err(anyhow!("clipboard watcher thread exited during startup")),
                }
            }
        }
    }

    pub fn is_running(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    /// Signal shutdown and wait for the watcher to exit.
    pub fn stop(self) {}
}

impl Drop for WatcherHandle {
    fn drop(&mut self) {
        let Some(thread) = self.thread.take() else {
            return;
        };
        if !thread.is_finished()
            && let Err(error) = (self.wake)()
        {
            // Joining a blocked native event loop after a failed wake can hang the caller.
            tracing::warn!(%error, "could not stop clipboard watcher thread");
            return;
        }
        // A callback can drop its own handle. It will exit after returning.
        if thread.thread().id() != std::thread::current().id() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_and_drop_wake_then_join() {
        for explicit in [false, true] {
            let (done, exited) = mpsc::channel();
            let watcher = WatcherHandle::start(
                move |ready| {
                    let (wake, wait) = mpsc::channel();
                    ready.send(Ok(wake)).unwrap();
                    wait.recv().unwrap();
                    done.send(()).unwrap();
                },
                |wake| Ok(wake.send(())?),
            )
            .unwrap();
            assert!(watcher.is_running());
            if explicit {
                watcher.stop();
            } else {
                drop(watcher);
            }
            exited.try_recv().unwrap();
        }
    }

    #[test]
    fn failed_or_interrupted_setup_joins_without_waking() {
        for explicit in [false, true] {
            let (done, exited) = mpsc::channel();
            let result = WatcherHandle::start(
                move |ready: Ready<()>| {
                    if explicit {
                        ready.send(Err("setup failed".into())).unwrap();
                    }
                    drop(ready);
                    done.send(()).unwrap();
                },
                |_| panic!("cannot wake an uninitialized watcher"),
            );
            let message = result.err().unwrap().to_string();
            assert_eq!(
                message,
                if explicit {
                    "setup failed"
                } else {
                    "clipboard watcher thread exited during startup"
                }
            );
            exited.try_recv().unwrap();
        }
    }
}
