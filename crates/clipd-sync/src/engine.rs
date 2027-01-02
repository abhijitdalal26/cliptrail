//! Logic shared by hub and client: local journal → events, remote events →
//! the clip store, image blobs. Synchronous (SQLite); async callers wrap
//! calls in `spawn_blocking`.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use clipd_core::{
    ClipWithHash, CollectionState, IngestOutcome, JournalOp, Kind, Pipeline, PipelineConfig,
    SyncedClip, SyncedImage, now_millis,
};
use image::{ImageFormat, imageops};
use serde::Serialize;

use crate::crypto::{SecretKey, SpaceKeys, aad, b64, unb64};
use crate::db::{Role, SpaceState, SyncDb};
use crate::envelope::{
    ClipAdded, CollectionEvent, Envelope, Event, ImageRef, RelayConfig, SpaceConfig, blob_aad,
    file_aad,
};
use crate::keystore::{KeyStore, MASTER_KEY};

/// Thumbnails up to this size travel inline in `ClipAdded`.
pub const INLINE_THUMB_MAX: usize = 256 * 1024;
/// How many recent clips a new space / newly paired device shares.
pub const BACKFILL_LIMIT: u32 = 1000;
/// Journal entries turned into events per pass.
pub const JOURNAL_BATCH: u32 = 200;

pub const SYNC_DB_FILE: &str = "sync.db";
/// Hub: sealed blobs uploaded before their event arrived.
pub const BLOB_DIR: &str = "sync-blobs";

/// What sync tells its embedder (UI, CLI). Never carries clip content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SyncNotice {
    /// Clips arrived from (or were changed by) other devices.
    ClipsChanged { count: usize },
    /// Connection / device list changed.
    StatusChanged,
    /// Hub: a device just paired.
    Paired {
        device_id: String,
        name: String,
        platform: String,
        check_code: String,
    },
    /// An event was applied (metadata only).
    Event {
        seq: i64,
        kind: String,
        device_id: String,
        event_id: String,
        applied: bool,
    },
}

/// A local change ready to seal.
#[derive(Debug, Clone)]
pub struct LocalEvent {
    pub event: Event,
    /// (blob_id, content hash) when the event references a full image.
    pub blob: Option<(String, Vec<u8>)>,
}

#[derive(Debug, Clone, Default)]
pub struct Applied {
    pub changed: bool,
    /// Full image still needed: (blob_id, content hash).
    pub blob: Option<(String, Vec<u8>)>,
}

/// At most one background transfer and one interactive transfer per engine,
/// across LAN and all relays. Stripes coalesce requests for the same blob
/// without retaining an unbounded map of previously requested hashes.
#[derive(Default)]
pub(crate) struct Downloads {
    stripes: [tokio::sync::Mutex<()>; 32],
    pub background: tokio::sync::Mutex<()>,
    pub interactive: tokio::sync::Mutex<()>,
    pub wake: tokio::sync::Notify,
}

impl Downloads {
    pub async fn claim(&self, hash: &[u8]) -> tokio::sync::MutexGuard<'_, ()> {
        self.stripes[usize::from(hash.first().copied().unwrap_or_default()) % self.stripes.len()]
            .lock()
            .await
    }
}

/// Enforce the response limit even for chunked downloads with no length.
pub(crate) async fn image_body(mut response: reqwest::Response) -> Result<Vec<u8>> {
    const LIMIT: usize = clipd_core::synced::MAX_SYNCED_IMAGE_BYTES + 1024;
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        anyhow::ensure!(
            chunk.len() <= LIMIT - data.len(),
            "image exceeds transfer limit"
        );
        data.extend_from_slice(&chunk);
    }
    Ok(data)
}

pub struct Engine {
    /// Serializes local publication, enrollment snapshots and incoming
    /// merges that span both the journal and the sealed log.
    pub(crate) transition: std::sync::Mutex<()>,
    pub(crate) downloads: Downloads,
    policy_store: Arc<clipd_core::Store>,
    policy_cursor: std::sync::Mutex<i64>,
    pub pipeline: Pipeline,
    pub db: SyncDb,
    pub keys: SpaceKeys,
    pub space: SpaceState,
    pub data_dir: PathBuf,
}

pub fn sync_db_path(data_dir: &Path) -> PathBuf {
    data_dir.join(SYNC_DB_FILE)
}

pub fn open_db(data_dir: &Path) -> Result<SyncDb> {
    std::fs::create_dir_all(data_dir).context("create data dir")?;
    SyncDb::open(&sync_db_path(data_dir))
}

pub fn open_pipeline(data_dir: &Path) -> Result<Pipeline> {
    let mut cfg = PipelineConfig::with_defaults(data_dir.to_path_buf())?;
    // The desktop app stores its image cap in settings.json (same data
    // dir): synced images must respect the same limit as local copies.
    if let Ok(raw) = std::fs::read(data_dir.join("settings.json"))
        && let Ok(v) = serde_json::from_slice::<serde_json::Value>(&raw)
        && let Some(mb) = v.get("max_image_mb").and_then(|v| v.as_u64())
    {
        cfg.max_image_bytes = if mb == 0 {
            usize::MAX
        } else {
            mb as usize * 1024 * 1024
        };
    }
    Pipeline::open(cfg)
}

