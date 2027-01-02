//! The LAN hub: an axum HTTP + WebSocket server inside the desktop app.
//!
//! In v1 the hub is a user device holding the MasterKey, so besides
//! storing and relaying envelopes it decrypts and ingests them into its own
//! clip store. Endpoints (all but hello/pair need a `CT1` auth header):
//!
//! | Method | Path | |
//! |---|---|---|
//! | GET | `/v1/hello` | `{proto, space_id, hub_device_id, hub_name, head_seq, hosts}` |
//! | POST | `/v1/pair` | [`PairRequest`] → [`PairResponse`]; proof-gated, rate-limited |
//! | GET | `/v1/events?since=N&limit=200` | `{events: [SeqEnvelope], head_seq}` |
//! | POST | `/v1/events` | `{events: [Envelope]}` → `{accepted, rejected, head_seq}` |
//! | GET (WS) | `/v1/stream?since=N` | server → `{"t":"event", seq, ...Envelope}` |
//! | GET | `/v1/devices` | `[DeviceView]` |
//! | PUT/GET | `/v1/blobs/{blob_id}` | sealed full image (nonce ‖ ct) |
//! | DELETE | `/v1/devices/me` | unpair the calling device |
//!
//! On the same port over UDP it answers LAN discovery probes
//! ([`crate::discovery`]) so devices find it after its address changed.
//!
//! When the space has relays, the hub also runs a bridge
//! ([`crate::relay_link`]) that forwards this log to them and pulls what
//! off-LAN devices posted there into it.

use crate::transport::lock;
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};
use axum::Router;
use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, DefaultBodyLimit, Path as AxPath, Query, Request, State};
use axum::http::{HeaderMap, Method, StatusCode, Uri, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use clipd_core::{Millis, now_millis};
use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, broadcast, watch};
use tokio::task::JoinHandle;

use crate::auth::{AuthHeader, MAX_SKEW_MS};
use crate::crypto::aad;
use crate::db::DeviceRow;
use crate::engine::{Engine, FileFetchError, SyncNotice, valid_blob_id};
use crate::envelope::SeqEnvelope;
use crate::keystore::KeyStore;
use crate::pairing::{PairError, PairOffers, PairRequest};
use crate::wire::{EventsPage, Hello, PushRequest, PushResponse, Rejected, StreamFrame};
use crate::{DeviceView, PROTOCOL_VERSION, SyncStatus, hub_append, init_hub};

/// Max envelopes per `POST /v1/events`.
pub const MAX_PUSH: usize = 500;
/// Max page size of `GET /v1/events`.
pub const MAX_PAGE: u32 = 500;
const EVENTS_BODY_LIMIT: usize = 64 * 1024 * 1024;
const BLOB_BODY_LIMIT: usize = clipd_core::synced::MAX_SYNCED_IMAGE_BYTES + 1024;
const PING_EVERY: Duration = Duration::from_secs(20);
const REVOKE_CHECK_EVERY: Duration = Duration::from_secs(5);
const LOCAL_POLL: Duration = Duration::from_secs(1);
/// WebSocket close code sent to a device that was just revoked.
pub const REVOKED_CLOSE_CODE: u16 = 4001;

pub struct HubConfig {
    pub data_dir: PathBuf,
    pub keystore: Arc<dyn KeyStore>,
    /// 0 = pick a free port.
    pub port: u16,
    /// Usually 0.0.0.0 (LAN); tests use 127.0.0.1.
    pub bind: IpAddr,
    /// Hosts to put in the QR (`host` or `host:port`). None = every
    /// private IPv4 of this machine.
    pub advertise: Option<Vec<String>>,
    /// Display name for this hub.
    pub name: String,
}

impl HubConfig {
    pub fn new(data_dir: PathBuf, keystore: Arc<dyn KeyStore>) -> HubConfig {
        HubConfig {
            data_dir,
            keystore,
            port: crate::DEFAULT_PORT,
            bind: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            advertise: None,
            name: crate::default_device_name(),
        }
    }
}

#[derive(Clone, Debug)]
enum HubMsg {
    Event(i64),
    Revoked(String),
}

#[derive(Clone, serde::Serialize)]
pub struct TransferStatus {
    #[serde(skip)]
    event_id: String,
    pub sequence: i64,
    pub queued_at: Millis,
    pub stored: bool,
}

#[derive(Default)]
struct Transfers(std::collections::VecDeque<TransferStatus>);

impl Transfers {
    fn prune(&mut self, now: Millis) {
        self.0
            .retain(|s| (0..86_400_000).contains(&now.saturating_sub(s.queued_at)));
    }

    fn queue(&mut self, sequence: i64, event_id: String, now: Millis) {
        self.prune(now);
        self.0.push_front(TransferStatus {
            sequence,
            event_id,
            queued_at: now,
            stored: false,
        });
        self.0.truncate(32);
    }

    fn confirm(&mut self, id: &[u8], now: Millis) -> bool {
        self.prune(now);
        if let Some(row) = self
            .0
            .iter_mut()
            .find(|s| s.event_id.as_bytes() == id && !s.stored)
        {
            row.stored = true;
            return true;
        }
        false
    }
}

struct Hub {
    transfers: Mutex<Transfers>,
    engine: Arc<Engine>,
    offers: Mutex<PairOffers>,
    tx: broadcast::Sender<HubMsg>,
    notices: broadcast::Sender<SyncNotice>,
    online: Mutex<HashMap<String, usize>>,
    replay: Mutex<HashMap<Vec<u8>, Millis>>,
    local: Notify,
    stop: watch::Receiver<bool>,
    port: u16,
    /// Fixed QR hosts from [`HubConfig::advertise`]; None = this
    /// machine's LAN addresses, looked up on every use (they change with
    /// the network).
    advertise: Option<Vec<String>>,
    loopback: bool,
}

impl Hub {
    /// `host:port` addresses to hand out right now.
    fn hosts(&self) -> Vec<String> {
        let hosts = match &self.advertise {
            Some(v) => v.clone(),
            // A loopback-bound hub is only reachable on this machine;
            // advertising LAN IPs would produce unusable pair links.
            None if self.loopback => vec!["127.0.0.1".to_string()],
            None => lan_ipv4s(),
        };
        hosts
            .into_iter()
            .map(|h| {
                if h.contains(':') {
                    h
                } else {
                    format!("{h}:{}", self.port)
                }
            })
            .collect()
    }
}

/// A pairing QR to show.
#[derive(Debug, Clone, Serialize)]
pub struct OfferView {
    /// Current unique eligible clips, excluding pin and collection events.
    pub history_count: Option<usize>,
    pub uri: String,
    pub expires_at: Millis,
    pub hosts: Vec<String>,
    /// The QR code as an SVG document.
    pub svg: String,
}

