//! ClipTrail MCP server over the local store (stdio).
//!
//! One JSON-RPC message per line on stdin; responses on stdout. All logging
//! goes to stderr — stdout is protocol-only. Used by the `clipd-mcp` binary
//! and by the desktop app's `cliptrail --mcp` mode (what the one-click
//! "Connect" in Settings → AI assistants points assistants at).

use std::collections::BTreeMap;
use std::io::{BufRead, Write};
use std::path::Path;

use anyhow::Result;
use clipd_core::{Pipeline, PipelineConfig};

pub mod grants;
mod protocol;
mod tools;

/// Which AI apps started this server, and when (their MCP `clientInfo.name`
/// → ms since epoch). Shown in Settings as proof an assistant really uses it.
/// Holds app names only, never anything from the history.
const CLIENTS_FILE: &str = "mcp-clients.json";
/// The app's own "does it answer?" check on Connect; not an assistant.
pub const SELF_TEST_CLIENT: &str = "cliptrail-self-test";

/// Unlock `data_dir`, then answer MCP requests from stdin until it closes.
pub fn serve(data_dir: &Path) -> Result<()> {
    let device_id = clipd_sync::local_device_id(data_dir)?;
    let ks = clipd_sync::default_keystore(data_dir, &device_id);
    // No terminal to prompt on: a locked store needs CLIPTRAIL_PASSPHRASE.
    if clipd_sync::lock::state(ks.as_ref())? == clipd_sync::lock::LockState::Locked {
        let pass = std::env::var("CLIPTRAIL_PASSPHRASE").map_err(|_| {
            anyhow::anyhow!("the key store is locked; set CLIPTRAIL_PASSPHRASE to unlock it")
        })?;
        clipd_sync::lock::unlock(ks.as_ref(), &pass)?;
    }
    clipd_sync::unlock_data_dir(data_dir, ks.as_ref())?;
    let mut config = PipelineConfig::with_defaults(data_dir.to_path_buf())?;
    config.device_id = device_id.clone();
    let pipeline = Pipeline::open(config)?;
    pipeline.store().restrict_assistant_connection()?;
    let ctx = tools::Ctx {
        session: tools::Session::Paired {
            code: grants::session_code(),
            keystore: ks.as_ref(),
        },
        store: pipeline.store(),
        pipeline: Some(&pipeline),
        device_id,
        device_names: clipd_sync::device_names(data_dir).unwrap_or_default(),
    };

    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();

    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        note_client(data_dir, &line);
        if let Some(resp) = protocol::handle(&ctx, &line) {
            serde_json::to_writer(&mut out, &resp)?;
            out.write_all(b"\n")?;
            out.flush()?;
        }
    }
    Ok(())
}

/// Record the assistant named in an `initialize` request (best effort).
fn note_client(data_dir: &Path, line: &str) {
    let Ok(msg) = serde_json::from_str::<serde_json::Value>(line) else {
        return;
    };
    if msg.get("method").and_then(|m| m.as_str()) != Some("initialize") {
        return;
    }
    let Some(name) = msg
        .pointer("/params/clientInfo/name")
        .and_then(|n| n.as_str())
        .filter(|n| !n.is_empty() && *n != SELF_TEST_CLIENT)
    else {
        return;
    };
    let mut seen = recent_clients(data_dir);
    seen.insert(name.chars().take(80).collect(), clipd_core::now_millis());
    if let Ok(json) = serde_json::to_vec_pretty(&seen) {
        let _ = std::fs::write(data_dir.join(CLIENTS_FILE), json);
    }
}

/// The AI apps that started this server: MCP client name → last time (ms).
pub fn recent_clients(data_dir: &Path) -> BTreeMap<String, i64> {
    std::fs::read(data_dir.join(CLIENTS_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initialize_records_the_client_but_not_the_self_test() {
        let dir = std::env::temp_dir().join(format!("mcp-clients-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let init = |name: &str| {
            format!(
                r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"clientInfo":{{"name":"{name}","version":"1"}}}}}}"#
            )
        };
        note_client(&dir, &init("claude-ai"));
        note_client(&dir, &init(SELF_TEST_CLIENT));
        note_client(&dir, r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#);
        let seen = recent_clients(&dir);
        assert_eq!(seen.keys().collect::<Vec<_>>(), ["claude-ai"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