impl Engine {
    /// Open the engine for a configured data dir. Errors when sync isn't
    /// set up or the key is missing from the key store.
    pub fn open(data_dir: &Path, keystore: &dyn KeyStore) -> Result<Engine> {
        let db = open_db(data_dir)?;
        let space = db
            .space()?
            .context("sync is not set up for this data dir")?;
        let master = crate::lock::ks_get(keystore, MASTER_KEY)?
            .context("the sync key is missing from the key store; reset sync and pair again")?;
        let master = SecretKey::from_slice(&master).context("sync key is corrupt")?;
        let pipeline = open_pipeline(data_dir)?;
        if pipeline.config().device_id != space.device_id {
            bail!("this data dir's device id changed; reset sync and pair again");
        }
        if !crate::manual_space(&space.space_id) {
            pipeline
                .store()
                .set_sync_cursor(Some(db.get_i64("journal_cursor")?))?;
        }
        // Explicit-send hubs use a separate history. Restrictions still
        // belong to the desktop which originated the selected sends.
        let policy_store = if space.role == Role::Hub && crate::manual_space(&space.space_id) {
            let root = data_dir
                .parent()
                .and_then(Path::parent)
                .context("missing source history")?;
            anyhow::ensure!(
                data_dir.parent() == Some(root.join("manual").as_path()),
                "invalid selected-send directory"
            );
            Arc::new(clipd_core::Store::open(
                &root.join(clipd_core::pipeline::DB_FILE),
            )?)
        } else {
            pipeline.store().clone()
        };
        let engine = Engine {
            policy_store,
            policy_cursor: std::sync::Mutex::new(0),
            transition: std::sync::Mutex::new(()),
            downloads: Downloads::default(),
            pipeline,
            db,
            keys: SpaceKeys::new(master),
            space,
            data_dir: data_dir.to_path_buf(),
        };
        if engine.role() == Role::Hub {
            while let Some(env) = engine.db.next_incoming()? {
                let event = env.open(&engine.keys, &engine.space.space_id)?;
                engine.publish_incoming(&env, &event)?;
            }
        }
        engine.resume_seed()?;
        Ok(engine)
    }

    /// The pending ciphertext owns retries across process death. Apply history
    /// first and retire the pending row only in the same commit as publication.
    pub(crate) fn publish_incoming(&self, env: &Envelope, event: &Event) -> Result<(i64, Applied)> {
        let applied = self.apply_event(event, &env.device_id)?;
        let (seq, _) = self.db.append_revision(
            env,
            &self.keys.hash_tag(&event.hash()?),
            event.kind_name(),
            Some(event.revision()),
            now_millis(),
        )?;
        Ok((seq, applied))
    }

    /// Refresh the indexed exclusion set before serving a page, even to
    /// already paired peers. A failed policy read stops that transfer.
    pub(crate) fn shared_page(
        &self,
        device: Option<&str>,
        since: i64,
        limit: u32,
    ) -> Result<Vec<crate::envelope::SeqEnvelope>> {
        let mut cursor = self.policy_cursor.lock().unwrap_or_else(|e| e.into_inner());
        let restricted = self.policy_store.device_only_hashes_after(*cursor)?;
        if let Some((last, _)) = restricted.last() {
            self.db
                .block_tags(restricted.iter().map(|(_, h)| self.keys.hash_tag(h)))?;
            *cursor = *last;
        }
        drop(cursor);
        let mut start = since;
        loop {
            let page = self.db.envelopes_for(device, start, limit)?;
            if page.is_empty() {
                return Ok(page);
            }
            let mut ready = Vec::new();
            for mut item in page {
                start = item.seq;
                if item
                    .env
                    .prepare_transfer(&self.keys, &self.space.space_id)?
                    .is_some()
                {
                    ready.push(item);
                }
            }
            if !ready.is_empty() {
                return Ok(ready);
            }
        }
    }

    /// Re-check queued ciphertext, including rows from versions without
    /// device-only capture. Remove blocked rows before uploading any blob.
    pub(crate) fn shareable_outbox(&self, limit: u32) -> Result<Vec<crate::db::OutboxRow>> {
        loop {
            let rows = self.db.outbox(limit)?;
            if rows.is_empty() {
                return Ok(rows);
            }
            let mut kept = Vec::new();
            let mut blocked = Vec::new();
            for mut row in rows {
                match row.env.prepare_transfer(&self.keys, &self.space.space_id)? {
                    Some(hash) if !self.policy_store.is_device_only(&hash)? => kept.push(row),
                    _ => blocked.push(row.env.event_id),
                }
            }
            if !blocked.is_empty() {
                self.db.remove_outbox(&blocked)?;
            }
            if !kept.is_empty() {
                return Ok(kept);
            }
        }
    }

    pub fn device_id(&self) -> &str {
        &self.space.device_id
    }

    pub fn role(&self) -> Role {
        self.space.role
    }

    pub fn seal(&self, event: &Event) -> Result<Envelope> {
        Ok(Envelope::seal(
            &self.keys,
            &self.space.space_id,
            &self.space.device_id,
            now_millis(),
            event,
        )?)
    }