/// A running hub. Dropping it does not stop the server; call
/// [`HubHandle::shutdown`].
pub struct HubHandle {
    hub: Arc<Hub>,
    stop: watch::Sender<bool>,
    tasks: Vec<JoinHandle<()>>,
    addr: SocketAddr,
    relays: crate::relay_link::LinkHandle,
}

/// Start the hub (creating the space on first run). Must be called inside
/// a multi-threaded tokio runtime.
pub async fn start(cfg: HubConfig) -> Result<HubHandle> {
    let HubConfig {
        data_dir,
        keystore,
        port,
        bind,
        advertise,
        name,
    } = cfg;
    let engine = {
        let (dd, ks) = (data_dir.clone(), keystore.clone());
        tokio::task::spawn_blocking(move || -> Result<Engine> {
            init_hub(&dd, &*ks, &name)?;
            Engine::open(&dd, &*ks)
        })
        .await
        .context("hub init task")??
    };
    let listener = tokio::net::TcpListener::bind((bind, port))
        .await
        .with_context(|| format!("couldn't listen on port {port} (in use or blocked)"))?;
    let addr = listener.local_addr()?;
    engine.db.set("port", &addr.port().to_string())?;
    // Discovery shares the port number over UDP. Optional: without it,
    // devices still reach the addresses they know.
    let discovery = match tokio::net::UdpSocket::bind((bind, addr.port())).await {
        Ok(s) => Some(s),
        Err(e) => {
            tracing::warn!("LAN discovery off (UDP port {}): {e}", addr.port());
            None
        }
    };

    let (stop_tx, stop_rx) = watch::channel(false);
    let (tx, _) = broadcast::channel(1024);
    let (notices, _) = broadcast::channel(256);
    let hub = Arc::new(Hub {
        transfers: Mutex::default(),
        engine: Arc::new(engine),
        offers: Mutex::new(PairOffers::default()),
        tx,
        notices,
        online: Mutex::new(HashMap::new()),
        replay: Mutex::new(HashMap::new()),
        local: Notify::new(),
        stop: stop_rx.clone(),
        port: addr.port(),
        advertise,
        loopback: bind.is_loopback(),
    });

    let app = router(hub.clone());
    let mut stop_srv = stop_rx.clone();
    let server = tokio::spawn(async move {
        let serve = axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(async move {
            let _ = stop_srv.wait_for(|s| *s).await;
        });
        if let Err(e) = serve.await {
            tracing::warn!("hub server stopped: {e}");
        }
    });

    let pump_hub = hub.clone();
    let mut stop_pump = stop_rx;
    let pump = tokio::spawn(async move {
        loop {
            pump_local(&pump_hub).await;
            tokio::select! {
                _ = pump_hub.local.notified() => {}
                _ = tokio::time::sleep(LOCAL_POLL) => {}
                _ = crate::engine::stopped(&mut stop_pump) => break,
            }
        }
    });

    // Relay bridge: forwards the log off-LAN, pulls relay events in.
    let publish_tx = hub.tx.clone();
    let relays = crate::relay_link::start_hub(
        hub.engine.clone(),
        keystore,
        hub.notices.clone(),
        Arc::new(move |env| {
            let _ = publish_tx.send(HubMsg::Event(env.seq));
        }),
    );
    let waker = relays.waker();
    let mut log_rx = hub.tx.subscribe();
    let mut stop_fwd = hub.stop.clone();
    let forward = tokio::spawn(async move {
        loop {
            tokio::select! {
                m = log_rx.recv() => match m {
                    Ok(HubMsg::Event(_)) | Err(broadcast::error::RecvError::Lagged(_)) => waker.wake(),
                    // The bridge drops revoked devices' relay keys.
                    Ok(HubMsg::Revoked(_)) => waker.wake(),
                    Err(broadcast::error::RecvError::Closed) => break,
                },
                _ = crate::engine::stopped(&mut stop_fwd) => break,
            }
        }
    });

    let mut tasks = vec![server, pump, forward];
    if let Some(sock) = discovery {
        tasks.push(tokio::spawn(crate::discovery::serve(
            sock,
            hub.engine.space.space_id.clone(),
            addr.port(),
            hub.stop.clone(),
        )));
    }

    tracing::info!(port = addr.port(), "sync hub listening");
    Ok(HubHandle {
        hub,
        stop: stop_tx,
        tasks,
        addr,
        relays,
    })
}

impl HubHandle {
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    pub fn space_id(&self) -> &str {
        &self.hub.engine.space.space_id
    }

    /// Preview only hashes. The enrollment transaction rechecks eligibility
    /// at acceptance since captures and local clears can happen while scanning.
    fn history_count(&self) -> Result<usize> {
        let e = &self.hub.engine;
        if crate::manual_space(self.space_id()) {
            return Ok(0);
        }
        let _guard = lock(&e.transition);
        let mut tags = e.db.shareable_tags()?;
        let mut cursor = e.db.get_i64("journal_cursor")?;
        let end = e.pipeline.store().journal_head()?;
        while cursor < end {
            let entries = e
                .pipeline
                .store()
                .journal_since(cursor, crate::engine::JOURNAL_BATCH)?;
            if entries.is_empty() {
                break;
            }
            for entry in entries {
                cursor = entry.seq;
                if cursor <= end && matches!(entry.op, clipd_core::JournalOp::Upsert) {
                    tags.insert(e.keys.hash_tag(&entry.content_hash));
                }
            }
        }
        Ok(e.pipeline
            .store()
            .live_sync_hashes(None)?
            .iter()
            .filter(|h| tags.contains(&e.keys.hash_tag(h)))
            .count())
    }

    /// Make a new one-time pairing QR (valid 10 minutes).
    pub fn create_offer(&self) -> OfferView {
        let now = now_millis();
        let hosts = self.hub.hosts();
        let mut uri =
            lock(&self.hub.offers).create(hosts.clone(), &self.hub.engine.space.hub_name, now);
        uri.manual = crate::manual_space(self.space_id());
        let text = uri.to_uri();
        OfferView {
            history_count: self.history_count().ok(),
            svg: qr_svg(&text),
            uri: text,
            expires_at: now + crate::pairing::OFFER_TTL_MS,
            hosts,
        }
    }

    /// Each selected-send phone has a separate encrypted database and log.
    /// Restrict future appends only. Existing log entries remain deliverable.
    pub fn phone_policy(&self) -> Result<String> {
        anyhow::ensure!(crate::manual_space(self.space_id()), "Selected sends only");
        let mode = self
            .hub
            .engine
            .db
            .get("phone_policy")?
            .unwrap_or_else(|| "both".into());
        Ok(match mode.as_str() {
            "links" | "text" | "both" => mode,
            _ => "off".into(),
        })
    }

