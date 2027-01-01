use super::Pipeline;
use anyhow::{Result, bail};
use serde::Deserialize;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Policy {
    excluded_apps: Option<Vec<String>>,
    sensitive_ttl_minutes: Option<u32>,
    max_image_mb: Option<u32>,
    mcp_live_clipboard: bool,
    pause_until: Option<i64>,
    skip_next: bool,
    withheld: bool,
    device_only: bool,
}

impl Pipeline {
    /// Reuse the open encrypted store, but read the latest capture settings on
    /// every CLI/MCP request. Never fall back to defaults on a read/parse error.
    pub fn for_capture(&self, live_assistant: bool) -> Result<Self> {
        let policy: Policy = match std::fs::read(self.config.data_dir.join("settings.json")) {
            Ok(data) => serde_json::from_slice(&data)
                .map_err(|_| anyhow::anyhow!("invalid capture settings"))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Policy::default(),
            Err(_) => bail!("cannot load capture settings"),
        };
        if policy.skip_next || policy.withheld {
            bail!("Clipboard capture withheld until the next desktop copy");
        }
        if policy
            .pause_until
            .is_some_and(|until| until > crate::now_millis())
        {
            bail!("Clipboard capture is paused");
        }
        if live_assistant && !policy.mcp_live_clipboard {
            bail!("Live clipboard access is disabled in AI assistant settings");
        }
        let mut config = self.config.clone();
        config.device_only = policy.device_only;
        if let Some(apps) = policy.excluded_apps {
            config.excluded_apps = apps.into_iter().map(|s| s.trim().to_lowercase()).collect();
        }
        if let Some(minutes) = policy.sensitive_ttl_minutes {
            config.sensitive_ttl_ms = i64::from(minutes.clamp(1, 43200)) * 60000;
        }
        if let Some(mb) = policy.max_image_mb {
            config.max_image_bytes = if mb == 0 {
                usize::MAX
            } else {
                mb.min(2048) as usize * 1024 * 1024
            };
        }
        Ok(Self {
            config,
            store: self.store.clone(),
        })
    }

    pub fn permits_live_source(&self, source: Option<&str>) -> bool {
        source.is_some_and(|app| !app.trim().is_empty() && !self.is_excluded_app(app))
    }
}

#[test]
fn policy_refreshes_in_open_session() {
    let dir = std::env::temp_dir().join(format!("policy-{}", ulid::Ulid::generate()));
    let p = Pipeline::open(super::PipelineConfig::with_defaults(dir.clone()).unwrap()).unwrap();
    assert!(p.for_capture(true).is_err());
    assert!(
        !p.for_capture(false)
            .unwrap()
            .permits_live_source(Some("bitwarden.exe"))
    );
    let file = dir.join("settings.json");
    std::fs::write(
        &file,
        r#"{"device_only":true,"mcp_live_clipboard":true,"excluded_apps":["Private*"],"sensitive_ttl_minutes":2}"#,
    )
    .unwrap();
    let active = p.for_capture(true).unwrap();
    assert!(!active.permits_live_source(None));
    assert!(!active.permits_live_source(Some("/apps/private.exe")));
    assert!(active.permits_live_source(Some("editor")));
    assert_eq!(active.config().sensitive_ttl_ms, 120000);
    assert!(active.config().device_only);
    for key in ["skip_next", "withheld"] {
        std::fs::write(
            &file,
            serde_json::json!({(key):true,"mcp_live_clipboard":true}).to_string(),
        )
        .unwrap();
        assert!(p.for_capture(false).is_err());
        assert!(p.for_capture(true).is_err());
    }
    std::fs::write(file, "{").unwrap();
    assert!(p.for_capture(false).is_err());
    assert!(p.for_capture(true).is_err());
    drop(active);
    drop(p);
    std::fs::remove_dir_all(dir).unwrap();
}
