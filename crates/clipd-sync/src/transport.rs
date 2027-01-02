//! Shared execution for LAN and relay clients. Callers choose their own deadlines.
use anyhow::{Context, Result, anyhow};
use std::{
    sync::{Mutex, MutexGuard},
    time::Duration,
};

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn http(connect: Duration, request: Duration) -> Result<reqwest::Client> {
    crate::relay_link::http_builder()
        .connect_timeout(connect)
        .timeout(request)
        .build()
        .context("build HTTP client")
}

pub(crate) async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|_| anyhow!("sync worker panicked"))?
}

pub(crate) async fn error_message(resp: reqwest::Response, limit: Option<usize>) -> String {
    let status = resp.status();
    let body = resp.bytes().await.unwrap_or_default();
    serde_json::from_slice::<serde_json::Value>(&body)
        .ok()
        .and_then(|v| {
            v.get("error")
                .and_then(|e| e.as_str())
                .map(|s| s.chars().take(limit.unwrap_or(usize::MAX)).collect())
        })
        .unwrap_or_else(|| format!("HTTP {status}"))
}