    pub fn set_phone_policy(&self, mode: &str) -> Result<()> {
        anyhow::ensure!(
            crate::manual_space(self.space_id())
                && matches!(mode, "links" | "text" | "both" | "off"),
            "Invalid phone policy"
        );
        self.hub.engine.db.set("phone_policy", mode)
    }

    /// Volatile, bounded, per-pair receipts. No content or history IDs.
    pub fn transfers(&self) -> Vec<TransferStatus> {
        let mut list = lock(&self.hub.transfers);
        list.prune(now_millis());
        list.0.iter().cloned().collect()
    }

    pub fn clear_transfers(&self) {
        lock(&self.hub.transfers).0.clear();
        let _ = self.hub.notices.send(SyncNotice::StatusChanged);
    }

    /// Append only the selected text to this phone's encrypted log.
    pub fn send_clip(&self, source_data_dir: &std::path::Path, clip_id: &str) -> Result<()> {
        self.send_selection(source_data_dir, clip_id, None)
    }

    /// Confirm the exact source and revision before exporting a literal excerpt.
    pub fn send_selection(
        &self,
        source_data_dir: &std::path::Path,
        clip_id: &str,
        selection: Option<(&str, i64, &str)>,
    ) -> Result<()> {
        use crate::envelope::{ClipAdded, Event};
        let engine = &self.hub.engine;
        anyhow::ensure!(
            crate::manual_space(self.space_id())
                && engine
                    .db
                    .devices()?
                    .iter()
                    .any(|d| !d.is_self && d.revoked_at.is_none()),
            "pair a phone first"
        );
        let source = crate::engine::open_pipeline(source_data_dir)?;
        let clip = source
            .store()
            .get(clip_id)?
            .context("clip no longer exists")?;
        anyhow::ensure!(
            !clip.summary.masked
                && matches!(
                    clip.summary.kind,
                    clipd_core::Kind::Text | clipd_core::Kind::Link
                ),
            "choose a text clip or link"
        );
        let original = clip.text.context("clip has no text")?;
        anyhow::ensure!(
            clip.summary.expires_at.is_none_or(|t| t > now_millis())
                && clipd_core::classify_text(&original).kind != clipd_core::Kind::Sensitive,
            "Source unavailable"
        );
        let text = if let Some((expected, revision, part)) = selection {
            anyhow::ensure!(
                expected == original
                    && revision == clip.summary.last_seen_at
                    && !part.trim().is_empty()
                    && original.contains(part),
                "Selection changed. Reopen the clip."
            );
            part.to_owned()
        } else {
            original
        };
        let kind = clipd_core::classify_text(&text).kind;
        anyhow::ensure!(
            kind != clipd_core::Kind::Sensitive,
            "Sensitive clips cannot be sent"
        );
        let link = kind == clipd_core::Kind::Link;
        anyhow::ensure!(
            match self.phone_policy()?.as_str() {
                "both" => true,
                "links" => link && text.split_whitespace().count() == 1,
                "text" => !link,
                _ => false,
            },
            "This phone does not allow this type of selection. Check Devices."
        );
        anyhow::ensure!(
            !text.is_empty() && text.len() <= crate::MAX_MANUAL_TEXT_BYTES,
            "text must be between 1 byte and 1 MiB"
        );
        let hash = source
            .store()
            .content_hash(clip_id)?
            .context("clip no longer exists")?;
        let now = now_millis();
        anyhow::ensure!(
            !source.store().is_device_only(&hash)?,
            "This clip is restricted to this device"
        );
        let hash = clipd_core::pipeline::text_hash(&text);
        anyhow::ensure!(
            !source.store().is_device_only(&hash)?,
            "Selection restricted to this device"
        );
        let event = Event::ClipAdded(Box::new(ClipAdded {
            hash: crate::crypto::b64(&hash),
            kind: if link {
                clipd_core::Kind::Link
            } else {
                clipd_core::Kind::Text
            },
            subkind: None,
            text: Some(text),
            html: None,
            files: Vec::new(),
            source_app: None,
            origin: engine.device_id().to_owned(),
            created_at: now,
            last_seen_at: now,
            copy_count: 1,
            image: None,
        }));
        // Register before the phone can acknowledge via a racing catch-up.
        let mut transfers = lock(&self.hub.transfers);
        let env = crate::hub_append(engine, &crate::engine::LocalEvent { event, blob: None })?
            .context("No new transfer queued. Check the selection size or try again.")?;
        transfers.queue(env.seq, env.env.event_id, now);
        drop(transfers);
        let _ = self.hub.notices.send(SyncNotice::StatusChanged);
        let _ = self.hub.tx.send(HubMsg::Event(env.seq));
        Ok(())
    }

    /// Withdraw unused QR codes.
    pub fn cancel_offers(&self) {
        lock(&self.hub.offers).cancel_all();
    }

