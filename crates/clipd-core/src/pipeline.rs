//! normalize → hash → dedup → classify → rules → persist.

#[path = "capture_policy.rs"]
mod capture_policy;

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Text,
    Image,
    Files,
}

impl From<&RawContent> for Format {
    fn from(value: &RawContent) -> Self {
        match value {
            RawContent::Text { .. } => Self::Text,
            RawContent::Image { .. } => Self::Image,
            RawContent::Files(_) => Self::Files,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct FormatRules {
    pub text_only: bool,
    pub ignore_images: bool,
    pub ignore_files: bool,
    pub text_only_apps: Vec<String>,
}

impl FormatRules {
    pub fn blocked(&self, source: &str, format: Format) -> Option<&'static str> {
        match format {
            Format::Text => None,
            _ if self.text_only => Some("This desktop records text only."),
            Format::Image if self.ignore_images => Some("Image capture is disabled."),
            Format::Files if self.ignore_files => Some("File capture is disabled."),
            _ if matches_source(&self.text_only_apps, source) => {
                Some("This application is limited to text.")
            }
            _ => None,
        }
    }
}

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result};
use image::{ImageFormat, RgbaImage, imageops};
use rusqlite::{Connection, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ulid::Ulid;

use crate::classify::classify_text;
use crate::model::*;
use crate::now_millis;
use crate::store::{NewClip, Store};

/// Thumbnails fit inside this box (aspect ratio kept, never upscaled).
pub const THUMB_MAX_WIDTH: u32 = 480;
pub const THUMB_MAX_HEIGHT: u32 = 320;

/// Password managers and authenticator apps whose copies are never stored.
/// Lowercased executable names; `*` is a wildcard. Names without `.exe`
/// cover macOS/Linux process names.
pub const DEFAULT_EXCLUDED_APPS: &[&str] = &[
    "1password.exe",
    "1password",
    "bitwarden.exe",
    "bitwarden",
    "keepass.exe",
    "keepassxc.exe",
    "keepassxc",
    "keepassx",
    "dashlane.exe",
    "dashlane",
    "lastpass.exe",
    "lastpass",
    "enpass.exe",
    "enpass",
    "nordpass.exe",
    "nordpass",
    "proton pass.exe",
    "proton pass",
    "protonpass.exe",
    "keeper*.exe",
    "keeper password manager",
    "roboform*.exe",
    "pwsafe.exe",
    "passwordsafe",
    "authy*.exe",
    "authy*",
    "seahorse",
    "kwalletmanager5",
];

const DEVICE_ID_FILE: &str = "device_id";
/// The clip database inside the data dir.
pub const DB_FILE: &str = "clips.db";
pub(crate) const IMAGES_DIR: &str = "images";
pub(crate) const THUMBS_DIR: &str = "thumbs";

#[derive(Debug, Clone)]
pub struct PipelineConfig {
    /// Root for `clips.db`, `images/`, `thumbs/`.
    pub data_dir: PathBuf,
    /// Stable id of this device (persisted in `data_dir/device_id`).
    pub device_id: String,
    /// Lowercased executable names whose copies are never stored
    /// (password managers by default).
    pub excluded_apps: Vec<String>,
    /// Restrict new captures and repeats to this profile, even after turning this off.
    pub device_only: bool,
    /// How long sensitive clips live before pruning (ms).
    pub sensitive_ttl_ms: Millis,
    /// Texts longer than this (bytes) are skipped.
    pub max_text_bytes: usize,
    /// Encoded PNGs bigger than this are stored thumbnail-only: the trail
    /// stays searchable but the full-size copy is never written to disk.
    pub max_image_bytes: usize,
}

impl PipelineConfig {
    /// Defaults rooted at `data_dir`; creates the dir and device id file.
    pub fn with_defaults(data_dir: PathBuf) -> Result<PipelineConfig> {
        let data_dir = std::path::absolute(&data_dir).unwrap_or(data_dir);
        create_data_dirs(&data_dir)?;
        Ok(PipelineConfig {
            device_id: load_or_create_device_id(&data_dir)?,
            data_dir,
            device_only: false,
            excluded_apps: DEFAULT_EXCLUDED_APPS
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
            sensitive_ttl_ms: 60 * 60 * 1000,
            max_text_bytes: 2 * 1024 * 1024,
            max_image_bytes: 8 * 1024 * 1024,
        })
    }
}

fn create_data_dirs(data_dir: &Path) -> Result<()> {
    for dir in [
        data_dir.to_path_buf(),
        data_dir.join(IMAGES_DIR),
        data_dir.join(THUMBS_DIR),
    ] {
        fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
    }
    Ok(())
}

fn load_or_create_device_id(data_dir: &Path) -> Result<String> {
    let path = data_dir.join(DEVICE_ID_FILE);
    match fs::read_to_string(&path) {
        Ok(s) => {
            let id = s.trim();
            let valid = !id.is_empty()
                && id.len() <= 64
                && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
            if valid {
                return Ok(id.to_owned());
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(e).with_context(|| format!("read {}", path.display())),
    }
    let id = Ulid::generate().to_string();
    fs::write(&path, &id).with_context(|| format!("write {}", path.display()))?;
    Ok(id)
}

/// Which devices a history clear applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClearScope {
    /// This device only (like retention); synced devices keep their clips.
    LocalOnly,
    /// Also emit per-clip delete tombstones for the sync engine.
    AllDevices,
}

/// Snapshot for a destructive confirmation. No clip content leaves the store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClearPreview {
    pub clearable: i64,
    pub protected: i64,
    pub trashed: i64,
    /// Among the clearable rows, those eligible for a sync tombstone.
    pub syncable: i64,
    pub keep_pinned: bool,
    pub scope: ClearScope,
    pub revision: String,
}

fn clear_preview(conn: &Connection, keep_pinned: bool, scope: ClearScope) -> Result<ClearPreview> {
    let mut revision = Sha256::new();
    revision.update([keep_pinned as u8, (scope == ClearScope::AllDevices) as u8]);
    let mut preview = ClearPreview {
        clearable: 0,
        protected: 0,
        trashed: conn.query_row("SELECT count(*) FROM trash", [], |r| r.get(0))?,
        syncable: 0,
        keep_pinned,
        scope,
        revision: String::new(),
    };
    // Bind the confirmation to the actual selection, including repeat copies.
    // Counting alone misses a pin and unpin, or a deletion followed by an add.
    let mut stmt = conn.prepare(
        "SELECT id, last_seen_at, copy_count, pinned, collection_id IS NOT NULL,
         masked OR content_hash IN (SELECT content_hash FROM device_only)
         FROM clips ORDER BY pk",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let pinned: bool = row.get(3)?;
        let collected: bool = row.get(4)?;
        if keep_pinned && (pinned || collected) {
            preview.protected += 1;
            continue;
        }
        let masked: bool = row.get(5)?;
        preview.clearable += 1;
        preview.syncable += i64::from(!masked);
        let id = row.get_ref(0)?.as_str()?;
        revision.update((id.len() as u64).to_le_bytes());
        revision.update(id.as_bytes());
        revision.update(row.get::<_, i64>(1)?.to_le_bytes());
        revision.update(row.get::<_, i64>(2)?.to_le_bytes());
        revision.update([pinned as u8, collected as u8, masked as u8]);
    }
    preview.revision = revision
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Ok(preview)
}

pub struct Pipeline {
    config: PipelineConfig,
    store: Arc<Store>,
}

impl Pipeline {
    /// Open `data_dir/clips.db` and build a pipeline.
    pub fn open(mut config: PipelineConfig) -> Result<Pipeline> {
        if let Ok(abs) = std::path::absolute(&config.data_dir) {
            config.data_dir = abs;
        }
        create_data_dirs(&config.data_dir)?;
        let store = Store::open(&config.data_dir.join(DB_FILE))?;
        // Image files from before at-rest encryption, encrypted off the
        // startup path (readers handle both forms meanwhile).
        if crate::dbkey::has_db_key(&config.data_dir) {
            let dir = config.data_dir.clone();
            let _ = std::thread::Builder::new()
                .name("clipd-encrypt-images".into())
                .spawn(move || {
                    crate::imagefile::encrypt_existing(&dir, &[IMAGES_DIR, THUMBS_DIR]);
                });
        }
        Ok(Pipeline {
            config,
            store: Arc::new(store),
        })
    }

    pub fn store(&self) -> &Arc<Store> {
        &self.store
    }

    pub fn config(&self) -> &PipelineConfig {
        &self.config
    }

    /// True if copies from `app` (an executable name or path) are dropped.
    pub fn is_excluded_app(&self, app: &str) -> bool {
        matches_source(&self.config.excluded_apps, app)
    }

    /// Preserve a local restriction when a clipboard action produces a
    /// different dedup hash (formatting, path conversion, joined copies).
    pub fn protect_derived_text<'a>(
        &self,
        ids: impl IntoIterator<Item = &'a str>,
        text: &str,
    ) -> Result<()> {
        for id in ids {
            let hash = self
                .store
                .content_hash(id)?
                .context("Missing source clip")?;
            if self.config.device_only || self.store.is_device_only(&hash)? {
                let mark = |value: &str| {
                    self.store.restrict_to_device(&hash_parts(
                        b"text",
                        &[normalize_text(value).as_bytes()],
                    ))
                };
                mark(text)?;
                if classify_text(text).kind == Kind::Link
                    && let Ok(clean) = crate::apply_transform(crate::Transform::CleanUrl, text)
                {
                    mark(&clean)?;
                }
                break;
            }
        }
        Ok(())
    }

    /// Explicit plain-text save. A normal ingest can bump an unrelated row or
    /// replace its HTML. Only insert a fresh row, under the same write lock as
    /// source validation and the device-only marker.
    pub fn save_draft(
        &self,
        id: &str,
        original: &str,
        revision: Millis,
        draft: &str,
    ) -> Result<String> {
        anyhow::ensure!(
            draft.len() <= self.config.max_text_bytes.min(2 * 1024 * 1024)
                && !draft.trim().is_empty(),
            "Choose up to 2 MiB of nonblank text"
        );
        let hash = text_hash(draft);
        let class = classify_text(draft);
        let masked = class.kind == Kind::Sensitive;
        let new_id = Ulid::generate().to_string();
        let chars = draft.chars().count() as i64;
        let lines = draft.lines().count().max(1) as i64;
        self.store.quiet(|conn| {
            let now = now_millis();
            let expiry: Option<Millis> = conn
                .query_row(
                    "SELECT expires_at FROM clips WHERE id=?1 AND last_seen_at=?2 AND text=?3
                 AND masked=0 AND kind NOT IN ('sensitive','file','image')
                 AND (expires_at IS NULL OR expires_at>?4)",
                    params![id, revision, original, now],
                    |row| row.get(0),
                )
                .context("Clip changed. Reopen it.")?;
            let expiry = expiry
                .into_iter()
                .chain(masked.then(|| now.saturating_add(self.config.sensitive_ttl_ms)))
                .min();
            conn.execute(
                "INSERT OR IGNORE INTO device_only(content_hash) VALUES(?1)",
                [&hash],
            )?;
            let inserted = conn.execute(
                "INSERT INTO clips(id,content_hash,kind,subkind,text,char_count,line_count,
                 device_id,created_at,last_seen_at,masked,expires_at)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?9,?10,?11)
                 ON CONFLICT(content_hash) DO NOTHING",
                params![
                    new_id,
                    hash,
                    class.kind.as_str(),
                    class.subkind,
                    draft,
                    chars,
                    lines,
                    self.config.device_id,
                    now,
                    masked,
                    expiry
                ],
            )?;
            anyhow::ensure!(inserted == 1, "This text already exists in history");
            Ok(new_id)
        })
    }

    pub fn ingest(&self, raw: RawClip) -> Result<IngestOutcome> {
        if raw
            .source_app
            .as_deref()
            .is_some_and(|a| self.is_excluded_app(a))
        {
            return Ok(skipped("excluded source app"));
        }
        let at = if raw.captured_at > 0 {
            raw.captured_at
        } else {
            now_millis()
        };
        let outcome = match raw.content {
            RawContent::Text { text, html } => self.ingest_text(text, html, raw.source_app, at)?,
            RawContent::Image {
                width,
                height,
                rgba,
            } => self.ingest_image(width, height, rgba, raw.source_app, raw.source_url, at)?,
            RawContent::Files(paths) => self.ingest_files(paths, raw.source_app, at)?,
        };
        match &outcome {
            IngestOutcome::Stored { id, kind } => {
                tracing::debug!(%id, kind = kind.as_str(), "clip stored")
            }
            IngestOutcome::Bumped { id, kind } => {
                tracing::debug!(%id, kind = kind.as_str(), "clip bumped")
            }
            IngestOutcome::Skipped { reason } => tracing::debug!(%reason, "clip skipped"),
        }
        Ok(outcome)
    }

    fn ingest_text(
        &self,
        text: String,
        html: Option<String>,
        source_app: Option<String>,
        at: Millis,
    ) -> Result<IngestOutcome> {
        if text.len() > self.config.max_text_bytes {
            return Ok(skipped(format!("text too large ({} bytes)", text.len())));
        }
        let normalized = normalize_text(&text);
        if normalized.trim().is_empty() {
            return Ok(skipped("empty text"));
        }
        let content_hash = hash_parts(b"text", &[normalized.as_bytes()]);
        let class = classify_text(&text);
        let sensitive = class.kind == Kind::Sensitive;
        // Never keep a rich copy of a secret; drop oversized/blank HTML too.
        let html = crate::classify::safe_html(html.filter(|h| {
            !sensitive && h.len() <= self.config.max_text_bytes && !h.trim().is_empty()
        }));
        let clip = NewClip {
            id: Ulid::generate().to_string(),
            content_hash,
            kind: class.kind,
            subkind: class.subkind,
            char_count: text.chars().count() as i64,
            line_count: text.lines().count().max(1) as i64,
            text: Some(text),
            html,
            files: Vec::new(),
            image_path: None,
            thumb_path: None,
            width: None,
            height: None,
            source_app,
            device_id: self.config.device_id.clone(),
            created_at: at,
            masked: sensitive,
            expires_at: sensitive.then(|| at.saturating_add(self.config.sensitive_ttl_ms)),
        };
        self.persist(clip)
    }

    fn ingest_files(
        &self,
        paths: Vec<String>,
        source_app: Option<String>,
        at: Millis,
    ) -> Result<IngestOutcome> {
        let paths: Vec<String> = paths.into_iter().filter(|p| !p.trim().is_empty()).collect();
        if paths.is_empty() {
            return Ok(skipped("empty file list"));
        }
        let mut sorted: Vec<&[u8]> = paths.iter().map(|p| p.as_bytes()).collect();
        sorted.sort_unstable();
        // NUL can't appear in a path, so it's an unambiguous separator.
        let legacy = hash_parts(b"files", &[&sorted.join(&0u8)]);
        // Old clients identified a set, so an old row may have any order.
        // Never reinterpret an existing phone index against a different order.
        let content_hash = if paths.len() == 1 {
            legacy
        } else {
            let ordered = hash_parts(b"ordered-files", &[paths.join("\0").as_bytes()]);
            // Carry forward set-wide restrictions from older profiles.
            if self.config.device_only {
                self.store.restrict_to_device(&legacy)?;
            }
            if self.store.is_device_only(&legacy)? {
                self.store.restrict_to_device(&ordered)?;
            }
            ordered
        };
        let text = paths.join("\n");
        let clip = NewClip {
            id: Ulid::generate().to_string(),
            content_hash,
            kind: Kind::File,
            subkind: Some("files".to_owned()),
            char_count: text.chars().count() as i64,
            line_count: paths.len() as i64,
            text: Some(text),
            html: None,
            files: paths,
            image_path: None,
            thumb_path: None,
            width: None,
            height: None,
            source_app,
            device_id: self.config.device_id.clone(),
            created_at: at,
            masked: false,
            expires_at: None,
        };
        self.persist(clip)
    }

    fn ingest_image(
        &self,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        source_app: Option<String>,
        source_url: Option<String>,
        at: Millis,
    ) -> Result<IngestOutcome> {
        let source_url = source_url.filter(|u| is_web_url(u));
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(4));
        if width == 0 || height == 0 || expected != Some(rgba.len()) {
            return Ok(skipped("invalid image buffer"));
        }
        let content_hash = image_hash(width, height, &rgba);
        if self.config.device_only {
            self.store.restrict_to_device(&content_hash)?;
        }
        // Cheap path for repeats: skip PNG encoding entirely — unless the
        // stored clip was kept thumbnail-only under a lower cap and now
        // fits, in which case we restore the full copy.
        if let Some(id) = self.store.bump_existing(
            &content_hash,
            at,
            source_app.as_deref(),
            &self.config.device_id,
            None,
        )? {
            if let Some(url) = &source_url {
                // A re-copy from the web: remember where, if we didn't know.
                self.store.quiet(|conn| {
                    Ok(conn.execute(
                        "UPDATE clips SET text = ?2 WHERE id = ?1 AND text IS NULL",
                        params![id, url],
                    )?)
                })?;
            }
            if let Some(clip) = self.store.get(&id)?
                && clip.image_path.is_none()
            {
                let img = RgbaImage::from_raw(width, height, rgba).context("image buffer size")?;
                let png = encode_png(&img)?;
                if png.len() <= self.config.max_image_bytes {
                    let path = self
                        .config
                        .data_dir
                        .join(IMAGES_DIR)
                        .join(format!("{id}.png"));
                    write_bytes_atomic(&path, &png)?;
                    let path_str = path.to_string_lossy().into_owned();
                    let updated = self.store.quiet(|conn| {
                        Ok(conn.execute(
                            "UPDATE clips SET image_path = ?2 \
                                 WHERE id = ?1 AND image_path IS NULL",
                            params![id, path_str],
                        )?)
                    })?;
                    if updated == 0 {
                        remove_files([&path]);
                    }
                }
            }
            return Ok(IngestOutcome::Bumped {
                id,
                kind: Kind::Image,
            });
        }

        let id = Ulid::generate().to_string();
        let img = RgbaImage::from_raw(width, height, rgba).context("image buffer size")?;
        let image_path = self
            .config
            .data_dir
            .join(IMAGES_DIR)
            .join(format!("{id}.png"));
        let thumb_path = self
            .config
            .data_dir
            .join(THUMBS_DIR)
            .join(format!("{id}.png"));
        // Encode once; a PNG over the cap keeps the trail thumbnail-only
        // and the full-size copy is never written.
        let png = encode_png(&img)?;
        let keep_full = png.len() <= self.config.max_image_bytes;
        if keep_full {
            write_bytes_atomic(&image_path, &png)?;
        }
        if let Err(e) = write_png(&thumbnail(&img), &thumb_path) {
            if keep_full {
                remove_files([&image_path]);
            }
            return Err(e);
        }

        let clip = NewClip {
            id,
            content_hash,
            kind: Kind::Image,
            subkind: None,
            text: source_url,
            html: None,
            files: Vec::new(),
            image_path: keep_full.then(|| image_path.to_string_lossy().into_owned()),
            thumb_path: Some(thumb_path.to_string_lossy().into_owned()),
            width: Some(i64::from(width)),
            height: Some(i64::from(height)),
            char_count: 0,
            line_count: 0,
            source_app,
            device_id: self.config.device_id.clone(),
            created_at: at,
            masked: false,
            expires_at: None,
        };
        let result = self.persist(clip);
        // Lost a race with an identical image (or the insert failed): our
        // freshly written files belong to nobody.
        if !matches!(result, Ok(IngestOutcome::Stored { .. })) {
            remove_files([&image_path, &thumb_path]);
        }
        result
    }

    /// Link an image clip to the file the OS saved it as (a screenshot), so
    /// "Open in folder" can show the real file. Local only: the path means
    /// nothing on other devices, so the change is not journaled and sync
    /// never sends `files` for images. Returns false when the clip is gone,
    /// isn't an image, or is already linked.
    pub fn link_image_file(&self, id: &str, path: &str) -> Result<bool> {
        let files = serde_json::to_string(&[path])?;
        let updated = self.store.quiet(|conn| {
            Ok(conn.execute(
                "UPDATE clips SET files = ?2, subkind = 'screenshot'                      WHERE id = ?1 AND kind = 'image' AND files = '[]'",
                params![id, files],
            )?)
        })?;
        Ok(updated > 0)
    }

    fn persist(&self, clip: NewClip) -> Result<IngestOutcome> {
        let kind = clip.kind;
        if self.config.device_only && !clip.masked && clip.kind != Kind::Image {
            self.store.restrict_to_device(&clip.content_hash)?;
        }
        let (id, inserted) = self.store.upsert(clip)?;
        Ok(if inserted {
            IngestOutcome::Stored { id, kind }
        } else {
            IngestOutcome::Bumped { id, kind }
        })
    }

    /// Delete a clip and its files on disk.
    pub fn delete(&self, id: &str) -> Result<()> {
        let files = self.store.delete(id)?;
        remove_files(&files);
        Ok(())
    }

    /// How many clips [`Pipeline::clear_history`] would remove.
    pub fn count_clearable(&self, keep_pinned: bool) -> Result<i64> {
        self.store.count_clearable(keep_pinned)
    }

    pub fn preview_clear(&self, keep_pinned: bool, scope: ClearScope) -> Result<ClearPreview> {
        let mut conn = self.store.conn();
        let tx = conn.transaction()?;
        let preview = clear_preview(&tx, keep_pinned, scope)?;
        tx.commit()?;
        Ok(preview)
    }

    /// Clear only if the selection still matches what was confirmed.
    pub fn clear_confirmed(&self, preview: &ClearPreview) -> Result<usize> {
        self.clear_checked(preview.keep_pinned, preview.scope, Some(preview))
    }

    /// Clear live history and its image files; Trash is a separate action.
    ///
    /// [`ClearScope::LocalOnly`] behaves like retention (see
    /// `delete_local`): nothing is journaled, so other synced devices keep
    /// their copies. [`ClearScope::AllDevices`] goes through the normal
    /// delete path, so each unmasked clip leaves a delete tombstone in the
    /// journal and the sync engine removes it on the other devices. Pinned
    /// clips are untouched when `keep_pinned` (on every device). Masked
    /// (sensitive) clips are never journaled, so they only ever clear here.
    pub fn clear_history(&self, keep_pinned: bool, scope: ClearScope) -> Result<usize> {
        self.clear_checked(keep_pinned, scope, None)
    }

    fn clear_checked(
        &self,
        keep_pinned: bool,
        scope: ClearScope,
        confirmed: Option<&ClearPreview>,
    ) -> Result<usize> {
        let clear = |conn: &Connection| {
            if let Some(preview) = confirmed
                && &clear_preview(conn, keep_pinned, scope)? != preview
            {
                anyhow::bail!("History changed. Review the new count and confirm again.");
            }
            crate::store::clear_rows(conn, keep_pinned)
        };
        let (count, files) = match scope {
            ClearScope::AllDevices => {
                let mut conn = self.store.conn();
                let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
                let result = clear(&tx)?;
                tx.commit()?;
                result
            }
            ClearScope::LocalOnly => self.store.quiet(clear)?,
        };
        remove_files(&files);
        tracing::debug!(count, ?scope, keep_pinned, "history cleared");
        Ok(count)
    }

    /// Delete one bounded batch under the active local retention policy.
    pub fn retain_batch(
        &self,
        cutoff: Millis,
        limit: u32,
        enabled: impl FnOnce() -> bool,
    ) -> Result<usize> {
        let (count, files) = self.store.quiet(|conn| {
            // We already hold the database write lock. Recheck after any wait.
            if !enabled() {
                return Ok((0, Vec::new()));
            }
            crate::store::retention_rows(conn, cutoff, limit.min(500))
        })?;
        remove_files(&files);
        Ok(count)
    }

    /// Remove expired clips and their files. Returns how many were removed.
    pub fn prune(&self) -> Result<usize> {
        let now = now_millis();
        let (count, files) = self.store.prune_expired_counted(now)?;
        let count = count + self.store.expire_inbox()?;
        remove_files(&files);
        // The sync journal only needs to bridge short gaps (sync engine not
        // running); a month is plenty.
        self.store
            .trim_journal(now - crate::synced::JOURNAL_KEEP_MS)?;
        if count > 0 {
            tracing::debug!(count, "pruned expired clips");
        }
        Ok(count)
    }
}