    /// `ClipAdded` for a stored clip (None for masked clips).
    fn clip_event(&self, c: &ClipWithHash) -> Option<LocalEvent> {
        let s = &c.clip.summary;
        if s.masked
            || s.kind == Kind::Sensitive
            || c.clip
                .text
                .as_deref()
                .is_some_and(|text| clipd_core::classify_text(text).kind == Kind::Sensitive)
        {
            return None;
        }
        let files = if s.kind == Kind::File {
            if s.files.is_empty() {
                return None;
            }
            clipd_core::synced::shared_file_names(&s.files)
        } else {
            Vec::new()
        };
        let hash = b64(&c.content_hash);
        let mut blob = None;
        let image = (s.kind == Kind::Image).then(|| {
            // A thumbnail-only clip (over the local cap) has no full image
            // to fetch: advertise an empty blob_id instead of pointing
            // receivers at a blob that can never exist.
            let has_full = c
                .clip
                .image_path
                .as_deref()
                .and_then(|p| std::fs::metadata(p).ok())
                .is_some_and(|m| {
                    m.is_file()
                        && (1..=clipd_core::synced::MAX_SYNCED_IMAGE_BYTES as u64)
                            .contains(&m.len())
                });
            let blob_id = self.keys.blob_id(&c.content_hash);
            if has_full {
                blob = Some((blob_id.clone(), c.content_hash.clone()));
            }
            let thumb = s
                .thumb_path
                .as_deref()
                .and_then(|p| clipd_core::read_image(p).ok())
                .and_then(|b| {
                    if b.len() <= INLINE_THUMB_MAX {
                        Some(b)
                    } else {
                        shrink_thumb(&b)
                    }
                })
                .map(|b| b64(&b));
            ImageRef {
                blob_id: if has_full { blob_id } else { String::new() },
                w: s.width.unwrap_or(0).max(0) as u32,
                h: s.height.unwrap_or(0).max(0) as u32,
                thumb,
            }
        });
        Some(LocalEvent {
            event: Event::ClipAdded(Box::new(ClipAdded {
                hash,
                kind: s.kind,
                subkind: s.subkind.clone(),
                text: match s.kind {
                    Kind::Image => None,
                    Kind::File => Some(files.join("\n")),
                    _ => c.clip.text.clone(),
                },
                html: None,
                files,
                source_app: s.source_app.clone(),
                origin: s.device_id.clone(),
                created_at: s.created_at,
                last_seen_at: s.last_seen_at,
                copy_count: s.copy_count,
                image,
            })),
            blob,
        })
    }

    /// New local changes since the journal cursor, plus the cursor to
    /// store once they are safely sealed and queued.
    pub fn collect_local(&self) -> Result<(Vec<LocalEvent>, i64)> {
        let cursor = self.db.get_i64("journal_cursor")?;
        if crate::manual_space(&self.space.space_id) {
            return Ok((Vec::new(), cursor));
        }
        let entries = self.pipeline.store().journal_since(cursor, JOURNAL_BATCH)?;
        let mut new_cursor = cursor;
        let mut out = Vec::new();
        let mut bytes = 0;
        for e in entries {
            if bytes >= crate::envelope::PAGE_BYTES {
                break;
            }
            new_cursor = e.seq;
            if self.policy_store.is_device_only(&e.content_hash)? {
                continue;
            }
            match e.op {
                JournalOp::Upsert => {
                    if let Some(c) = self.pipeline.store().get_by_hash(&e.content_hash)?
                        && let Some(ev) = self.clip_event(&c)
                    {
                        if let Some((blob_id, hash)) = &ev.blob {
                            self.db.put_blob_index(blob_id, hash)?;
                        }
                        bytes += serde_json::to_vec(&ev.event)?.len();
                        out.push(ev);
                    }
                }
                JournalOp::Pin => {
                    if let Some(c) = self.pipeline.store().get_by_hash(&e.content_hash)? {
                        let s = &c.clip.summary;
                        let collection = s.collection_id.clone().unwrap_or_default();
                        self.db.set_state_clock(
                            &e.content_hash,
                            e.at,
                            self.device_id(),
                            s.pinned,
                            Some(&collection),
                        )?;
                        out.push(LocalEvent {
                            event: Event::ClipUpdated {
                                hash: b64(&e.content_hash),
                                pinned: s.pinned,
                                at: e.at,
                                collection: Some(collection),
                            },
                            blob: None,
                        });
                    }
                }
                JournalOp::Collection => {
                    if let Some(st) = self.pipeline.store().collection_state(&e.clip_id)? {
                        out.push(collection_event(st));
                    }
                }
                JournalOp::Delete => {
                    self.db.set_deleted_clock(&e.content_hash, e.at)?;
                    out.push(LocalEvent {
                        event: Event::ClipDeleted {
                            hash: b64(&e.content_hash),
                            at: e.at,
                        },
                        blob: None,
                    });
                }
            }
        }
        Ok((out, new_cursor))
    }

    pub fn commit_cursor(&self, cursor: i64) -> Result<()> {
        if crate::manual_space(&self.space.space_id) || self.db.get_i64("journal_cursor")? == cursor
        {
            return Ok(());
        }
        // Advance the pruning floor *after* the durable sync checkpoint.
        // A crash in between leaves extra rows, never lost changes.
        self.db.set_i64("journal_cursor", cursor)?;
        self.pipeline.store().set_sync_cursor(Some(cursor))
    }

    /// Snapshot only hashes before making a new space visible. Journal edits
    /// from the recorded boundary remain queued, including edits during seed.
    pub(crate) fn stage_seed(db: &SyncDb, pipeline: &Pipeline) -> Result<()> {
        let hashes = pipeline.store().live_sync_hashes(Some(BACKFILL_LIMIT))?;
        db.set("seed_hashes", &serde_json::to_string(&hashes)?)?;
        db.set_i64("seed_progress", 0)?;
        db.set_i64("seed_count", 0)?;
        Ok(())
    }

