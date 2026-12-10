//! Logic shared by hub and client: local journal → events, remote events →
//! the clip store, image blobs. Synchronous (SQLite); async callers wrap
//! calls in `spawn_blocking`.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use clipd_core::{
    ClipWithHash, CollectionState, IngestOutcome, JournalOp, Kind, ListQuery, Pipeline,
    PipelineConfig, SyncedClip, SyncedImage, now_millis,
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

pub struct Engine {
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
        Ok(Engine {
            pipeline,
            db,
            keys: SpaceKeys::new(master),
            space,
            data_dir: data_dir.to_path_buf(),
        })
    }

    pub fn device_id(&self) -> &str {
        &self.space.device_id
    }

    /// A revoked device with the same name and platform as a paired one is
    /// that device paired again (reinstall, unpair + pair): credit its clips
    /// to the current id, so it isn't listed twice. Returns how many clips
    /// changed.
    pub fn merge_replaced_devices(&self) -> Result<usize> {
        let devices = self.db.devices()?;
        let mut moved = 0;
        for old in devices.iter().filter(|d| d.revoked_at.is_some()) {
            let current = devices.iter().find(|d| {
                d.revoked_at.is_none()
                    && d.id != old.id
                    && d.name == old.name
                    && d.platform == old.platform
            });
            if let Some(cur) = current {
                moved += self.pipeline.store().reassign_device(&old.id, &cur.id)?;
            }
        }
        if moved > 0 {
            tracing::info!(clips = moved, "credited clips of a re-paired device");
        }
        Ok(moved)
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
        if s.masked || s.kind == Kind::Sensitive {
            return None;
        }
        let hash = b64(&c.content_hash);
        let mut blob = None;
        let image = (s.kind == Kind::Image).then(|| {
            // A thumbnail-only clip (over the local cap) has no full image
            // to fetch: advertise an empty blob_id instead of pointing
            // receivers at a blob that can never exist.
            let has_full = c.clip.image_path.is_some();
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
                text: if s.kind == Kind::Image {
                    None
                } else {
                    c.clip.text.clone()
                },
                html: c.clip.html.clone(),
                // An image's file is a local screenshot path; meaningless elsewhere.
                files: if s.kind == Kind::Image {
                    Vec::new()
                } else {
                    s.files.clone()
                },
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
        for e in entries {
            new_cursor = e.seq;
            match e.op {
                JournalOp::Upsert => {
                    if let Some(c) = self.pipeline.store().get_by_hash(&e.content_hash)?
                        && let Some(ev) = self.clip_event(&c)
                    {
                        if let Some((blob_id, hash)) = &ev.blob {
                            self.db.put_blob_index(blob_id, hash)?;
                        }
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
        self.db.set_i64("journal_cursor", cursor)
    }

    /// The newest `limit` shareable clips as events, oldest first (pinned
    /// ones followed by their pin state). Used when a space is created or a
    /// device pairs, so history shows up on the other side.
    pub fn backfill(&self, limit: u32) -> Result<Vec<LocalEvent>> {
        let rows = self.pipeline.store().list(&ListQuery {
            limit: Some(limit),
            ..Default::default()
        })?;
        // Collections first, so clips find theirs.
        let mut out: Vec<LocalEvent> = self
            .pipeline
            .store()
            .collection_states()?
            .into_iter()
            .map(collection_event)
            .collect();
        for s in rows.iter().rev().filter(|s| !s.masked) {
            let Some(hash) = self.pipeline.store().content_hash(&s.id)? else {
                continue;
            };
            let Some(c) = self.pipeline.store().get_by_hash(&hash)? else {
                continue;
            };
            if let Some(ev) = self.clip_event(&c) {
                if let Some((blob_id, h)) = &ev.blob {
                    self.db.put_blob_index(blob_id, h)?;
                }
                out.push(ev);
                if s.pinned || s.collection_id.is_some() {
                    out.push(LocalEvent {
                        event: Event::ClipUpdated {
                            hash: b64(&hash),
                            pinned: s.pinned,
                            at: s.last_seen_at,
                            collection: Some(s.collection_id.clone().unwrap_or_default()),
                        },
                        blob: None,
                    });
                }
            }
        }
        Ok(out)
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
                "private phone pairing accepts only text and links"
            );
        }
        let hash = event.hash()?;
        let clock = self.db.clock(&hash)?;
        match event {
            Event::ClipAdded(c) => {
                if clock.deleted_at.is_some_and(|d| d >= c.last_seen_at) {
                    // Deleted after this copy: stale add.
                    return Ok(Applied::default());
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
                    html: c.html.clone(),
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
                self.db
                    .set_state_clock(&hash, *at, from_device, *pinned, collection.as_deref())?;
                let changed = self.apply_state(&hash, Some(*pinned), collection.as_deref())?;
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

    /// Seal the full image of the clip with this hash for upload/serving.
    pub fn seal_blob(&self, blob_id: &str, hash: &[u8]) -> Result<Option<Vec<u8>>> {
        let Some(c) = self.pipeline.store().get_by_hash(hash)? else {
            return Ok(None);
        };
        let Some(path) = c.clip.image_path else {
            return Ok(None);
        };
        if !std::path::Path::new(&path).exists() {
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
        let clip = self
            .pipeline
            .store()
            .get_by_hash(&hash)?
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
        let bytes = std::fs::read(&path).map_err(|_| FileFetchError::Missing)?;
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
        let store = self.pipeline.store();
        let files = store.list(&ListQuery {
            kind: Some(Kind::File),
            limit: Some(10_000),
            ..Default::default()
        })?;
        for c in files {
            // Only files copied on this computer: a clip synced from another
            // device carries paths that device chose, and must never make this
            // computer read a file for it.
            if c.device_id != self.space.device_id {
                continue;
            }
            if let Some(h) = store.content_hash(&c.id)?
                && self.keys.blob_id(&h) == blob_id
            {
                return Ok(Some(h));
            }
        }
        Ok(None)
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
    TooBig,
    /// A preview was asked for a file that isn't a readable image.
    NotAnImage,
}

impl std::fmt::Display for FileFetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            FileFetchError::NoClip => "that clip isn't on the computer",
            FileFetchError::Missing => "the file was moved or deleted on the computer",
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