pub(crate) fn skipped(reason: impl Into<String>) -> IngestOutcome {
    IngestOutcome::Skipped {
        reason: reason.into(),
    }
}

/// Shared by image ingestion and the short-lived clipboard replay check.
pub fn image_hash(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    hash_parts(
        b"image",
        &[&width.to_le_bytes(), &height.to_le_bytes(), rgba],
    )
}

/// Dedup form of a text: CRLF → LF, trailing whitespace dropped.
pub fn text_hash(text: &str) -> Vec<u8> {
    hash_parts(b"text", &[normalize_text(text).as_bytes()])
}

fn normalize_text(text: &str) -> String {
    text.replace("\r\n", "\n").trim_end().to_owned()
}

/// SHA-256 over a domain tag plus length-prefixed parts, so different
/// content types (and part boundaries) can never collide.
fn hash_parts(domain: &[u8], parts: &[&[u8]]) -> Vec<u8> {
    let mut h = Sha256::new();
    h.update(domain);
    for part in parts {
        h.update((part.len() as u64).to_le_bytes());
        h.update(part);
    }
    h.finalize().to_vec()
}

/// An http(s) address short enough to be a real page URL.
fn is_web_url(u: &str) -> bool {
    u.len() <= 2048 && (u.starts_with("https://") || u.starts_with("http://"))
}