    fn resume_seed(&self) -> Result<()> {
        let Some(snapshot) = self.db.get("seed_hashes")?.filter(|s| !s.is_empty()) else {
            return Ok(());
        };
        let hashes: Vec<Vec<u8>> = serde_json::from_str(&snapshot)?;
        let progress = self.db.get_i64("seed_progress")? as usize;
        if progress == 0 {
            for state in self.pipeline.store().collection_states()? {
                self.publish_seed(&collection_event(state))?;
            }
        }
        let mut count = self.db.get_i64("seed_count")?;
        for (i, hash) in hashes.iter().rev().enumerate().skip(progress) {
            // Re-read each live row, so clearing during an interrupted seed
            // cannot pull its content from the checkpoint on restart.
            if let Some(c) = self.pipeline.store().get_by_hash(hash)?
                && let Some(ev) = self.clip_event(&c)
            {
                if let Some((blob_id, h)) = &ev.blob {
                    self.db.put_blob_index(blob_id, h)?;
                }
                if self.publish_seed(&ev)? {
                    count += 1;
                    let summary = &c.clip.summary;
                    if summary.pinned || summary.collection_id.is_some() {
                        self.publish_seed(&LocalEvent {
                            event: Event::ClipUpdated {
                                hash: b64(hash),
                                pinned: summary.pinned,
                                at: summary.last_seen_at,
                                collection: Some(summary.collection_id.clone().unwrap_or_default()),
                            },
                            blob: None,
                        })?;
                    }
                }
            }
            self.db.finish_seed_row(i as i64 + 1, count)?;
        }
        self.db.set("seed_hashes", "")
    }

    fn publish_seed(&self, ev: &LocalEvent) -> Result<bool> {
        match self.role() {
            Role::Hub => Ok(crate::hub_append(self, ev)?.is_some()),
            Role::Client => crate::client_enqueue(self, ev),
        }
    }

    /// Decrypt and apply an envelope from another device. Own envelopes
    /// (echoes) are skipped. Returns the event kind for logging.
    pub fn apply_envelope(&self, env: &Envelope) -> Result<(&'static str, Applied)> {
        if env.device_id == self.space.device_id {
            return Ok(("own", Applied::default()));
        }
        let event = env.open(&self.keys, &self.space.space_id)?;
        let kind = event.kind_name();
        let applied = self.apply_event(&event, &env.device_id)?;
        Ok((kind, applied))
    }

    pub fn apply_event(&self, event: &Event, from_device: &str) -> Result<Applied> {
        if crate::manual_space(&self.space.space_id) {
            anyhow::ensure!(
                from_device == self.space.hub_device_id
                    && matches!(event, Event::ClipAdded(c)
                if matches!(c.kind, Kind::Text | Kind::Link)
                && c.text.as_ref().is_some_and(|text| !text.is_empty() && text.len() <= crate::MAX_MANUAL_TEXT_BYTES)
                && c.image.is_none() && c.files.is_empty() && c.html.is_none()),
                crate::envelope::EnvelopeError::Shape("manual space event")
            );
        }
        let hash = event.hash()?;
        if self.policy_store.is_device_only(&hash)? {
            return Ok(Applied::default());
        }
        let clock = self.db.clock(&hash)?;
        match event {
            Event::ClipAdded(c) => {
                if clock.deleted_at.is_some_and(|d| d >= c.last_seen_at) {
                    // Deleted after this copy: stale add.
                    return Ok(Applied::default());
                }
                if crate::manual_space(&self.space.space_id)
                    && self.pipeline.store().inbox_mode(None)?
                {
                    let text = c.text.as_deref().context("Missing selected text")?;
                    anyhow::ensure!(
                        clipd_core::pipeline::text_hash(text) == hash,
                        "Selection identity mismatch"
                    );
                    let changed = self.pipeline.store().receive_inbox(text, c.last_seen_at)?;
                    return Ok(Applied {
                        changed,
                        blob: None,
                    });
                }
                let image = c.image.as_ref().map(|i| SyncedImage {
                    width: i.w,
                    height: i.h,
                    thumb_png: i.thumb.as_deref().and_then(|t| unb64(t).ok()),
                });
                let mut origin = if c.origin.is_empty() {
                    from_device.to_owned()
                } else {
                    c.origin.clone()
                };
                // Only this device can say a clip was copied here. The hub
                // serves files of its own file clips to paired devices, so a
                // device that could claim this origin for paths it chose
                // could read any file on this computer. Allow it only for a
                // clip this device already holds as its own (an echo: its
                // paths came from here and a merge never changes them).
                if origin == self.space.device_id && from_device != self.space.device_id {
                    let ours = self
                        .pipeline
                        .store()
                        .get_by_hash(&hash)?
                        .is_some_and(|h| h.clip.summary.device_id == self.space.device_id);
                    if !ours {
                        origin = from_device.to_owned();
                    }
                }
                let outcome = self.pipeline.ingest_synced(SyncedClip {
                    content_hash: hash.clone(),
                    kind: c.kind,
                    subkind: c.subkind.clone(),
                    text: c.text.clone(),
                    html: None,
                    files: c.files.clone(),
                    source_app: c.source_app.clone(),
                    device_id: origin,
                    created_at: c.created_at,
                    last_seen_at: c.last_seen_at,
                    copy_count: c.copy_count,
                    image,
                })?;
                let id = match outcome {
                    IngestOutcome::Stored { id, .. } | IngestOutcome::Bumped { id, .. } => id,
                    IngestOutcome::Skipped { reason } => {
                        tracing::debug!(%reason, "synced clip skipped");
                        return Ok(Applied::default());
                    }
                };
                // Its pin / collection may have arrived before the clip did.
                self.apply_state(&hash, clock.pinned, clock.collection.as_deref())?;
                let mut blob = None;
                // Empty blob_id = sender kept the image thumbnail-only;
                // nothing to fetch.
                if let Some(img) = &c.image
                    && !img.blob_id.is_empty()
                {
                    self.db.put_blob_index(&img.blob_id, &hash)?;
                    let has_full = self
                        .pipeline
                        .store()
                        .get(&id)?
                        .is_some_and(|clip| clip.image_path.is_some());
                    if !has_full {
                        self.db.add_pending_blob(&img.blob_id, &hash)?;
                        blob = Some((img.blob_id.clone(), hash));
                    }
                }
                Ok(Applied {
                    changed: true,
                    blob,
                })
            }
            Event::ClipUpdated {
                pinned,
                at,
                collection,
                ..
            } => {
                let newer = match (clock.pin_at, clock.pin_dev.as_deref()) {
                    (None, _) => true,
                    (Some(p), dev) => *at > p || (*at == p && Some(from_device) > dev),
                };
                if !newer {
                    return Ok(Applied::default());
                }
                // The clip write is idempotent. Advance the conflict clock last,
                // so a failed write or interrupted commit can be replayed.
                let changed = self.apply_state(&hash, Some(*pinned), collection.as_deref())?;
                self.db
                    .set_state_clock(&hash, *at, from_device, *pinned, collection.as_deref())?;
                Ok(Applied {
                    changed,
                    blob: None,
                })
            }
            Event::CollectionUpdated(c) => {
                let changed = self
                    .pipeline
                    .store()
                    .apply_collection_synced(&CollectionState {
                        id: c.id.clone(),
                        name: c.name.clone(),
                        icon: c.icon.clone(),
                        color: c.color.clone(),
                        position: c.position,
                        created_at: c.created_at,
                        updated_at: c.at,
                        updated_dev: from_device.to_owned(),
                        deleted: c.deleted,
                    })?;
                Ok(Applied {
                    changed,
                    blob: None,
                })
            }
            Event::ClipDeleted { at, .. } => {
                self.db.set_deleted_clock(&hash, *at)?;
                let changed = self.pipeline.delete_synced(&hash, *at)?.is_some();
                Ok(Applied {
                    changed,
                    blob: None,
                })
            }
            Event::SpaceConfig(c) => self.apply_space_config(c),
        }
    }