    /// Revoke a device: its token dies and its live stream is closed.
    pub fn revoke(&self, device_id: &str) -> Result<bool> {
        let ok = self.hub.engine.db.revoke_device(device_id, now_millis())?;
        if ok {
            // The bridge also deletes its key on relays and rotates the
            // space enroll key.
            self.relays.wake();
            let _ = self.hub.tx.send(HubMsg::Revoked(device_id.to_owned()));
            let _ = self.hub.notices.send(SyncNotice::StatusChanged);
            tracing::info!(device = %device_id, "device revoked");
        }
        Ok(ok)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<SyncNotice> {
        self.hub.notices.subscribe()
    }

    /// The relay list changed (e.g. after [`crate::relay_add`]): apply it
    /// now instead of within ~2 s.
    pub fn relay_changed(&self) {
        self.relays.wake();
    }

    /// Something was copied locally: publish it now instead of on the next
    /// poll (1 s).
    pub fn notify_local_change(&self) {
        self.hub.local.notify_one();
    }

    pub fn status(&self) -> Result<SyncStatus> {
        let e = &self.hub.engine;
        let online = lock(&self.hub.online).clone();
        let devices: Vec<DeviceView> =
            e.db.devices()?
                .into_iter()
                .map(|d| {
                    let on = d.is_self || online.get(&d.id).is_some_and(|n| *n > 0);
                    DeviceView::from_row(d, on)
                })
                .collect();
        let head = e.db.head_seq()?;
        Ok(SyncStatus {
            configured: true,
            role: Some(crate::Role::Hub),
            space_id: Some(e.space.space_id.clone()),
            device_id: e.space.device_id.clone(),
            device_name: Some(e.space.device_name.clone()),
            hub_name: Some(e.space.hub_name.clone()),
            running: true,
            connected: online.values().any(|n| *n > 0),
            port: Some(self.hub.port),
            hosts: self.hub.hosts(),
            devices,
            outbox: 0,
            pending_images: e.db.pending_blob_count()?,
            last_seq: head,
            head_seq: head,
            last_error: self.hub.engine.db.get("transfer_warning")?,
            keystore: String::new(),
            relays: self.relays.views(),
        })
    }

    /// Stop the server and close every stream.
    pub async fn shutdown(self) {
        // Flush local changes into the log, then the log tail to the
        // relay: clips copied right before sleep must reach devices that
        // sync only through the relay. Bounded — a dead relay must never
        // block shutdown.
        pump_local(&self.hub).await;
        self.relays.wake();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            let head = self.hub.engine.db.head_seq().unwrap_or(0);
            let behind = self
                .hub
                .engine
                .db
                .relays()
                .map(|rows| rows.iter().any(|r| r.enrolled && r.push_seq < head))
                .unwrap_or(false);
            if !behind || std::time::Instant::now() >= deadline {
                break;
            }
            self.relays.wake();
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        self.relays.shutdown().await;
        let _ = self.stop.send(true);
        for t in self.tasks {
            let _ = tokio::time::timeout(Duration::from_secs(5), t).await;
        }
        tracing::info!("sync hub stopped");
    }
}

/// Every LAN IPv4 of this machine, private ranges first.
pub fn lan_ipv4s() -> Vec<String> {
    let mut v: Vec<Ipv4Addr> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| match i.ip() {
            IpAddr::V4(ip) if !ip.is_loopback() && (ip.is_private() || is_cgnat(ip)) => Some(ip),
            _ => None,
        })
        .collect();
    v.sort_by_key(|ip| (!ip.is_private(), ip.octets()[0] != 192, *ip));
    v.dedup();
    v.into_iter().map(|ip| ip.to_string()).collect()
}

fn is_cgnat(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 100 && (64..128).contains(&o[1])
}

/// Requests from outside the LAN (or a VPN like Tailscale) are refused.
pub fn is_lan(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local() || is_cgnat(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_lan(IpAddr::V4(v4));
            }
            let seg = v6.segments()[0];
            v6.is_loopback() || (seg & 0xfe00) == 0xfc00 || (seg & 0xffc0) == 0xfe80
        }
    }
}

/// QR code for `data` as an SVG document.
pub fn qr_svg(data: &str) -> String {
    match qrcode::QrCode::with_error_correction_level(data, qrcode::EcLevel::M) {
        Ok(code) => code
            .render::<qrcode::render::svg::Color<'_>>()
            .min_dimensions(240, 240)
            .quiet_zone(true)
            .dark_color(qrcode::render::svg::Color("#000000"))
            .light_color(qrcode::render::svg::Color("#ffffff"))
            .build(),
        Err(_) => String::new(),
    }
}

/// QR code for `data` drawn with Unicode half blocks (terminals).
pub fn qr_terminal(data: &str) -> String {
    match qrcode::QrCode::with_error_correction_level(data, qrcode::EcLevel::L) {
        Ok(code) => code
            .render::<qrcode::render::unicode::Dense1x2>()
            .dark_color(qrcode::render::unicode::Dense1x2::Light)
            .light_color(qrcode::render::unicode::Dense1x2::Dark)
            .quiet_zone(true)
            .build(),
        Err(_) => String::new(),
    }
}

async fn pump_local(hub: &Arc<Hub>) {
    loop {
        let engine = hub.engine.clone();
        let res = tokio::task::spawn_blocking(move || -> Result<(Vec<SeqEnvelope>, usize)> {
            let _guard = lock(&engine.transition);
            let (events, cursor) = engine.collect_local()?;
            let n = events.len();
            let mut out = Vec::new();
            for ev in &events {
                if let Some(s) = hub_append(&engine, ev)? {
                    out.push(s);
                }
            }
            engine.commit_cursor(cursor)?;
            Ok((out, n))
        })
        .await;
        match res {
            Ok(Ok((envs, n))) => {
                if let Some(e) = envs.last() {
                    let _ = hub.tx.send(HubMsg::Event(e.seq));
                }
                if n == 0 {
                    return;
                }
            }
            Ok(Err(e)) => {
                tracing::warn!("publishing local changes failed: {e:#}");
                return;
            }
            Err(_) => return,
        }
    }
}

fn router(hub: Arc<Hub>) -> Router {
    let private = crate::manual_space(&hub.engine.space.space_id);
    let router = if private {
        Router::new()
            .route("/v1/manual/pair", post(pair))
            .route("/v1/events", get(get_events))
    } else {
        Router::new()
            .route("/v1/pair", post(pair))
            .route(
                "/v1/events",
                get(get_events)
                    .post(post_events)
                    .layer(DefaultBodyLimit::max(EVENTS_BODY_LIMIT)),
            )
            .route(
                "/v1/blobs/{blob_id}",
                put(put_blob)
                    .get(get_blob)
                    .layer(DefaultBodyLimit::max(BLOB_BODY_LIMIT)),
            )
            .route("/v1/files/{blob_id}/{index}", get(get_file))
    };
    router
        .route("/v1/hello", get(hello))
        .route("/v1/stream", get(stream))
        .route("/v1/devices", get(devices))
        .route("/v1/devices/me", axum::routing::delete(unpair_me))
        .layer(middleware::from_fn(lan_only))
        .with_state(hub)
}

async fn lan_only(
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    req: Request,
    next: Next,
) -> Response {
    if is_lan(addr.ip()) {
        next.run(req).await
    } else {
        ApiError(StatusCode::FORBIDDEN, "local network only".into()).into_response()
    }
}

struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, axum::Json(serde_json::json!({ "error": self.1 }))).into_response()
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        // Our errors never carry clip content, but keep details server-side.
        tracing::warn!("sync request failed: {e:#}");
        ApiError(StatusCode::INTERNAL_SERVER_ERROR, "internal error".into())
    }
}

fn unauthorized(msg: &str) -> ApiError {
    ApiError(StatusCode::UNAUTHORIZED, msg.into())
}

pub(crate) fn token_aad(device_id: &str) -> Vec<u8> {
    aad(&[b"cliptrail-token-v1", device_id.as_bytes()])
}