/// A PNG preview of an image file's bytes (PNG, JPEG, WebP, GIF or BMP),
/// scaled so its longer side is at most `max_side` (never upscaled).
pub fn preview_png(bytes: &[u8], max_side: u32) -> Result<Vec<u8>> {
    let img = image::load_from_memory(bytes)
        .context("not an image this build can read")?
        .to_rgba8();
    let (w, h) = img.dimensions();
    let scale = (f64::from(max_side) / f64::from(w.max(h))).min(1.0);
    let fit = |v: u32| ((f64::from(v) * scale).round() as u32).max(1);
    let small = if scale < 1.0 {
        imageops::thumbnail(&img, fit(w), fit(h))
    } else {
        img
    };
    encode_png(&small)
}

pub(crate) fn thumbnail(img: &RgbaImage) -> RgbaImage {
    let (w, h) = img.dimensions();
    let (tw, th) = thumb_size(w, h);
    if (tw, th) == (w, h) {
        img.clone()
    } else {
        imageops::thumbnail(img, tw, th)
    }
}

/// Fit (w, h) inside the thumbnail box keeping aspect; never upscale.
fn thumb_size(w: u32, h: u32) -> (u32, u32) {
    let scale = (f64::from(THUMB_MAX_WIDTH) / f64::from(w))
        .min(f64::from(THUMB_MAX_HEIGHT) / f64::from(h))
        .min(1.0);
    let fit = |v: u32| ((f64::from(v) * scale).round() as u32).max(1);
    (fit(w), fit(h))
}