    /// Set a clip's pinned flag and collection from sync (None = leave
    /// as is; collection "" = none). True when a clip had this hash.
    fn apply_state(
        &self,
        hash: &[u8],
        pinned: Option<bool>,
        collection: Option<&str>,
    ) -> Result<bool> {
        let store = self.pipeline.store();
        let mut found = false;
        if let Some(p) = pinned {
            found |= store.set_pinned_synced(hash, p)?.is_some();
        }
        if let Some(c) = collection {
            let c = Some(c).filter(|c| !c.is_empty());
            found |= store.set_collection_synced(hash, c)?.is_some();
        }
        Ok(found)
    }

    /// A newer space config replaces the local relay list (cursors of
    /// relays that stay are kept). Older/equal configs are ignored.
    pub fn apply_space_config(&self, c: &SpaceConfig) -> Result<Applied> {
        if c.at <= self.db.get_i64("space_config_at")? {
            return Ok(Applied::default());
        }
        let mut keep = Vec::new();
        for r in &c.relays {
            let Ok(url) = crate::relay::normalize_url(&r.url) else {
                tracing::warn!("space config names an invalid relay URL; skipped");
                continue;
            };
            let Some(seed) = unb64(&r.enroll_key).ok().filter(|s| s.len() == 32) else {
                tracing::warn!("space config has a malformed relay key; skipped");
                continue;
            };
            self.db
                .upsert_relay(&url, &self.seal_enroll(&url, &seed)?, r.added_at, false)?;
            keep.push(url);
        }
        for row in self.db.relays()? {
            if !keep.contains(&row.url) {
                self.db.remove_relay(&row.url)?;
            }
        }
        self.db.set_i64("space_config_at", c.at)?;
        self.db.set("space_config_dirty", "0")?;
        tracing::info!(relays = keep.len(), "space config updated");
        Ok(Applied::default())
    }

    /// Seal a relay enroll seed for `sync.db`.
    pub fn seal_enroll(&self, url: &str, seed: &[u8]) -> Result<Vec<u8>> {
        Ok(self.keys.wrap.seal_packed(&enroll_aad(url), seed)?)
    }

    pub fn open_enroll(&self, url: &str, sealed: &[u8]) -> Result<Vec<u8>> {
        self.keys
            .wrap
            .open_packed(&enroll_aad(url), sealed)
            .context("relay enroll key unreadable")
    }

    /// A `SpaceConfig` event with the current local relay list, stamped
    /// newer than any config seen so far.
    pub fn local_space_config(&self) -> Result<LocalEvent> {
        let at = now_millis().max(self.db.get_i64("space_config_at")? + 1);
        let mut relays = Vec::new();
        for r in self.db.relays()? {
            let seed = self.open_enroll(&r.url, &r.enroll_sealed)?;
            relays.push(RelayConfig {
                url: r.url,
                enroll_key: b64(&seed),
                added_at: r.added_at,
            });
        }
        self.db.set_i64("space_config_at", at)?;
        Ok(LocalEvent {
            event: Event::SpaceConfig(SpaceConfig { at, relays }),
            blob: None,
        })
    }

    /// Recheck after waiting for a simultaneous visible/background download.
    pub(crate) async fn already_attached(self: &Arc<Self>, hash: &[u8]) -> Result<bool> {
        let engine = self.clone();
        let hash = hash.to_vec();
        tokio::task::spawn_blocking(move || {
            engine
                .pipeline
                .store()
                .get_by_hash(&hash)
                .map(|row| row.is_some_and(|c| c.clip.image_path.is_some()))
        })
        .await?
    }

