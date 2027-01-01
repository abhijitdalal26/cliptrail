//! A pairing code identifies exactly one stdio server, regardless of the
//! client's self-reported name. No tool accepts a code or grants access.
//! The approval lives in the encrypted store. An empty, desktop-locked
//! file makes it unusable immediately on exit (including a crash).
use anyhow::{Result, bail, ensure};
use clipd_core::{Pipeline, now_millis};
use serde::{Deserialize, Serialize};
use std::{fs::File, path::Path};

const LEASE: &str = "mcp-session.lock";

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Grant {
    pub code: String,
    pub collection: String,
    pub expires: i64,
    pub save: bool,
    pub pin: bool,
    pub copy: bool,
    pub live: bool,
}

pub struct Lease {
    _guard: File,
    pub grant: Grant,
}

impl Lease {
    pub fn issue(p: &Pipeline, grant: Grant) -> Result<Self> {
        let now = now_millis();
        ensure!(
            grant.code.len() == 16 && grant.code.bytes().all(|b| b.is_ascii_hexdigit()),
            "Enter the 16-character session code"
        );
        ensure!(
            grant.expires > now && grant.expires <= now + 3_600_000,
            "Choose a duration of up to one hour"
        );
        ensure!(
            p.store()
                .collection_state(&grant.collection)?
                .is_some_and(|c| !c.deleted),
            "Choose a shared collection"
        );
        p.store().set_assistant_grant(None)?;
        let guard = File::create(p.config().data_dir.join(LEASE))?;
        guard.try_lock()?;
        p.store()
            .set_assistant_grant(Some(&serde_json::to_string(&grant)?))?;
        Ok(Self {
            _guard: guard,
            grant,
        })
    }
}

pub(crate) fn session_code() -> String {
    format!(
        "{:016X}",
        u64::from_be_bytes(clipd_sync::crypto::random_bytes())
    )
}

fn lease_active(dir: &Path) -> bool {
    use std::fs::TryLockError;
    File::open(dir.join(LEASE))
        .is_ok_and(|f| matches!(f.try_lock_shared(), Err(TryLockError::WouldBlock)))
}