/// Render an image buffer as PNG bytes.
pub(crate) fn encode_png(img: &RgbaImage) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut buf), ImageFormat::Png)?;
    Ok(buf)
}

/// Atomic, and encrypted when the data dir is unlocked.
fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    crate::imagefile::write_image(path, bytes)
}

/// Encode as PNG and write like [`write_bytes_atomic`].
pub(crate) fn write_png(img: &RgbaImage, path: &Path) -> Result<()> {
    crate::imagefile::write_image(path, &encode_png(img)?)
}

pub(crate) fn remove_files<P: AsRef<Path>>(paths: impl IntoIterator<Item = P>) {
    for p in paths {
        let p = p.as_ref();
        if let Err(e) = fs::remove_file(p)
            && e.kind() != ErrorKind::NotFound
        {
            tracing::warn!(path = %p.display(), error = %e, "could not remove clip file");
        }
    }
}

/// Match the executable name only, without retaining paths or window titles.
pub fn matches_source(patterns: &[String], app: &str) -> bool {
    let name = app
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(app)
        .trim()
        .to_lowercase();
    !name.is_empty()
        && patterns
            .iter()
            .any(|pattern| wildcard_match(&pattern.to_lowercase(), &name))
}

fn wildcard_match(pattern: &str, text: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) = (pattern.chars().collect(), text.chars().collect());
    let (mut pi, mut ti) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while ti < t.len() {
        if pi < p.len() && p[pi] != '*' && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some((pi, ti));
            pi += 1;
        } else if let Some((sp, st)) = star {
            pi = sp + 1;
            ti = st + 1;
            star = Some((sp, st + 1));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new() -> TempDir {
            let dir = std::env::temp_dir().join(format!("clipd-test-{}", Ulid::generate()));
            fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn pipeline(dir: &TempDir) -> Pipeline {
        Pipeline::open(PipelineConfig::with_defaults(dir.0.clone()).unwrap()).unwrap()
    }

    fn raw(content: RawContent, app: Option<&str>) -> RawClip {
        RawClip {
            content,
            source_app: app.map(str::to_owned),
            captured_at: now_millis(),
            source_url: None,
        }
    }

    fn text(s: &str) -> RawClip {
        raw(
            RawContent::Text {
                text: s.to_owned(),
                html: None,
            },
            Some("notepad.exe"),
        )
    }

    fn image(w: u32, h: u32, seed: u8) -> RawClip {
        let rgba = (0..w * h * 4)
            .map(|i| (i as u8).wrapping_add(seed))
            .collect();
        raw(
            RawContent::Image {
                width: w,
                height: h,
                rgba,
            },
            Some("snippingtool.exe"),
        )
    }

    #[test]
    fn property_drafts_require_exact_live_source_revision() {
        let dir = TempDir::new();
        let p = pipeline(&dir);
        for i in 0..24 {
            let original = format!("sample {i}");
            let id = stored_id(p.ingest(text(&original)).unwrap());
            let rev = p.store().get(&id).unwrap().unwrap().summary.last_seen_at;
            let draft = format!("draft {i}");
            let head = p.store().journal_head().unwrap();
            for stale in [rev - 1, rev + 1, i64::MAX, i64::MIN] {
                assert!(p.save_draft(&id, &original, stale, &draft).is_err());
            }
            assert!(p.save_draft(&id, "other", rev, &draft).is_err());
            assert!(p.save_draft(&id, &original, rev, &draft).is_ok());
            assert_eq!(p.store().journal_head().unwrap(), head);
            assert!(p.store().is_device_only(&text_hash(&draft)).unwrap());
            p.store().delete(&id).unwrap();
            assert!(p.save_draft(&id, &original, rev, "after deletion").is_err());
        }
    }

    #[test]
    fn draft_is_new_local_reclassified_and_preserves_deadline() {
        let dir = TempDir::new();
        let p = pipeline(&dir);
        let original = "example note";
        let id = stored_id(p.ingest(text(original)).unwrap());
        let rev = p.store().get(&id).unwrap().unwrap().summary.last_seen_at;
        assert!(
            p.save_draft(&id, original, rev, "example note\r\n")
                .is_err()
        );
        assert!(!p.store().is_device_only(&text_hash(original)).unwrap());
        let url = "https://example.org/draft";
        let saved = p.save_draft(&id, original, rev, url).unwrap();
        let item = p.store().get(&saved).unwrap().unwrap();
        assert_eq!(item.summary.kind, Kind::Link);
        assert_eq!(item.text.as_deref(), Some(url));
        assert!(item.html.is_none() && p.store().is_device_only(&text_hash(url)).unwrap());
        assert_eq!(p.store().live_sync_hashes(None).unwrap().len(), 1);
        assert_eq!(p.store().get(&id).unwrap().unwrap().summary.copy_count, 1);
        let deadline = now_millis() + 60_000;
        p.store()
            .conn()
            .execute(
                "UPDATE clips SET expires_at=?1 WHERE id=?2",
                params![deadline, id],
            )
            .unwrap();
        let secret = "ghp_A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q7r8";
        let hidden = p.save_draft(&id, original, rev, secret).unwrap();
        let item = p.store().get(&hidden).unwrap().unwrap();
        assert!(item.summary.masked);
        assert_eq!(item.summary.expires_at, Some(deadline));
        assert!(
            p.save_draft(&hidden, secret, item.summary.last_seen_at, "hidden")
                .is_err()
        );
    }

    #[test]
    fn draft_refuses_stale_deleted_and_expired_sources() {
        let dir = TempDir::new();
        let p = pipeline(&dir);
        let original = "source note";
        let id = stored_id(p.ingest(text(original)).unwrap());
        let rev = p.store().get(&id).unwrap().unwrap().summary.last_seen_at;
        assert!(p.save_draft(&id, "different", rev, "edit").is_err());
        assert!(p.save_draft(&id, original, rev - 1, "edit").is_err());
        p.store()
            .conn()
            .execute("UPDATE clips SET expires_at=1 WHERE id=?1", [&id])
            .unwrap();
        assert!(p.save_draft(&id, original, rev, "edit").is_err());
        p.delete(&id).unwrap();
        assert!(p.save_draft(&id, original, rev, "edit").is_err());
        assert!(!p.store().is_device_only(&text_hash("edit")).unwrap());
    }

    #[test]
    fn joined_text_inherits_device_only_after_mode_is_disabled() {
        let dir = TempDir::new();
        let p = pipeline(&dir);
        let ordinary = stored_id(p.ingest(text("public fixture")).unwrap());
        let mut cfg = p.config().clone();
        cfg.device_only = true;
        let private = Pipeline::open(cfg).unwrap();
        let id = stored_id(private.ingest(text("private fixture")).unwrap());
        p.protect_derived_text(
            [ordinary.as_str(), id.as_str()],
            "public fixture\nprivate fixture",
        )
        .unwrap();
        let joined = stored_id(p.ingest(text("public fixture\r\nprivate fixture")).unwrap());
        let hash = p.store().content_hash(&joined).unwrap().unwrap();
        assert!(p.store().is_device_only(&hash).unwrap());
        assert_eq!(p.store().live_sync_hashes(None).unwrap().len(), 1);
    }

    fn stored_id(o: IngestOutcome) -> String {
        match o {
            IngestOutcome::Stored { id, .. } => id,
            other => panic!("expected Stored, got {other:?}"),
        }
    }

    #[test]
    fn config_defaults_and_device_id_persist() {
        let dir = TempDir::new();
        let a = PipelineConfig::with_defaults(dir.0.join("data")).unwrap();
        assert!(a.data_dir.join("images").is_dir());
        assert!(a.data_dir.join("thumbs").is_dir());
        assert_eq!(a.device_id.len(), 26);
        assert_eq!(a.sensitive_ttl_ms, 3_600_000);
        assert_eq!(a.max_text_bytes, 2 * 1024 * 1024);
        assert_eq!(a.max_image_bytes, 8 * 1024 * 1024);
        assert!(a.excluded_apps.iter().any(|s| s == "keepassxc.exe"));
        let b = PipelineConfig::with_defaults(dir.0.join("data")).unwrap();
        assert_eq!(a.device_id, b.device_id);
    }

    #[test]
    fn text_store_dedup_and_normalization() {
        let dir = TempDir::new();
        let p = pipeline(&dir);
        let id = stored_id(p.ingest(text("line one\r\nline two  \r\n")).unwrap());
        assert_eq!(
            p.ingest(text("line one\nline two")).unwrap(),
            IngestOutcome::Bumped {
                id: id.clone(),
                kind: Kind::Text
            }
        );
        let clip = p.store().get(&id).unwrap().unwrap();
        // The original bytes are kept; only the hash is normalized.
        assert_eq!(clip.text.as_deref(), Some("line one\r\nline two  \r\n"));
        assert_eq!(clip.summary.copy_count, 2);
        assert_eq!(clip.summary.line_count, 2);
        assert_eq!(clip.summary.device_id, p.config().device_id);
    }

    #[test]
    fn skips_empty_large_and_excluded() {
        let dir = TempDir::new();
        let p = pipeline(&dir);
        for o in [
            p.ingest(text("   \n\t ")).unwrap(),
            p.ingest(text(&"x".repeat(p.config().max_text_bytes + 1)))
                .unwrap(),
            p.ingest(raw(
                RawContent::Text {
                    text: "hunter2".into(),
                    html: None,
                },
                Some(r"C:\Program Files\KeePassXC\KeePassXC.exe"),
            ))
            .unwrap(),
            p.ingest(raw(
                RawContent::Text {
                    text: "x".into(),
                    html: None,
                },
                Some("KeeperPasswordManager.exe"),
            ))
            .unwrap(),
            p.ingest(raw(RawContent::Files(vec![" ".into()]), None))
                .unwrap(),
            p.ingest(raw(
                RawContent::Image {
                    width: 2,
                    height: 2,
                    rgba: vec![0; 3],
                },
                None,
            ))
            .unwrap(),
        ] {
            assert!(matches!(o, IngestOutcome::Skipped { .. }), "{o:?}");
        }
        assert!(p.store().list(&ListQuery::default()).unwrap().is_empty());
        assert!(!p.is_excluded_app("chrome.exe"));
    }

    #[test]
    fn disclosure_scans_full_text_and_keeps_formatting_local() {
        let dir = TempDir::new();
        let p = pipeline(&dir);
        for offset in [0, 1, 6_666, 6_667, 19_990, 19_999, 20_000, 20_001, 24_000] {
            let body = format!("{} -----BEGIN PRIVATE KEY-----", "界".repeat(offset));
            let id = stored_id(p.ingest(text(&body)).unwrap());
            assert!(p.store().get(&id).unwrap().unwrap().summary.masked);
        }
        assert!(p.store().live_sync_hashes(None).unwrap().is_empty());
        let id = stored_id(
            p.ingest(raw(
                RawContent::Text {
                    text: "safe title".into(),
                    html: Some("<b data-value='AKIAIOSFODNN7EXAMPLE'>safe title</b>".into()),
                },
                None,
            ))
            .unwrap(),
        );
        let hash = p.store().content_hash(&id).unwrap().unwrap();
        assert!(
            p.store()
                .get_by_hash(&hash)
                .unwrap()
                .unwrap()
                .clip
                .html
                .is_none()
        );
    }

    #[test]
    fn rich_secrets_never_follow_safe_plain_text() {
        let dir = TempDir::new();
        let p = pipeline(&dir);
        for offset in [0, 20_001] {
            let text = format!("safe label {offset}");
            let html = format!(
                "<div>{}<a data-token='AKIAIOSFODNN7EXAMPLE'>ok</a></div>",
                "x".repeat(offset)
            );
            let id = stored_id(
                p.ingest(raw(
                    RawContent::Text {
                        text: text.clone(),
                        html: Some(html.clone()),
                    },
                    None,
                ))
                .unwrap(),
            );
            let db = p.store();
            assert!(
                db.conn()
                    .query_row("SELECT html IS NULL FROM clips WHERE id=?1", [&id], |row| {
                        row.get::<_, bool>(0)
                    })
                    .unwrap()
            );
            db.conn()
                .execute("UPDATE clips SET html=?1 WHERE id=?2", [&html, &id])
                .unwrap();
            let local = db.get(&id).unwrap().unwrap();
            assert_eq!(local.text.as_deref(), Some(text.as_str()));
            assert!(local.html.is_none());
            p.trash(&id).unwrap();
            assert!(db.get_trashed(&id).unwrap().unwrap().html.is_none());
        }
    }

    #[test]
    fn latest_copy_replaces_or_clears_formatting_without_losing_favorite() {
        let dir = TempDir::new();
        let p = pipeline(&dir);
        let copy = |at, html: Option<&str>| {
            let mut input = raw(
                RawContent::Text {
                    text: "Same title".into(),
                    html: html.map(str::to_owned),
                },
                None,
            );
            input.captured_at = at;
            p.ingest(input).unwrap()
        };
        let id = stored_id(copy(1, Some("<a href='/old'>Same title</a>")));
        p.store().set_pinned(&id, true).unwrap();
        p.store().set_alias(&id, Some("saved")).unwrap();
        let new = "<a href='/new'>Same title</a>";
        copy(2, Some(new));
        assert_eq!(
            p.store().get(&id).unwrap().unwrap().html.as_deref(),
            Some(new)
        );
        copy(3, None);
        let row = p.store().get(&id).unwrap().unwrap();
        assert!(row.html.is_none());
        assert!(row.summary.pinned);
        assert_eq!(row.summary.alias.as_deref(), Some("saved"));
        assert_eq!((row.summary.copy_count, row.summary.last_seen_at), (3, 3));
        for at in 4..68 {
            let rich = format!("<b data-copy='{at}'>Same title</b>");
            let expected = (at % 5 < 3).then_some(rich.as_str());
            copy(at, expected);
            let row = p.store().get(&id).unwrap().unwrap();
            assert_eq!(row.html.as_deref(), expected);
            assert_eq!(row.summary.last_seen_at, at);
            assert_eq!(row.summary.copy_count, at);
            assert!(row.summary.pinned);
            assert_eq!(row.summary.alias.as_deref(), Some("saved"));
        }
    }

    #[test]
    fn classifies_and_keeps_html() {
        let dir = TempDir::new();
        let p = pipeline(&dir);
        let id = stored_id(
            p.ingest(raw(
                RawContent::Text {
                    text: "https://www.github.com/rust-lang".into(),
                    html: Some("<a href=\"https://github.com/rust-lang\">x</a>".into()),
                },
                Some("chrome.exe"),
            ))
            .unwrap(),
        );
        let clip = p.store().get(&id).unwrap().unwrap();
        assert_eq!(clip.summary.kind, Kind::Link);
        assert_eq!(clip.summary.subkind.as_deref(), Some("github.com"));
        assert!(clip.html.is_some());
        assert_eq!(clip.summary.expires_at, None);
    }

    #[test]
    fn sensitive_is_masked_with_expiry_and_pruned() {
        let dir = TempDir::new();
        let p = pipeline(&dir);
        let before = now_millis();
        let id = stored_id(
            p.ingest(raw(
                RawContent::Text {
                    text: "ghp_A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q7r8".into(),
                    html: Some("<b>token</b>".into()),
                },
                Some("chrome.exe"),
            ))
            .unwrap(),
        );
        let clip = p.store().get(&id).unwrap().unwrap();
        assert_eq!(clip.summary.kind, Kind::Sensitive);
        assert_eq!(clip.summary.subkind.as_deref(), Some("api-key"));
        assert!(clip.summary.masked);
        assert!(clip.html.is_none());
        let exp = clip.summary.expires_at.unwrap();
        assert!(exp >= before + 3_600_000 && exp <= now_millis() + 3_600_000);
        let found = p
            .store()
            .list(&ListQuery {
                search: Some("ghp_A1b".into()),
                ..Default::default()
            })
            .unwrap();
        assert!(found.is_empty());

        assert_eq!(p.prune().unwrap(), 0);
        let mut cfg = p.config().clone();
        cfg.sensitive_ttl_ms = -1;
        let p2 = Pipeline::open(cfg).unwrap();
        stored_id(p2.ingest(text("482913")).unwrap());
        assert_eq!(p2.prune().unwrap(), 1);
    }

    #[test]
    fn screenshot_link_is_local_and_never_deletes_the_file() {
        let dir = TempDir::new();
        let p = pipeline(&dir);
        let id = stored_id(p.ingest(image(40, 30, 7)).unwrap());
        let shot = dir.0.join("Screenshot (1).png");
        std::fs::write(&shot, b"not ours").unwrap();
        let shot_str = shot.to_string_lossy().into_owned();

        assert!(p.link_image_file(&id, &shot_str).unwrap());
        assert!(!p.link_image_file(&id, "other.png").unwrap(), "linked once");
        let clip = p.store().get(&id).unwrap().unwrap();
        assert_eq!(clip.summary.files, vec![shot_str.clone()]);
        assert_eq!(clip.summary.subkind.as_deref(), Some("screenshot"));

        let text_id = stored_id(p.ingest(text("hello there")).unwrap());
        assert!(
            !p.link_image_file(&text_id, &shot_str).unwrap(),
            "images only"
        );

        p.delete(&id).unwrap();
        assert!(shot.exists(), "the user's screenshot is not ours to delete");
    }

    #[test]
    fn image_keeps_the_page_it_was_copied_from() {
        let dir = TempDir::new();
        let p = pipeline(&dir);
        let from = |seed, url: &str| RawClip {
            source_url: Some(url.into()),
            ..image(20, 10, seed)
        };
        let id = stored_id(p.ingest(from(1, "https://www.reddit.com/r/pics/")).unwrap());
        let clip = p.store().get(&id).unwrap().unwrap();
        assert_eq!(clip.text.as_deref(), Some("https://www.reddit.com/r/pics/"));
        assert_eq!(clip.summary.preview, "https://www.reddit.com/r/pics/");
        assert_eq!(clip.summary.char_count, 0);

        let other = stored_id(p.ingest(from(2, "javascript:alert(1)")).unwrap());
        assert_eq!(
            p.store().get(&other).unwrap().unwrap().text,
            None,
            "web pages only"
        );

        // Copied first without a source (e.g. from an app), later from the web.
        let plain = stored_id(p.ingest(image(20, 10, 3)).unwrap());
        p.ingest(from(3, "https://example.com/a")).unwrap();
        let clip = p.store().get(&plain).unwrap().unwrap();
        assert_eq!(clip.text.as_deref(), Some("https://example.com/a"));
    }

    #[test]
    fn images_write_png_and_thumbnail_once() {
        let dir = TempDir::new();
        let p = pipeline(&dir);
        let id = stored_id(p.ingest(image(1200, 400, 0)).unwrap());
        let clip = p.store().get(&id).unwrap().unwrap();
        assert_eq!(clip.summary.kind, Kind::Image);
        assert_eq!(clip.summary.subkind, None);
        assert_eq!(
            (clip.summary.width, clip.summary.height),
            (Some(1200), Some(400))
        );
        let full = clip.image_path.clone().unwrap();
        let thumb = clip.summary.thumb_path.clone().unwrap();
        assert!(Path::new(&full).is_absolute());
        assert_eq!(image::image_dimensions(&full).unwrap(), (1200, 400));
        assert_eq!(image::image_dimensions(&thumb).unwrap(), (480, 160));

        let mtime = fs::metadata(&full).unwrap().modified().unwrap();
        assert_eq!(
            p.ingest(image(1200, 400, 0)).unwrap(),
            IngestOutcome::Bumped {
                id: id.clone(),
                kind: Kind::Image
            }
        );
        assert_eq!(fs::metadata(&full).unwrap().modified().unwrap(), mtime);
        let images = fs::read_dir(dir.0.join("images")).unwrap().count();
        assert_eq!(images, 1, "no stray or temp files");

        // Small images are not upscaled.
        let small = stored_id(p.ingest(image(20, 10, 7)).unwrap());
        let small_thumb = p
            .store()
            .get(&small)
            .unwrap()
            .unwrap()
            .summary
            .thumb_path
            .unwrap();
        assert_eq!(image::image_dimensions(small_thumb).unwrap(), (20, 10));

        p.delete(&id).unwrap();
        assert!(!Path::new(&full).exists());
        assert!(!Path::new(&thumb).exists());
        assert!(p.store().get(&id).unwrap().is_none());
        p.delete(&id).unwrap();
    }

    #[test]
    fn property_recopy_restores_full_image_after_raising_cap() {
        for (w, h) in [(1, 1), (40, 30), (17, 83), (256, 128)] {
            let dir = TempDir::new();
            let mut cfg = PipelineConfig::with_defaults(dir.0.clone()).unwrap();
            cfg.max_image_bytes = 1; // every PNG is over the cap
            let p = Pipeline::open(cfg).unwrap();
            let id = stored_id(p.ingest(image(w, h, 1)).unwrap());
            let clip = p.store().get(&id).unwrap().unwrap();
            assert!(clip.image_path.is_none(), "full image dropped over the cap");
            let thumb = clip.summary.thumb_path.clone().unwrap();
            assert!(Path::new(&thumb).exists());
            assert_eq!(fs::read_dir(dir.0.join("images")).unwrap().count(), 0);
            // Re-copying still dedup-bumps without touching disk.
            assert_eq!(
                p.ingest(image(w, h, 1)).unwrap(),
                IngestOutcome::Bumped {
                    id: id.clone(),
                    kind: Kind::Image
                }
            );

            // Raising the cap and re-copying restores the full image.
            let mut cfg2 = PipelineConfig::with_defaults(dir.0.clone()).unwrap();
            cfg2.max_image_bytes = 8 * 1024 * 1024;
            let p2 = Pipeline::open(cfg2).unwrap();
            assert_eq!(
                p2.ingest(image(w, h, 1)).unwrap(),
                IngestOutcome::Bumped {
                    id: id.clone(),
                    kind: Kind::Image
                }
            );
            let clip = p2.store().get(&id).unwrap().unwrap();
            let full = clip.image_path.expect("full image restored under new cap");
            assert!(Path::new(&full).exists());
        }
    }
    #[test]
    fn property_review_and_retention_follow_changed_protections() {
        for scope in [ClearScope::LocalOnly, ClearScope::AllDevices] {
            for limit in [1, 2, 5, 50] {
                let dir = TempDir::new();
                let p = pipeline(&dir);
                let mut ids = Vec::new();
                for i in 0..12 {
                    let mut input = text(&format!("sample entry {i}"));
                    input.captured_at = 10;
                    ids.push(stored_id(p.ingest(input).unwrap()));
                }
                let preview = p.preview_clear(true, scope).unwrap();
                for (index, id) in ids.iter().enumerate() {
                    if index % 3 == 0 {
                        p.store().set_pinned(id, true).unwrap();
                    }
                }
                assert!(p.clear_confirmed(&preview).is_err());
                let head = p.store().journal_head().unwrap();
                let mut remaining = 8;
                while remaining > 0 {
                    let batch = p.retain_batch(11, limit, || true).unwrap();
                    assert_eq!(batch, remaining.min(limit as usize));
                    remaining -= batch;
                    assert_eq!(p.store().stats().unwrap().total, 4 + remaining as i64);
                    for id in ids.iter().step_by(3) {
                        assert!(p.store().get(id).unwrap().is_some());
                    }
                }
                assert_eq!(p.store().journal_head().unwrap(), head);
            }
        }
    }

    #[test]
    fn clear_rechecks_the_exact_selection_and_scope() {
        for scope in [ClearScope::LocalOnly, ClearScope::AllDevices] {
            let dir = TempDir::new();
            let p = pipeline(&dir);
            let empty = p.preview_clear(true, scope).unwrap();
            assert_eq!(empty.clearable, 0);
            let a = stored_id(p.ingest(text("alpha")).unwrap());
            let b = stored_id(p.ingest(text("beta")).unwrap());
            p.store().set_pinned(&b, true).unwrap();
            let c = stored_id(p.ingest(text("gamma")).unwrap());
            p.trash(&c).unwrap();
            stored_id(p.ingest(text("123456")).unwrap());
            let before = p.preview_clear(true, scope).unwrap();
            assert_eq!(
                (
                    before.clearable,
                    before.protected,
                    before.trashed,
                    before.syncable
                ),
                (2, 1, 1, 1)
            );
            p.store().set_pinned(&a, true).unwrap();
            p.store().set_pinned(&b, false).unwrap();
            assert!(
                p.clear_confirmed(&before).is_err(),
                "same count, different IDs"
            );
            let preview = p.preview_clear(true, scope).unwrap();
            let mut other = preview.clone();
            other.scope = if scope == ClearScope::AllDevices {
                ClearScope::LocalOnly
            } else {
                ClearScope::AllDevices
            };
            assert!(p.clear_confirmed(&other).is_err());
            stored_id(p.ingest(text("new arrival")).unwrap());
            assert!(p.clear_confirmed(&preview).is_err());
            assert_eq!(p.count_clearable(false).unwrap(), 4);
            let preview = p.preview_clear(true, scope).unwrap();
            let head = p.store().journal_head().unwrap();
            assert_eq!(p.clear_confirmed(&preview).unwrap(), 3);
            assert!(p.store().get(&a).unwrap().is_some());
            assert!(p.store().get(&b).unwrap().is_none());
            assert!(p.store().get_trashed(&c).unwrap().is_some());
            let events = p.store().journal_since(head, 10).unwrap();
            assert_eq!(
                events.len(),
                if scope == ClearScope::AllDevices {
                    2
                } else {
                    0
                }
            );
        }
    }

    #[test]
    fn clear_failure_rolls_back_files_rows_and_events() {
        let dir = TempDir::new();
        let p = pipeline(&dir);
        let id = stored_id(p.ingest(image(5, 5, 1)).unwrap());
        let img = p.store().get(&id).unwrap().unwrap().image_path.unwrap();
        stored_id(p.ingest(text("alpha")).unwrap());
        let pre = p.preview_clear(false, ClearScope::AllDevices).unwrap();
        let head = p.store().journal_head().unwrap();
        p.store()
            .conn()
            .execute_batch(
                "CREATE TRIGGER fail_clear AFTER DELETE ON clips WHEN old.kind='text'
             BEGIN SELECT RAISE(FAIL,'injected failure'); END;",
            )
            .unwrap();
        assert!(p.clear_confirmed(&pre).is_err());
        assert_eq!(p.store().journal_head().unwrap(), head);
        assert_eq!(p.count_clearable(false).unwrap(), 2);
        assert!(Path::new(&img).exists());
    }

    #[test]
    fn retention_is_bounded_quiet_and_rechecks_eligibility() {
        let dir = TempDir::new();
        let p = pipeline(&dir);
        let mut ids = vec![];
        for i in 0..8 {
            let mut raw = text(&format!("retention-test-{i}"));
            raw.captured_at = 10;
            ids.push(stored_id(p.ingest(raw).unwrap()));
        }
        p.store().set_pinned(&ids[0], true).unwrap();
        let col = p
            .create_collection(crate::CollectionFields {
                name: "Saved".into(),
                icon: None,
                color: None,
            })
            .unwrap();
        p.store().set_collection(&ids[1], Some(&col.id)).unwrap();
        p.ingest(text("retention-test-2")).unwrap();
        let head = p.store().journal_head().unwrap();
        assert_eq!(p.retain_batch(11, 3, || false).unwrap(), 0);
        assert_eq!(p.retain_batch(10, 3, || true).unwrap(), 0);
        assert_eq!(p.retain_batch(11, 3, || true).unwrap(), 3);
        assert_eq!(p.retain_batch(11, 3, || true).unwrap(), 2);
        let results = p
            .store()
            .list(&ListQuery {
                search: Some("retention-test".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(results.len(), 3);
        for id in &ids[..3] {
            assert!(results.iter().any(|s| s.id == *id));
        }
        assert_eq!(p.store().journal_head().unwrap(), head);
    }

    #[test]
    fn clear_history_preserves_trash_and_linked_originals() {
        for scope in [ClearScope::LocalOnly, ClearScope::AllDevices] {
            let dir = TempDir::new();
            let p = pipeline(&dir);
            let original = dir.0.join("original.png");
            fs::write(&original, b"synthetic").unwrap();
            let img = stored_id(p.ingest(image(8, 8, 1)).unwrap());
            p.link_image_file(&img, original.to_str().unwrap()).unwrap();
            let deleted = stored_id(p.ingest(image(8, 8, 2)).unwrap());
            p.trash(&deleted).unwrap();
            assert_eq!(p.clear_history(false, scope).unwrap(), 1);
            assert_eq!(p.clear_history(false, scope).unwrap(), 0);
            assert!(original.exists());
            let trashed = p.store().get_trashed(&deleted).unwrap().unwrap();
            assert!(Path::new(&trashed.image_path.unwrap()).exists());
            assert!(Path::new(&trashed.summary.thumb_path.unwrap()).exists());
        }
    }

    #[test]
    fn clear_history_keeps_pinned_and_removes_files() {
        for scope in [ClearScope::LocalOnly, ClearScope::AllDevices] {
            let dir = TempDir::new();
            let p = pipeline(&dir);
            let img = stored_id(p.ingest(image(40, 30, 1)).unwrap());
            let keep = stored_id(p.ingest(text("keep me")).unwrap());
            stored_id(p.ingest(text("drop me")).unwrap());
            stored_id(
                p.ingest(text("ghp_A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q7r8"))
                    .unwrap(),
            );
            p.store().set_pinned(&keep, true).unwrap();
            let clip = p.store().get(&img).unwrap().unwrap();
            let files = [
                clip.image_path.clone().unwrap(),
                clip.summary.thumb_path.clone().unwrap(),
            ];
            assert_eq!(p.count_clearable(true).unwrap(), 3);
            assert_eq!(p.count_clearable(false).unwrap(), 4);

            assert_eq!(p.clear_history(true, scope).unwrap(), 3);
            assert!(files.iter().all(|f| !Path::new(f).exists()));
            let left = p.store().list(&ListQuery::default()).unwrap();
            assert_eq!(left.len(), 1);
            assert_eq!(left[0].id, keep);
            assert_eq!(p.clear_history(true, scope).unwrap(), 0);

            assert_eq!(p.clear_history(false, scope).unwrap(), 1);
            assert!(p.store().list(&ListQuery::default()).unwrap().is_empty());
            assert_eq!(fs::read_dir(dir.0.join("images")).unwrap().count(), 0);
            assert_eq!(fs::read_dir(dir.0.join("thumbs")).unwrap().count(), 0);
        }
    }

    #[test]
    fn property_file_permutations_keep_legacy_privacy() {
        let dir = TempDir::new();
        let p = pipeline(&dir);
        let mut seen = std::collections::HashSet::new();
        for n in 2..=7 {
            let mut files: Vec<_> = (0..n).map(|i| format!("/home/example/{i}.txt")).collect();
            let legacy = hash_parts(b"files", &[files.join("\0").as_bytes()]);
            p.store().restrict_to_device(&legacy).unwrap();
            for _ in 0..n {
                files.rotate_left(1);
                let id = stored_id(
                    p.ingest(raw(RawContent::Files(files.clone()), None))
                        .unwrap(),
                );
                assert!(seen.insert(id.clone()));
                assert_eq!(p.store().get(&id).unwrap().unwrap().summary.files, files);
                assert!(
                    p.store()
                        .is_device_only(&p.store().content_hash(&id).unwrap().unwrap())
                        .unwrap()
                );
            }
        }
    }

    #[test]
    fn file_order_is_part_of_identity_and_inherits_legacy_privacy() {
        let dir = TempDir::new();
        let p = pipeline(&dir);
        let files = vec![
            r"C:\Users\me\report.docx".to_owned(),
            r"C:\Users\me\data.csv".to_owned(),
        ];
        let id = stored_id(
            p.ingest(raw(RawContent::Files(files.clone()), Some("explorer.exe")))
                .unwrap(),
        );
        let reversed: Vec<String> = files.iter().rev().cloned().collect();
        let mut canonical = files.clone();
        canonical.sort();
        p.store()
            .restrict_to_device(&hash_parts(b"files", &[canonical.join("\0").as_bytes()]))
            .unwrap();
        let second = stored_id(
            p.ingest(raw(RawContent::Files(reversed.clone()), None))
                .unwrap(),
        );
        assert_ne!(id, second);
        assert_eq!(
            p.store().get(&second).unwrap().unwrap().summary.files,
            reversed
        );
        assert!(
            p.store()
                .is_device_only(&p.store().content_hash(&second).unwrap().unwrap())
                .unwrap()
        );
        let clip = p.store().get(&id).unwrap().unwrap();
        assert_eq!(clip.summary.subkind.as_deref(), Some("files"));
        assert_eq!(clip.summary.files, files);
        assert_eq!(clip.summary.line_count, 2);
        let hits = p
            .store()
            .list(&ListQuery {
                search: Some("report.doc".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(hits.len(), 2);
    }

    #[test]
    fn same_bytes_different_types_do_not_collide() {
        let dir = TempDir::new();
        let p = pipeline(&dir);
        stored_id(p.ingest(text("/tmp/a")).unwrap());
        stored_id(
            p.ingest(raw(RawContent::Files(vec!["/tmp/a".into()]), None))
                .unwrap(),
        );
    }

    #[test]
    fn thumb_sizes() {
        assert_eq!(thumb_size(1920, 1080), (480, 270));
        assert_eq!(thumb_size(400, 1000), (128, 320));
        assert_eq!(thumb_size(100, 50), (100, 50));
        assert_eq!(thumb_size(10_000, 1), (480, 1));
    }

    #[test]
    fn wildcards() {
        assert!(wildcard_match("keeper*.exe", "keeperpasswordmanager.exe"));
        assert!(wildcard_match("keeper*.exe", "keeper.exe"));
        assert!(!wildcard_match("keeper*.exe", "keeper.exe.bak"));
        assert!(wildcard_match("*", ""));
        assert!(wildcard_match("a*b*c", "aXXbYYc"));
        assert!(!wildcard_match("a*b*c", "aXXbYY"));
        assert!(wildcard_match("1password.exe", "1password.exe"));
        assert!(!wildcard_match("1password.exe", "1password.exe2"));
    }

    #[test]
    fn preview_png_shrinks_and_keeps_aspect() {
        let big = RgbaImage::from_pixel(2000, 1000, image::Rgba([10, 20, 30, 255]));
        let png = encode_png(&big).unwrap();
        let out = preview_png(&png, 640).unwrap();
        let img = image::load_from_memory(&out).unwrap();
        assert_eq!((img.width(), img.height()), (640, 320));

        // Small images are not upscaled.
        let small = encode_png(&RgbaImage::new(100, 50)).unwrap();
        let img = image::load_from_memory(&preview_png(&small, 640).unwrap()).unwrap();
        assert_eq!((img.width(), img.height()), (100, 50));

        assert!(preview_png(b"not an image", 640).is_err());
    }
}