    /// Seal the full image of the clip with this hash for upload/serving.
    pub fn seal_blob(&self, blob_id: &str, hash: &[u8]) -> Result<Option<Vec<u8>>> {
        let Some(c) = self.pipeline.store().get_by_hash(hash)? else {
            return Ok(None);
        };
        let Some(path) = c.clip.image_path else {
            return Ok(None);
        };
        if !std::fs::metadata(&path)
            .is_ok_and(|m| m.len() <= clipd_core::synced::MAX_SYNCED_IMAGE_BYTES as u64)
        {
            return Ok(None);
        }
        let png = clipd_core::read_image(&path).context("read image file")?;
        Ok(Some(self.keys.blobs.seal_packed(
            &blob_aad(&self.space.space_id, blob_id),
            &png,
        )?))
    }

    /// Open a sealed blob and attach it to its clip. Ok(false) when the
    /// clip isn't (or no longer) here.
    pub fn attach_blob(&self, blob_id: &str, hash: &[u8], sealed: &[u8]) -> Result<bool> {
        let png = self
            .keys
            .blobs
            .open_packed(&blob_aad(&self.space.space_id, blob_id), sealed)
            .context("image blob does not decrypt")?;
        let Some(id) = self.pipeline.store().id_for_hash(hash)? else {
            return Ok(false);
        };
        self.pipeline.attach_synced_image(&id, &png)?;
        Ok(true)
    }

    /// Check a sealed blob decrypts under the space key (hub uploads).
    pub fn verify_blob(&self, blob_id: &str, sealed: &[u8]) -> bool {
        self.keys
            .blobs
            .open_packed(&blob_aad(&self.space.space_id, blob_id), sealed)
            .is_ok()
    }

    pub fn blob_dir(&self) -> PathBuf {
        self.data_dir.join(BLOB_DIR)
    }

    /// Hub: file `index` of a copied-files clip, sealed for a paired device.
    /// Only files listed in a clip of this history are ever read, and the
    /// file stays where it is: phones fetch copied files on demand instead
    /// of syncing them. `preview`: a small PNG instead of the file itself
    /// (images only). Err(FileFetchError) says why there is nothing to send.
    pub fn seal_file(&self, blob_id: &str, index: usize, preview: bool) -> Result<Vec<u8>> {
        let hash = self
            .file_clip_hash(blob_id)?
            .ok_or(FileFetchError::NoClip)?;
        if self.policy_store.is_device_only(&hash)? {
            return Err(FileFetchError::NoClip.into());
        }
        let clip = self
            .pipeline
            .store()
            .get_by_hash(&hash)?
            .filter(|c| {
                let s = &c.clip.summary;
                !s.masked && s.kind == Kind::File && s.device_id == self.space.device_id
            })
            .ok_or(FileFetchError::NoClip)?;
        let path = clip
            .clip
            .summary
            .files
            .get(index)
            .cloned()
            .ok_or(FileFetchError::NoClip)?;
        let meta = std::fs::metadata(&path).map_err(|_| FileFetchError::Missing)?;
        if !meta.is_file() {
            return Err(FileFetchError::Missing.into());
        }
        if meta.len() > MAX_FILE_FETCH_BYTES {
            return Err(FileFetchError::TooBig.into());
        }
        use std::io::Read;
        let mut bytes = Vec::new();
        std::fs::File::open(&path)
            .and_then(|file| file.take(MAX_FILE_FETCH_BYTES + 1).read_to_end(&mut bytes))
            .map_err(|_| FileFetchError::Missing)?;
        if bytes.len() as u64 > MAX_FILE_FETCH_BYTES {
            return Err(FileFetchError::TooBig.into());
        }
        if !self
            .pipeline
            .store()
            .file_matches_capture(&clip.clip.summary.id, &path, &bytes)?
        {
            return Err(FileFetchError::Changed.into());
        }
        let bytes = if preview {
            clipd_core::preview_png(&bytes, FILE_PREVIEW_SIDE)
                .map_err(|_| FileFetchError::NotAnImage)?
        } else {
            bytes
        };
        Ok(self.keys.blobs.seal_packed(
            &file_aad(&self.space.space_id, blob_id, index, preview),
            &bytes,
        )?)
    }

    /// Client: open what `seal_file` sent.
    pub fn open_file(
        &self,
        blob_id: &str,
        index: usize,
        preview: bool,
        sealed: &[u8],
    ) -> Result<Vec<u8>> {
        self.keys
            .blobs
            .open_packed(
                &file_aad(&self.space.space_id, blob_id, index, preview),
                sealed,
            )
            .context("file does not decrypt")
    }

    /// The copied-files clip a device asked for. Blob ids are opaque, so
    /// look through the file clips copied on this computer for the one that matches.
    fn file_clip_hash(&self, blob_id: &str) -> Result<Option<Vec<u8>>> {
        // One projection over local hashes, with no UI page cap. Recheck
        // the winning row after lookup in case it changed meanwhile.
        Ok(self
            .pipeline
            .store()
            .local_file_hashes(self.device_id())?
            .into_iter()
            .find(|hash| self.keys.blob_id(hash) == blob_id))
    }
}

/// Largest copied file a paired device can fetch.
pub const MAX_FILE_FETCH_BYTES: u64 = 64 * 1024 * 1024;
/// Longer side of a copied image's preview, in pixels.
pub const FILE_PREVIEW_SIDE: u32 = 640;