/// Check a `CT1` header; returns the device id.
fn authenticate(
    hub: &Hub,
    method: &Method,
    uri: &Uri,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<String, ApiError> {
    let h = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(AuthHeader::parse)
        .ok_or_else(|| unauthorized("missing or malformed authorization"))?;
    let now = now_millis();
    if !h.fresh(now) {
        return Err(unauthorized("clock skew too large"));
    }
    let sealed = hub
        .engine
        .db
        .active_token(&h.device_id)?
        .ok_or_else(|| unauthorized("device is not paired or was revoked"))?;
    let token = hub
        .engine
        .keys
        .wrap
        .open_packed(&token_aad(&h.device_id), &sealed)
        .map_err(|_| unauthorized("device token unreadable"))?;
    let pq = uri.path_and_query().map_or(uri.path(), |p| p.as_str());
    if !h.verify(&token, method.as_str(), pq, body) {
        return Err(unauthorized("bad signature"));
    }
    {
        let mut seen = lock(&hub.replay);
        if seen.len() > 4096 {
            seen.retain(|_, ts| now - *ts <= 2 * MAX_SKEW_MS);
        }
        if seen.insert(h.mac.clone(), h.ts).is_some() {
            return Err(unauthorized("replayed request"));
        }
    }
    hub.engine.db.touch_device(&h.device_id, now)?;
    Ok(h.device_id)
}

async fn hello(State(hub): State<Arc<Hub>>) -> Result<axum::Json<Hello>, ApiError> {
    let e = &hub.engine;
    Ok(axum::Json(Hello {
        proto: PROTOCOL_VERSION,
        space_id: e.space.space_id.clone(),
        hub_device_id: e.space.device_id.clone(),
        hub_name: e.space.hub_name.clone(),
        head_seq: e.db.head_seq()?,
        hosts: hub.hosts(),
    }))
}

/// The address pairing attempts are counted by: IPv6 by /64, since one
/// device can pick any address in its prefix.
fn limit_key(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => {
                let s = v6.segments();
                IpAddr::V6(std::net::Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0))
            }
        },
        v4 => v4,
    }
}

async fn pair(
    State(hub): State<Arc<Hub>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    body: Bytes,
) -> Result<Response, ApiError> {
    let req: PairRequest = serde_json::from_slice(&body)
        .map_err(|_| ApiError(StatusCode::BAD_REQUEST, "malformed pairing request".into()))?;
    tokio::task::spawn_blocking(move || complete_pair(hub, peer, req))
        .await
        .map_err(|_| anyhow::anyhow!("pairing task failed"))?
}

fn complete_pair(hub: Arc<Hub>, peer: SocketAddr, req: PairRequest) -> Result<Response, ApiError> {
    let e = &hub.engine;
    let mut offers = lock(&hub.offers);
    if crate::manual_space(&e.space.space_id)
        && (req.platform != "android" || e.db.devices()?.iter().any(|d| !d.is_self))
    {
        return Err(ApiError(
            StatusCode::FORBIDDEN,
            "this pairing is for one Android phone".into(),
        ));
    }
    if req.device_id == e.space.device_id {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "that is this device".into(),
        ));
    }
    let now = now_millis();
    let res = {
        offers.allow(limit_key(peer.ip()), now).and_then(|_| {
            offers.accept(
                &req,
                now,
                &e.space.space_id,
                &e.space.device_id,
                &e.space.hub_name,
                e.keys.master(),
            )
        })
    };
    let (resp, dev) = match res {
        Ok(v) => v,
        Err(err) => {
            tracing::info!(error = %err, "pairing attempt refused");
            let code = match err {
                PairError::BadProof => StatusCode::FORBIDDEN,
                PairError::Expired => StatusCode::GONE,
                PairError::AlreadyUsed => StatusCode::CONFLICT,
                PairError::RateLimited => StatusCode::TOO_MANY_REQUESTS,
                _ => StatusCode::BAD_REQUEST,
            };
            return Err(ApiError(code, err.to_string()));
        }
    };
    // Re-pairing an id that already has an active token rotates it — fine
    // for a device retrying after a lost response, but worth a warn so a
    // stolen offer being used to claim a live device id is visible.
    if e.db.active_token(&dev.device_id)?.is_some() {
        tracing::warn!(device = %dev.device_id, "pairing replaced an active device token");
    }
    let sealed = e
        .keys
        .wrap
        .seal_packed(&token_aad(&dev.device_id), dev.token.as_bytes())
        .map_err(|_| anyhow::anyhow!("seal device token"))?;
    // The local pump holds this same lock from collection through log
    // commit. It can't append a pre-clear batch after this snapshot.
    let _guard = lock(&e.transition);
    let live_tags = e
        .pipeline
        .store()
        .live_sync_hashes(None)?
        .into_iter()
        .map(|h| e.keys.hash_tag(&h))
        .collect();
    e.db.enroll_device(
        &DeviceRow {
            id: dev.device_id.clone(),
            name: dev.name.clone(),
            platform: dev.platform.clone(),
            paired_at: now,
            revoked_at: None,
            last_seen: Some(now),
            is_self: false,
        },
        &sealed,
        &live_tags,
    )?;
    tracing::info!(device = %dev.device_id, platform = %dev.platform, "device paired");
    let _ = hub.notices.send(SyncNotice::Paired {
        device_id: dev.device_id,
        name: dev.name,
        platform: dev.platform,
        check_code: dev.check_code,
    });
    let _ = hub.notices.send(SyncNotice::StatusChanged);
    Ok(axum::Json(resp).into_response())
}

#[derive(Debug, Deserialize)]
struct SinceQuery {
    #[serde(default)]
    since: i64,
    limit: Option<u32>,
}

async fn get_events(
    State(hub): State<Arc<Hub>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    Query(q): Query<SinceQuery>,
) -> Result<axum::Json<EventsPage>, ApiError> {
    let device = authenticate(&hub, &method, &uri, &headers, b"")?;
    let limit = q.limit.unwrap_or(200).clamp(1, MAX_PAGE);
    let events = tokio::task::spawn_blocking(move || -> Result<EventsPage> {
        Ok(EventsPage {
            events: hub.engine.shared_page(Some(&device), q.since, limit)?,
            head_seq: hub.engine.db.head_seq()?,
        })
    })
    .await
    .map_err(|_| anyhow::anyhow!("reading the history page failed"))??;
    Ok(axum::Json(events))
}