pub(crate) fn authorize(p: &Pipeline, code: &str, tool: &str) -> Result<Grant> {
    let active = || -> Result<Grant> {
        let grant: Grant = serde_json::from_str(&p.store().assistant_grant()?)?;
        ensure!(
            grant.code == code
                && grant.expires > now_millis()
                && lease_active(&p.config().data_dir),
            "inactive"
        );
        ensure!(
            p.store()
                .assistant_scope(&grant.collection, grant.expires)?,
            "missing collection"
        );
        Ok(grant)
    };
    let Ok(grant) = active() else {
        bail!(
            "No active access. Show the user session code {code} to approve in ClipTrail Settings > AI assistants."
        );
    };
    let allowed = match tool {
        "search_clips" | "recent_clips" | "get_clip" | "clip_stats" | "list_source_apps"
        | "list_collections" | "day_counts" | "list_devices" => true,
        "pin_clip" => grant.pin,
        "save_to_history" => grant.save,
        "copy_to_clipboard" => grant.copy,
        "get_current_clipboard" => grant.live,
        _ => false,
    };
    ensure!(allowed, "This session does not allow that operation");
    Ok(grant)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::{Ctx, Session, call};
    use clipd_core::{CollectionFields, IngestOutcome, PipelineConfig, RawClip, RawContent};
    use serde_json::{Value, json};

    #[test]
    fn session_scope_applies_before_counts_ids_search_and_writes() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("grant-{}", ulid::Ulid::generate()));
        let cfg = PipelineConfig::with_defaults(dir.clone())?;
        let app = Pipeline::open(cfg.clone())?;
        let make = |name: &str| {
            app.create_collection(CollectionFields {
                name: name.into(),
                ..Default::default()
            })
        };
        let outside = make("other")?;
        let inside = make("allowed")?;
        let insert = |text: &str, col: &str, source: &str| -> Result<String> {
            let IngestOutcome::Stored { id, .. } = app.ingest(RawClip {
                content: RawContent::Text {
                    text: text.into(),
                    html: None,
                },
                source_app: Some(source.into()),
                captured_at: now_millis(),
                source_url: None,
            })?
            else {
                bail!("fixture")
            };
            app.store().set_collection(&id, Some(col))?;
            Ok(id)
        };
        let id = insert("inside example", &inside.id, "editor")?;
        let hidden = insert("outside example", &outside.id, "browser")?;
        let p = Pipeline::open(cfg)?;
        p.store().restrict_assistant_connection()?;
        let code = session_code();
        let ks = clipd_sync::MemoryKeyStore::default();
        let ctx = Ctx {
            session: Session::Paired {
                code: code.clone(),
                keystore: &ks,
            },
            store: p.store(),
            pipeline: Some(&p),
            device_id: String::new(),
            device_names: vec![],
        };
        let invoke = |name: &str, args: Value| -> Result<Value> {
            let response = call(&ctx, name, &args)?;
            Ok(serde_json::from_str(
                response["content"][0]["text"].as_str().unwrap(),
            )?)
        };
        let mut grant = Grant {
            code,
            collection: inside.id.clone(),
            expires: now_millis() + 60000,
            save: false,
            pin: false,
            copy: false,
            live: false,
        };
        assert!(invoke("recent_clips", json!({})).is_err());
        let lease = Lease::issue(&app, grant.clone())?;
        assert!(authorize(&p, &session_code(), "get_clip").is_err());
        for name in [
            "pin_clip",
            "save_to_history",
            "copy_to_clipboard",
            "get_current_clipboard",
        ] {
            assert!(invoke(name, json!({"id":id,"text":"test"})).is_err());
        }
        assert!(invoke("get_clip", json!({"id":hidden})).is_err());
        assert_eq!(invoke("get_clip", json!({"id":id}))?["id"], id);
        assert_eq!(
            invoke("search_clips", json!({"query":"example","limit":1}))?[0]["id"],
            id
        );
        assert_eq!(
            invoke("recent_clips", json!({"collection_id":outside.id}))?,
            json!([])
        );
        assert_eq!(invoke("clip_stats", json!({}))?["total"], 1);
        assert_eq!(invoke("list_source_apps", json!({}))?, json!(["editor"]));
        assert_eq!(invoke("list_devices", json!({}))?[0]["clips"], 1);
        assert_eq!(invoke("day_counts", json!({}))?[0]["count"], 1);
        let collections = invoke("list_collections", json!({}))?;
        assert_eq!(collections.as_array().unwrap().len(), 1);
        assert_eq!(collections[0]["count"], 1);
        assert_eq!(collections[0]["position"], 0);
        assert!(p.store().assistant_contains_text("inside example")?);
        assert!(!p.store().assistant_contains_text("outside example")?);
        drop(lease);
        assert!(invoke("clip_stats", json!({})).is_err());
        grant.pin = true;
        grant.save = true;
        let lease = Lease::issue(&app, grant.clone())?;
        assert!(invoke("pin_clip", json!({"id":hidden})).is_err());
        assert!(p.store().set_pinned(&hidden, true).is_err());
        assert_eq!(invoke("pin_clip", json!({"id":id}))?["pinned"], true);
        let duplicate = invoke("save_to_history", json!({"text":"outside example"}))?;
        let saved = invoke("save_to_history", json!({"text":"new example"}))?;
        assert_eq!(duplicate, saved);
        assert_eq!(app.store().get(&hidden)?.unwrap().summary.copy_count, 1);
        assert_eq!(invoke("clip_stats", json!({}))?["total"], 2);
        app.store().set_collection(&id, None)?;
        assert!(invoke("get_clip", json!({"id":id})).is_err());
        grant.expires = now_millis() - 1;
        app.store()
            .set_assistant_grant(Some(&serde_json::to_string(&grant)?))?;
        assert!(invoke("clip_stats", json!({})).is_err());
        drop(lease);
        drop(ctx);
        drop(p);
        drop(app);
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }
}