/// Why the hub has no file to send (shown to the user on the phone).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileFetchError {
    /// No copied-files clip here matches (or it has no file at that index).
    NoClip,
    /// The file was moved or deleted on the computer.
    Missing,
    Changed,
    TooBig,
    /// A preview was asked for a file that isn't a readable image.
    NotAnImage,
}

impl std::fmt::Display for FileFetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            FileFetchError::NoClip => "that clip isn't on the computer",
            FileFetchError::Missing => "the file was moved or deleted on the computer",
            FileFetchError::Changed => {
                "file changed or has no saved version. Copy it again on the computer"
            }
            FileFetchError::TooBig => "the file is too big to fetch (64 MB max)",
            FileFetchError::NotAnImage => "the file isn't an image",
        })
    }
}

impl std::error::Error for FileFetchError {}

pub type SharedEngine = Arc<Engine>;

/// Resolves once `rx` reads true (or its sender is gone). Returns `()` so
/// it can sit in a `select!` of a `Send` future.
pub(crate) async fn stopped(rx: &mut tokio::sync::watch::Receiver<bool>) {
    let _ = rx.wait_for(|s| *s).await;
}

fn enroll_aad(url: &str) -> Vec<u8> {
    aad(&[b"cliptrail-relay-enroll-v1", url.as_bytes()])
}