async fn post_events(
    State(hub): State<Arc<Hub>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Result<axum::Json<PushResponse>, ApiError> {
    let device = authenticate(&hub, &method, &uri, &headers, &body)?;
    let req: PushRequest = serde_json::from_slice(&body)
        .map_err(|_| ApiError(StatusCode::BAD_REQUEST, "malformed events".into()))?;
    if req.events.len() > MAX_PUSH {
        return Err(ApiError(
            StatusCode::PAYLOAD_TOO_LARGE,
            "too many events".into(),
        ));
    }
    let engine = hub.engine.clone();
    let (resp, fresh, changed, metas) = tokio::task::spawn_blocking(move || -> Result<_> {
        let _guard = lock(&engine.transition);
        let mut accepted = Vec::new();
        let mut rejected = Vec::new();
        let mut fresh = Vec::new();
        let mut metas = Vec::new();
        let mut changed = 0usize;
        for env in req.events {
            if env.device_id != device {
                rejected.push(Rejected {
                    event_id: env.event_id,
                    reason: "sender mismatch".into(),
                });
                continue;
            }
            let event = match env.open(&engine.keys, &engine.space.space_id) {
                Ok(ev) => ev,
                Err(err) => {
                    rejected.push(Rejected {
                        event_id: env.event_id,
                        reason: err.to_string(),
                    });
                    continue;
                }
            };
            if engine.db.queue_incoming(&env)? {
                let (seq, applied) = engine.publish_incoming(&env,&event)?;
                if applied.changed {
                    changed += 1;
                }
                metas.push(SyncNotice::Event {
                    seq,
                    kind:event.kind_name().to_owned(),
                    device_id:env.device_id.clone(),
                    event_id:env.event_id.clone(),
                    applied:applied.changed,
                });
                if let Some((blob_id,h))=applied.blob {
                    attach_uploaded_blob(&engine, &blob_id, &h);
                }
                tracing::debug!(seq, kind = event.kind_name(), from = %env.device_id, "event received");
                fresh.push(SeqEnvelope {
                    seq,
                    env: env.clone(),
                });
            }
            accepted.push(env.event_id);
        }
        Ok((
            PushResponse {
                accepted,
                rejected,
                head_seq: engine.db.head_seq()?,
            },
            fresh,
            changed,
            metas,
        ))
    })
    .await
    .map_err(|_| anyhow::anyhow!("events task failed"))??;
    if let Some(e) = fresh.last() {
        let _ = hub.tx.send(HubMsg::Event(e.seq));
    }
    for m in metas {
        let _ = hub.notices.send(m);
    }
    if changed > 0 {
        let _ = hub
            .notices
            .send(SyncNotice::ClipsChanged { count: changed });
    }
    Ok(axum::Json(resp))
}

/// Hub: a blob that arrived before (or with) its event → attach it.
fn attach_uploaded_blob(engine: &Engine, blob_id: &str, hash: &[u8]) {
    let path = engine.blob_dir().join(blob_id);
    let Ok(sealed) = std::fs::read(&path) else {
        return;
    };
    match engine.attach_blob(blob_id, hash, &sealed) {
        Ok(true) => {
            let _ = std::fs::remove_file(&path);
            let _ = engine.db.remove_pending_blob(blob_id);
        }
        Ok(false) => {}
        Err(e) => {
            tracing::warn!(blob = %blob_id, "couldn't attach uploaded image: {e:#}");
            let _ = std::fs::remove_file(&path);
            let _ = engine.db.remove_pending_blob(blob_id);
        }
    }
}

/// Most bytes of uploaded images waiting for their clip to arrive.
const MAX_STAGED_BYTES: u64 = 512 * 1024 * 1024;
/// An upload whose clip hasn't arrived after this long is an orphan.
const ORPHAN_AFTER_MS: Millis = 60 * 60 * 1000;

/// Uploads wait in the blob dir until their clip arrives (or a client asks
/// for them). Paired devices must not be able to fill the disk with them:
/// past `cap`, drop orphans (`waiting` says which ids still have a clip
/// expecting them), then refuse. True when `len` more bytes fit.
fn make_room(
    dir: &std::path::Path,
    blob_id: &str,
    len: u64,
    now: Millis,
    cap: u64,
    waiting: impl Fn(&str) -> bool,
) -> bool {
    let staged = || -> Vec<(PathBuf, u64, Millis)> {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        rd.filter_map(|e| e.ok())
            // The same id is about to be replaced.
            .filter(|e| e.file_name().to_str() != Some(blob_id))
            .filter_map(|e| {
                let m = e.metadata().ok()?;
                let at = m
                    .modified()
                    .ok()?
                    .duration_since(std::time::UNIX_EPOCH)
                    .ok()?;
                Some((e.path(), m.len(), at.as_millis() as Millis))
            })
            .collect()
    };
    let fits = |v: &[(PathBuf, u64, Millis)]| {
        v.iter()
            .try_fold(len, |sum, f| sum.checked_add(f.1))
            .is_some_and(|total| total <= cap)
    };
    let files = staged();
    if fits(&files) {
        return true;
    }
    for (path, _, at) in &files {
        let expected = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(&waiting);
        if now.saturating_sub(*at) > ORPHAN_AFTER_MS && !expected {
            let _ = std::fs::remove_file(path);
        }
    }
    fits(&staged())
}

async fn put_blob(
    State(hub): State<Arc<Hub>>,
    AxPath(blob_id): AxPath<String>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Result<StatusCode, ApiError> {
    authenticate(&hub, &method, &uri, &headers, &body)?;
    if !valid_blob_id(&blob_id) {
        return Err(ApiError(StatusCode::BAD_REQUEST, "bad blob id".into()));
    }
    let engine = hub.engine.clone();
    let changed = tokio::task::spawn_blocking(move || -> Result<Result<bool, ApiError>> {
        if !engine.verify_blob(&blob_id, &body) {
            return Ok(Err(ApiError(
                StatusCode::BAD_REQUEST,
                "blob does not decrypt".into(),
            )));
        }
        let dir = engine.blob_dir();
        std::fs::create_dir_all(&dir).context("create blob dir")?;
        let waiting = |id: &str| engine.db.pending_blob_hash(id).ok().flatten().is_some();
        let len = body.len() as u64;
        if !make_room(&dir, &blob_id, len, now_millis(), MAX_STAGED_BYTES, waiting) {
            return Ok(Err(ApiError(
                StatusCode::INSUFFICIENT_STORAGE,
                "too many images waiting for their clips".into(),
            )));
        }
        std::fs::write(dir.join(&blob_id), &body).context("store blob")?;
        let hash = match engine.db.pending_blob_hash(&blob_id)? {
            Some(h) => Some(h),
            None => engine.db.blob_hash(&blob_id)?,
        };
        if let Some(h) = hash {
            let had = engine
                .pipeline
                .store()
                .get_by_hash(&h)?
                .is_some_and(|c| c.clip.image_path.is_some());
            if had {
                let _ = std::fs::remove_file(dir.join(&blob_id));
                return Ok(Ok(false));
            }
            attach_uploaded_blob(&engine, &blob_id, &h);
            return Ok(Ok(true));
        }
        Ok(Ok(false))
    })
    .await
    .map_err(|_| anyhow::anyhow!("blob task failed"))???;
    if changed {
        let _ = hub.notices.send(SyncNotice::ClipsChanged { count: 1 });
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn get_blob(
    State(hub): State<Arc<Hub>>,
    AxPath(blob_id): AxPath<String>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    authenticate(&hub, &method, &uri, &headers, b"")?;
    if !valid_blob_id(&blob_id) {
        return Err(ApiError(StatusCode::BAD_REQUEST, "bad blob id".into()));
    }
    let engine = hub.engine.clone();
    let bytes = tokio::task::spawn_blocking(move || -> Result<Option<Vec<u8>>> {
        let Some(hash) = engine.db.blob_hash(&blob_id)? else {
            return Ok(None);
        };
        if engine.pipeline.store().is_device_only(&hash)? {
            return Ok(None);
        }
        if let Ok(b) = std::fs::read(engine.blob_dir().join(&blob_id)) {
            return Ok(Some(b));
        }
        engine.seal_blob(&blob_id, &hash)
    })
    .await
    .map_err(|_| anyhow::anyhow!("blob task failed"))??;
    match bytes {
        Some(b) => Ok(([(header::CONTENT_TYPE, "application/octet-stream")], b).into_response()),
        None => Err(ApiError(StatusCode::NOT_FOUND, "no such blob".into())),
    }
}

#[derive(Deserialize)]
struct FileQuery {
    #[serde(default)]
    preview: bool,
}

/// A copied file (or its preview) for a paired device, fetched on demand:
/// file clips sync as paths only, and phones ask for the file when the user
/// wants it. Sealed with the space keys like blobs.
async fn get_file(
    State(hub): State<Arc<Hub>>,
    AxPath((blob_id, index)): AxPath<(String, usize)>,
    Query(q): Query<FileQuery>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    authenticate(&hub, &method, &uri, &headers, b"")?;
    if !valid_blob_id(&blob_id) {
        return Err(ApiError(StatusCode::BAD_REQUEST, "bad blob id".into()));
    }
    let engine = hub.engine.clone();
    let sealed = tokio::task::spawn_blocking(move || engine.seal_file(&blob_id, index, q.preview))
        .await
        .map_err(|_| anyhow::anyhow!("file task failed"))?;
    match sealed {
        Ok(b) => Ok(([(header::CONTENT_TYPE, "application/octet-stream")], b).into_response()),
        Err(e) => match e.downcast_ref::<FileFetchError>() {
            Some(f) => {
                let status = match f {
                    FileFetchError::NoClip | FileFetchError::Missing => StatusCode::NOT_FOUND,
                    FileFetchError::Changed => StatusCode::CONFLICT,
                    FileFetchError::TooBig => StatusCode::PAYLOAD_TOO_LARGE,
                    FileFetchError::NotAnImage => StatusCode::UNSUPPORTED_MEDIA_TYPE,
                };
                Err(ApiError(status, f.to_string()))
            }
            None => Err(e.into()),
        },
    }
}

async fn devices(
    State(hub): State<Arc<Hub>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
) -> Result<axum::Json<Vec<DeviceView>>, ApiError> {
    authenticate(&hub, &method, &uri, &headers, b"")?;
    let online = lock(&hub.online).clone();
    Ok(axum::Json(
        hub.engine
            .db
            .devices()?
            .into_iter()
            .filter(|d| d.revoked_at.is_none())
            .map(|d| {
                let on = d.is_self || online.get(&d.id).is_some_and(|n| *n > 0);
                DeviceView::from_row(d, on)
            })
            .collect(),
    ))
}

async fn unpair_me(
    State(hub): State<Arc<Hub>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let device = authenticate(&hub, &method, &uri, &headers, b"")?;
    if hub.engine.db.revoke_device(&device, now_millis())? {
        let _ = hub.tx.send(HubMsg::Revoked(device));
        let _ = hub.notices.send(SyncNotice::StatusChanged);
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn stream(
    State(hub): State<Arc<Hub>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    Query(q): Query<SinceQuery>,
    ws: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    let device = authenticate(&hub, &method, &uri, &headers, b"")?;
    let ws = crate::control_stream::bounded(ws);
    Ok(ws.on_upgrade(move |socket| ws_session(hub, device, q.since, socket)))
}

fn frame(ev: &SeqEnvelope) -> Message {
    let json = serde_json::to_string(&StreamFrame {
        t: "event".into(),
        ev: ev.clone(),
    })
    .unwrap_or_default();
    Message::Text(json.into())
}

async fn send_backlog(hub: &Hub, device: &str, socket: &mut WebSocket, last: &mut i64) -> bool {
    loop {
        let (engine, id, since) = (hub.engine.clone(), device.to_owned(), *last);
        let page = match tokio::task::spawn_blocking(move || {
            anyhow::ensure!(!engine.db.is_revoked(&id)?, "device revoked");
            engine.shared_page(Some(&id), since, 200)
        })
        .await
        {
            Ok(Ok(p)) => p,
            _ => return false,
        };
        if page.is_empty() {
            return true;
        }
        for ev in &page {
            if socket.send(frame(ev)).await.is_err() {
                return false;
            }
            *last = ev.seq;
        }
    }
}

async fn ws_session(hub: Arc<Hub>, device: String, since: i64, mut socket: WebSocket) {
    let mut rx = hub.tx.subscribe();
    *lock(&hub.online).entry(device.clone()).or_insert(0) += 1;
    let _ = hub.notices.send(SyncNotice::StatusChanged);
    tracing::info!(device = %device, since, "device connected");

    let mut last = since;
    let mut revoked = false;
    let mut stop = hub.stop.clone();
    let mut ping = tokio::time::interval(PING_EVERY);
    let mut check = tokio::time::interval(REVOKE_CHECK_EVERY);
    if send_backlog(&hub, &device, &mut socket, &mut last).await {
        loop {
            tokio::select! {
                msg = rx.recv() => match msg {
                    Ok(HubMsg::Event(seq)) => {
                        // Notifications can race. Always read durable rows in
                        // sequence order using this device's enrollment scope.
                        if seq > last && !send_backlog(&hub, &device, &mut socket, &mut last).await {
                            break;
                        }
                    }
                    Ok(HubMsg::Revoked(id)) if id == device => {
                        revoked = true;
                        break;
                    }
                    Ok(HubMsg::Revoked(_)) => {}
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        if !send_backlog(&hub, &device, &mut socket, &mut last).await {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                },
                incoming = socket.recv() => match incoming {
                    None | Some(Err(_)) | Some(Ok(Message::Close(_))) => break,
                    Some(Ok(Message::Binary(packet))) if packet.len() <= 128
                        && crate::manual_space(&hub.engine.space.space_id) => {
                        if let Ok(id) = hub.engine.keys.events.open_packed(crate::wire::RECEIPT_CONTEXT, &packet)
                            && lock(&hub.transfers).confirm(&id, now_millis())
                        {
                            let _ = hub.notices.send(SyncNotice::StatusChanged);
                        }
                    }
                    Some(Ok(_)) => {}
                },
                _ = ping.tick() => {
                    if socket.send(Message::Ping(Bytes::new())).await.is_err() {
                        break;
                    }
                    let _ = hub.engine.db.touch_device(&device, now_millis());
                }
                _ = check.tick() => {
                    if hub.engine.db.is_revoked(&device).unwrap_or(false) {
                        revoked = true;
                        break;
                    }
                }
                _ = crate::engine::stopped(&mut stop) => break,
            }
        }
    }
    // Tell a revoked device why, so it stops retrying at once.
    let close = revoked.then(|| axum::extract::ws::CloseFrame {
        code: REVOKED_CLOSE_CODE,
        reason: "revoked".into(),
    });
    let _ = socket.send(Message::Close(close)).await;
    {
        let mut online = lock(&hub.online);
        if let Some(n) = online.get_mut(&device) {
            *n = n.saturating_sub(1);
        }
    }
    let _ = hub.engine.db.touch_device(&device, now_millis());
    let _ = hub.notices.send(SyncNotice::StatusChanged);
    tracing::info!(device = %device, "device disconnected");
}

#[cfg(test)]
mod tests {
    #[test]
    fn property_only_live_selected_sends_can_be_confirmed_once() {
        // 0515612: exercise reordered receipts on both sides of the queue
        // capacity and expiry boundaries, including a backwards clock.
        const DAY: i64 = 86_400_000;
        for count in 1..=64i64 {
            for elapsed in [-1, 0, DAY - 1, DAY, DAY + 1] {
                let mut list = super::Transfers::default();
                for seq in 0..count {
                    list.queue(seq, format!("event-{seq}"), 100);
                }
                for index in 0..67 {
                    let seq = (index * 19 + count) % 67;
                    let id = format!("event-{seq}");
                    let eligible =
                        (count - 32..count).contains(&seq) && (0..DAY).contains(&elapsed);
                    assert_eq!(
                        list.confirm(id.as_bytes(), 100 + elapsed),
                        eligible,
                        "count {count}, elapsed {elapsed}, seq {seq}"
                    );
                    assert!(!list.confirm(id.as_bytes(), 100 + elapsed));
                }
                assert!(list.0.iter().all(|row| row.stored));
            }
        }
    }

    #[test]
    fn confirmations_are_short_lived_bounded_and_idempotent() {
        let mut list = super::Transfers::default();
        for i in 0..33 {
            list.queue(i, format!("event-{i}"), 10);
        }
        assert_eq!(list.0.len(), 32);
        assert!(!list.confirm(b"event-0", 11));
        assert!(list.confirm(b"event-32", 11));
        assert!(!list.confirm(b"event-32", 11));
        assert!(!serde_json::to_string(&list.0).unwrap().contains("event-"));
        assert!(!list.confirm(b"event-31", 86_400_010));
        assert!(list.0.is_empty());
    }

    use super::*;

    #[test]
    fn lan_ranges() {
        for ip in [
            "127.0.0.1",
            "192.168.1.2",
            "10.1.2.3",
            "172.16.0.1",
            "100.100.1.1",
            "::1",
            "fe80::1",
            "fd00::1",
            "::ffff:192.168.0.1",
        ] {
            assert!(is_lan(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["8.8.8.8", "172.32.0.1", "2001:db8::1", "::ffff:1.1.1.1"] {
            assert!(!is_lan(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn property_staging_preserves_expected_blobs_within_budget() {
        let dir = std::env::temp_dir().join(format!("ct-budget-{}", ulid::Ulid::generate()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("pending"), [0; 10]).unwrap();
        for age in [i64::MIN, 0, ORPHAN_AFTER_MS, ORPHAN_AFTER_MS + 1] {
            for size in [0, 9, 10, 11, 15, 16, u64::MAX] {
                let orphan = dir.join("unused");
                std::fs::write(&orphan, [0; 5]).unwrap();
                let at = orphan
                    .metadata()
                    .unwrap()
                    .modified()
                    .unwrap()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_millis() as i64;
                let fits = make_room(&dir, "new", size, at + age, 25, |id| id == "pending");
                assert_eq!(fits, size <= if age > ORPHAN_AFTER_MS { 15 } else { 10 });
                assert!(dir.join("pending").is_file());
                assert_eq!(orphan.exists(), size <= 10 || age <= ORPHAN_AFTER_MS);
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn staged_uploads_are_bounded() {
        let dir = std::env::temp_dir().join(format!("clipd-stage-{}", ulid::Ulid::generate()));
        std::fs::create_dir_all(&dir).unwrap();
        for id in ["orphan", "expected"] {
            std::fs::write(dir.join(id), [0u8; 600]).unwrap();
        }
        let now = now_millis();
        let waiting = |id: &str| id == "expected";
        // Fits under the cap: nothing is touched.
        assert!(make_room(&dir, "new", 100, now, 2000, waiting));
        // Over the cap while both are fresh: refused, nothing deleted.
        assert!(!make_room(&dir, "new", 1000, now, 2000, waiting));
        assert!(dir.join("orphan").exists());
        // Replacing an id doesn't count its old copy.
        assert!(make_room(&dir, "orphan", 1000, now, 2000, waiting));
        // An hour on: the orphan goes, the one a clip is waiting for stays.
        let later = now + ORPHAN_AFTER_MS + 60_000;
        assert!(make_room(&dir, "new", 1000, later, 2000, waiting));
        assert!(!dir.join("orphan").exists() && dir.join("expected").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pairing_limits_ipv6_by_prefix() {
        let a: IpAddr = "fd00:1:2:3:aaaa::1".parse().unwrap();
        let b: IpAddr = "fd00:1:2:3:bbbb::9".parse().unwrap();
        assert_eq!(limit_key(a), limit_key(b));
        let v4: IpAddr = "::ffff:192.168.1.4".parse().unwrap();
        assert_eq!(limit_key(v4), "192.168.1.4".parse::<IpAddr>().unwrap());
    }

    #[test]
    fn qr_renders() {
        let uri = "cliptrail://pair?v=1&h=192.168.1.2:47821&k=AAAA&s=BBBB&n=PC";
        assert!(qr_svg(uri).starts_with("<?xml"));
        assert!(qr_terminal(uri).lines().count() > 10);
    }
}