/// Valid opaque blob id (22 base64url chars).
pub fn valid_blob_id(id: &str) -> bool {
    id.len() == 22
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Re-encode a thumbnail PNG small enough to travel inline. Progressively
/// downscales until it fits; None when it can't be decoded or shrunk.
fn shrink_thumb(png: &[u8]) -> Option<Vec<u8>> {
    let img = image::load_from_memory_with_format(png, ImageFormat::Png)
        .ok()?
        .to_rgba8();
    for side in [240u32, 120] {
        let (w, h) = img.dimensions();
        if w.max(h) <= side {
            continue;
        }
        let scale = f64::from(side) / f64::from(w.max(h));
        let tw = ((w as f64 * scale).round() as u32).max(1);
        let th = ((h as f64 * scale).round() as u32).max(1);
        let small = imageops::thumbnail(&img, tw, th);
        let mut buf = Vec::new();
        small
            .write_to(&mut Cursor::new(&mut buf), ImageFormat::Png)
            .ok()?;
        if buf.len() <= INLINE_THUMB_MAX {
            return Some(buf);
        }
    }
    None
}

fn collection_event(st: CollectionState) -> LocalEvent {
    LocalEvent {
        event: Event::CollectionUpdated(CollectionEvent {
            id: st.id,
            name: st.name,
            icon: st.icon,
            color: st.color,
            position: st.position,
            created_at: st.created_at,
            at: st.updated_at,
            deleted: st.deleted,
        }),
        blob: None,
    }
}

#[cfg(test)]
mod recovery_tests {
    #[test]
    fn property_blob_advertisement_tracks_available_images() -> Result<()> {
        use clipd_core::{IngestOutcome, RawClip, RawContent};
        let dir = std::env::temp_dir().join(format!("ct-blob-{}", ulid::Ulid::generate()));
        let ks = MemoryKeyStore::default();
        crate::init_hub(&dir, &ks, "Hub")?;
        let e = Engine::open(&dir, &ks)?;
        let IngestOutcome::Stored { id, .. } = e.pipeline.ingest(RawClip {
            content: RawContent::Image {
                width: 10,
                height: 10,
                rgba: vec![255; 400],
            },
            source_app: None,
            source_url: None,
            captured_at: now_millis(),
        })?
        else {
            panic!()
        };
        let store = e.pipeline.store();
        let mut row = store
            .get_by_hash(&store.content_hash(&id)?.unwrap())?
            .unwrap();
        let full = row.clip.image_path.take().unwrap();
        let empty = dir.join("empty");
        std::fs::write(&empty, [])?;
        for (path, present) in [
            (None, false),
            (
                Some(dir.join("missing").to_string_lossy().into_owned()),
                false,
            ),
            (Some(dir.to_string_lossy().into_owned()), false),
            (Some(empty.to_string_lossy().into_owned()), false),
            (Some(full), true),
        ] {
            row.clip.image_path = path;
            let local = e.clip_event(&row).unwrap();
            let Event::ClipAdded(add) = local.event else {
                panic!()
            };
            let img = add.image.unwrap();
            assert_eq!(local.blob.is_some(), present);
            assert_eq!(!img.blob_id.is_empty(), present);
            assert!(img.thumb.is_some());
        }
        drop(e);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn property_thumbnail_budget_and_blob_names() {
        for size in 0..=50 {
            assert_eq!(super::valid_blob_id(&"x".repeat(size)), size == 22);
        }
        for (width, height) in [(480, 320), (320, 480), (2048, 50)] {
            let img = image::RgbaImage::from_fn(width, height, |x, y| {
                let n = (x + width * y).wrapping_mul(2654435761);
                image::Rgba((n ^ (n >> 11)).to_le_bytes())
            });
            let mut png = std::io::Cursor::new(Vec::new());
            img.write_to(&mut png, image::ImageFormat::Png).unwrap();
            let shrunk = super::shrink_thumb(png.get_ref()).unwrap();
            assert!(shrunk.len() <= super::INLINE_THUMB_MAX);
            let small = image::load_from_memory(&shrunk).unwrap();
            assert!(small.width().max(small.height()) <= 240);
            assert!(small.width() > 0 && small.height() > 0);
        }
    }

    use super::*;
    use crate::keystore::MemoryKeyStore;

    #[test]
    fn pending_history_commit_replays_until_published_once() {
        let dir = std::env::temp_dir().join(format!("ct-replay-{}", ulid::Ulid::generate()));
        let ks = MemoryKeyStore::default();
        crate::init_hub(&dir, &ks, "Hub").unwrap();
        for interrupted_after_apply in [false, true] {
            let e = Engine::open(&dir, &ks).unwrap();
            let hash = vec![u8::from(interrupted_after_apply); 32];
            let event = Event::ClipAdded(Box::new(ClipAdded {
                hash: b64(&hash),
                kind: Kind::Text,
                subkind: None,
                text: Some("replay fixture".into()),
                html: None,
                files: vec![],
                source_app: None,
                origin: "dev".into(),
                created_at: 10,
                last_seen_at: 11,
                copy_count: 1,
                image: None,
            }));
            let env = Envelope::seal(&e.keys, &e.space.space_id, "dev", 100, &event).unwrap();
            let count = e.db.envelope_count().unwrap();
            assert!(e.db.queue_incoming(&env).unwrap());
            if interrupted_after_apply {
                e.apply_event(&event, "dev").unwrap();
            }
            drop(e);
            let e = Engine::open(&dir, &ks).unwrap();
            assert!(e.db.next_incoming().unwrap().is_none());
            assert_eq!(e.db.envelope_count().unwrap(), count + 1);
            assert!(!e.db.queue_incoming(&env).unwrap());
            let row = e.pipeline.store().get_by_hash(&hash).unwrap().unwrap();
            assert_eq!(row.clip.summary.copy_count, 1);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn resumed_seed_counts_unique_live_clips_only() {
        let dir = std::env::temp_dir().join(format!("ct-seed-{}", ulid::Ulid::generate()));
        let ks = MemoryKeyStore::default();
        crate::init_hub(&dir, &ks, "Hub").unwrap();
        let e = Engine::open(&dir, &ks).unwrap();
        for i in 0..3 {
            let out = e
                .pipeline
                .ingest(clipd_core::RawClip {
                    content: clipd_core::RawContent::Text {
                        text: format!("seed fixture {i}"),
                        html: None,
                    },
                    source_app: None,
                    source_url: None,
                    captured_at: 100 + i,
                })
                .unwrap();
            let IngestOutcome::Stored { id, .. } = out else {
                panic!("fixture not stored")
            };
            e.pipeline.store().set_pinned(&id, true).unwrap();
        }
        Engine::stage_seed(&e.db, &e.pipeline).unwrap();
        e.db.finish_seed_row(1, 1).unwrap();
        drop(e);
        let e = Engine::open(&dir, &ks).unwrap();
        assert_eq!(e.db.get_i64("seed_count").unwrap(), 3);
        assert_eq!(e.db.envelope_count().unwrap(), 4);
        drop(e);
        assert_eq!(
            Engine::open(&dir, &ks)
                .unwrap()
                .db
                .envelope_count()
                .unwrap(),
            4
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn device_only_duplicate_blocks_pending_outbox_and_log_replay() {
        let dir = std::env::temp_dir().join(format!("ct-local-{}", ulid::Ulid::generate()));
        let ks = MemoryKeyStore::default();
        crate::init_hub(&dir, &ks, "Hub").unwrap();
        let e = Engine::open(&dir, &ks).unwrap();
        let raw = |at| clipd_core::RawClip {
            content: clipd_core::RawContent::Text {
                text: "local duplicate fixture".into(),
                html: None,
            },
            source_app: None,
            source_url: None,
            captured_at: at,
        };
        let IngestOutcome::Stored { id, .. } = e.pipeline.ingest(raw(100)).unwrap() else {
            panic!("fixture not stored")
        };
        let (events, cursor) = e.collect_local().unwrap();
        for ev in &events {
            crate::hub_append(&e, ev).unwrap();
            crate::client_enqueue(&e, ev).unwrap();
        }
        e.commit_cursor(cursor).unwrap();
        assert_eq!(e.shared_page(None, 0, 20).unwrap().len(), 1);
        assert_eq!(e.shareable_outbox(20).unwrap().len(), 1);
        let mut cfg = e.pipeline.config().clone();
        cfg.device_only = true;
        let local = Pipeline::open(cfg).unwrap();
        for at in [101, 101, 102, 109, 115] {
            local.ingest(raw(at)).unwrap();
            local.store().set_pinned(&id, at % 2 == 1).unwrap();
            for limit in [1, 2, 20] {
                assert!(e.shared_page(None, 0, limit).unwrap().is_empty());
                assert!(e.shareable_outbox(limit).unwrap().is_empty());
            }
        }
        assert_eq!(e.db.outbox_len().unwrap(), 0);
        assert!(e.collect_local().unwrap().0.is_empty());
        assert!(
            e.pipeline
                .store()
                .live_sync_hashes(None)
                .unwrap()
                .is_empty()
        );
        drop(local);
        drop(e);
        assert!(
            Engine::open(&dir, &ks)
                .unwrap()
                .shared_page(None, 0, 20)
                .unwrap()
                .is_empty()
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn only_one_request_can_own_a_blob_at_a_time() {
        let downloads = Downloads::default();
        let first = downloads.claim(&[1]).await;
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(10), downloads.claim(&[1]))
                .await
                .is_err()
        );
        let _other = downloads.claim(&[2]).await;
        drop(first);
        let _retry = downloads.claim(&[1]).await;
    }
}
