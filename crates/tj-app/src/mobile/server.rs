//! Pure-std HTTP/1.1 + SSE server for the mobile navigator.
//!
//! Binds only when [`MobileServerHandle::start`] is called (`0.0.0.0:48620`, falling back to an
//! ephemeral port), serves the embedded PWA assets via `include_str!`, and implements the frozen
//! §2.3 protocol: token pairing, single-controller takeover, header/query session auth, audio ring
//! buffer for `/api/audio/<seq>.wav`, 10 Hz SSE state/audio/themes events, and the 6 s heartbeat
//! watchdog that falls back to PC audio.

#![allow(dead_code)]

use std::collections::{BTreeMap, VecDeque};
use std::fmt::Write as _;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{bounded, Receiver, RecvTimeoutError, Sender, TrySendError};
use tj_audio::{AudioCommand, RemoteAudioClip, RemoteAudioEvent, VoiceOutput};
use tj_core::{ClipId, MobileAudioTarget, UiViewModel};

use crate::config_store::AppConfigStore;
use crate::win32::net_if::{enumerate_lan_interfaces, select_preferred_lan_ip, LanInterface};

use super::protocol::{
    audio_event_json, error_json, ok_json, pair_response_json, parse_json, state_json, themes_json,
    JsonValue,
};
use super::themes::{load_all_themes, MobileThemePack};

/// Default listening port for the mobile navigator LAN server.
pub const DEFAULT_MOBILE_PORT: u16 = 48620;

const MAX_HEADER_BYTES: usize = 8 * 1024;
const MAX_BODY_BYTES: usize = 16 * 1024;
const READ_TIMEOUT_TOTAL: Duration = Duration::from_secs(5);
const MAX_WORKERS: usize = 12;
const MAX_SSE_SUBSCRIBERS: usize = 3;
const AUDIO_RING_CAPACITY: usize = 8;
const SSE_REPLAY_MAX_AGE: Duration = Duration::from_secs(4);
const SSE_PING_INTERVAL: Duration = Duration::from_secs(3);
const SSE_STATE_TICK: Duration = Duration::from_millis(100);
const SSE_STATE_KEEPALIVE: Duration = Duration::from_secs(5);
const SSE_WRITE_TIMEOUT: Duration = Duration::from_millis(500);
const DEFAULT_HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(8);
const DEFAULT_WATCHDOG_INTERVAL: Duration = Duration::from_secs(1);
const MAX_DISPLACED_CLIENTS: usize = 16;

/// Runtime connection state exposed in SSE `mobile.connection` and desktop snapshots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MobileConnectionState {
    Waiting,
    Connected,
    Fallback,
}

impl MobileConnectionState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Connected => "connected",
            Self::Fallback => "fallback",
        }
    }
}

/// Desktop-facing notifications emitted by the mobile server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MobileDesktopEvent {
    ClientPaired,
    ClientDisplaced,
    ConnectionChanged(MobileConnectionState),
    WatchdogFallback,
    AudioRestored,
    AudioTargetChanged(MobileAudioTarget),
    SettingsChanged,
    ThemesReloaded,
}

/// Snapshot of the mobile server status for the desktop chooser / tray / lite HUD.
#[derive(Debug, Clone, PartialEq)]
pub struct MobileUiSnapshot {
    pub pairing_token: String,
    pub pairing_url: String,
    pub port: u16,
    pub bound_addr: SocketAddr,
    pub interfaces: Vec<LanInterface>,
    pub selected_ip: Option<Ipv4Addr>,
    pub preferred_lan_ip: Option<String>,
    pub connection: MobileConnectionState,
    pub clients_connected: usize,
    pub audio_unlocked: bool,
    pub audio_target: MobileAudioTarget,
    pub effective_audio_target: MobileAudioTarget,
    pub session_active: bool,
    pub last_heartbeat_age_ms: Option<u64>,
    pub external_theme_count: usize,
    pub revision: u64,
}

/// Construction parameters for [`MobileServerHandle::start`].
#[derive(Clone)]
pub struct MobileServerParams {
    pub config_store: AppConfigStore,
    pub audio: Arc<dyn VoiceOutput>,
    pub view_model: Arc<RwLock<UiViewModel>>,
    pub themes_dir: PathBuf,
    pub is_replay: bool,
    /// Override bind address (tests use `127.0.0.1:0`; production leaves `None` for `0.0.0.0:48620`).
    pub bind_addr: Option<SocketAddr>,
    pub heartbeat_timeout: Duration,
    pub watchdog_interval: Duration,
    pub on_desktop_event: Option<Arc<dyn Fn(MobileDesktopEvent) + Send + Sync>>,
}

impl MobileServerParams {
    pub fn new(
        config_store: AppConfigStore,
        audio: Arc<dyn VoiceOutput>,
        view_model: Arc<RwLock<UiViewModel>>,
        themes_dir: PathBuf,
        is_replay: bool,
    ) -> Self {
        Self {
            config_store,
            audio,
            view_model,
            themes_dir,
            is_replay,
            bind_addr: None,
            heartbeat_timeout: DEFAULT_HEARTBEAT_TIMEOUT,
            watchdog_interval: DEFAULT_WATCHDOG_INTERVAL,
            on_desktop_event: None,
        }
    }

    pub fn with_bind_addr(mut self, addr: SocketAddr) -> Self {
        self.bind_addr = Some(addr);
        self
    }

    pub fn with_heartbeat_timeout(mut self, timeout: Duration) -> Self {
        self.heartbeat_timeout = timeout;
        self
    }

    pub fn with_watchdog_interval(mut self, interval: Duration) -> Self {
        self.watchdog_interval = interval;
        self
    }

    pub fn with_desktop_callback(
        mut self,
        callback: Arc<dyn Fn(MobileDesktopEvent) + Send + Sync>,
    ) -> Self {
        self.on_desktop_event = Some(callback);
        self
    }
}

/// Handle to the running mobile LAN server. Dropping it shuts the server down cleanly.
pub struct MobileServerHandle {
    shared: Arc<ServerShared>,
    shutdown_done: AtomicBool,
}

impl MobileServerHandle {
    /// Binds the listener, registers the remote audio sink, and starts all background threads.
    pub fn start(params: MobileServerParams) -> std::io::Result<Self> {
        let listener = match params.bind_addr {
            Some(addr) => TcpListener::bind(addr)?,
            None => match TcpListener::bind((Ipv4Addr::UNSPECIFIED, DEFAULT_MOBILE_PORT)) {
                Ok(listener) => listener,
                Err(err) => {
                    tracing::warn!(
                        %err,
                        port = DEFAULT_MOBILE_PORT,
                        "mobile server default port unavailable; falling back to ephemeral port"
                    );
                    TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0))?
                }
            },
        };
        let bound_addr = listener.local_addr()?;
        let interfaces = enumerate_lan_interfaces();
        let themes = load_all_themes(&params.themes_dir);
        let pairing_token = random_hex(16);
        let (remote_tx, remote_rx) = bounded::<RemoteAudioEvent>(32);

        let shared = Arc::new(ServerShared {
            config_store: params.config_store,
            audio: Arc::clone(&params.audio),
            view_model: params.view_model,
            themes_dir: params.themes_dir,
            is_replay: params.is_replay,
            pairing_token,
            bound_addr,
            remote_tx,
            interfaces: Mutex::new(interfaces),
            stop: AtomicBool::new(false),
            routing_lock: Mutex::new(()),
            state: Mutex::new(ServerCore {
                session: None,
                audio_target: MobileAudioTarget::Phone,
                revision: 0,
                displaced_client_ids: VecDeque::new(),
            }),
            themes: RwLock::new(themes),
            subscribers: Mutex::new(Vec::new()),
            ring: Mutex::new(AudioRing {
                clips: VecDeque::new(),
            }),
            active_workers: AtomicUsize::new(0),
            active_streams: Mutex::new(BTreeMap::new()),
            threads: Mutex::new(Vec::new()),
            heartbeat_timeout: params.heartbeat_timeout,
            watchdog_interval: params.watchdog_interval,
            desktop_cb: params.on_desktop_event,
            update_subs: Mutex::new(Vec::new()),
        });

        let accept_shared = Arc::clone(&shared);
        let accept_handle = thread::Builder::new()
            .name("tj-mobile-accept".to_string())
            .spawn(move || accept_loop(accept_shared, listener));
        let watchdog_shared = Arc::clone(&shared);
        let watchdog_handle = thread::Builder::new()
            .name("tj-mobile-watchdog".to_string())
            .spawn(move || watchdog_loop(watchdog_shared));
        let audio_shared = Arc::clone(&shared);
        let audio_handle = thread::Builder::new()
            .name("tj-mobile-audio".to_string())
            .spawn(move || audio_pump_loop(audio_shared, remote_rx));

        match (accept_handle, watchdog_handle, audio_handle) {
            (Ok(a), Ok(w), Ok(au)) => {
                let mut threads = shared.threads.lock().unwrap_or_else(|e| e.into_inner());
                threads.push(a);
                threads.push(w);
                threads.push(au);
            }
            (a, w, au) => {
                shared.stop.store(true, Ordering::SeqCst);
                let wake_ip = wake_ip_for(bound_addr);
                let _ = TcpStream::connect_timeout(
                    &SocketAddr::new(wake_ip, bound_addr.port()),
                    Duration::from_millis(100),
                );
                for handle in [a.ok(), w.ok(), au.ok()].into_iter().flatten() {
                    let _ = handle.join();
                }
                params.audio.send_command(AudioCommand::SetRemoteRouting {
                    remote_sink: None,
                    local_suppressed: false,
                });
                return Err(std::io::Error::other(
                    "failed to spawn mobile server background thread",
                ));
            }
        }

        Ok(Self {
            shared,
            shutdown_done: AtomicBool::new(false),
        })
    }

    /// Stops the listener, disconnects SSE clients, joins all threads (< 500 ms), and clears the
    /// remote audio sink + local output suppression. Idempotent.
    pub fn shutdown(&self) {
        if self.shutdown_done.swap(true, Ordering::SeqCst) {
            return;
        }
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.shutdown_active_streams();
        // Wake blocking accept().
        let wake_ip = wake_ip_for(self.shared.bound_addr);
        let port = self.shared.bound_addr.port();
        let _ = TcpStream::connect_timeout(
            &SocketAddr::new(wake_ip, port),
            Duration::from_millis(150),
        );
        self.shared.shutdown_sse();
        {
            let _routing = self
                .shared
                .routing_lock
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            {
                let mut state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
                state.session = None;
                state.revision = state.revision.wrapping_add(1);
            }
            self.shared
                .audio
                .send_command(AudioCommand::SetRemoteRouting {
                    remote_sink: None,
                    local_suppressed: false,
                });
        }

        let deadline = Instant::now() + Duration::from_millis(450);
        loop {
            let handles: Vec<JoinHandle<()>> = {
                let mut guard = self.shared.threads.lock().unwrap_or_else(|e| e.into_inner());
                std::mem::take(&mut *guard)
            };
            if handles.is_empty() {
                break;
            }
            for handle in handles {
                let _ = handle.join();
            }
            let empty = self
                .shared
                .threads
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_empty();
            if empty || Instant::now() >= deadline {
                break;
            }
        }

        self.shared.publish_snapshot();
    }

    /// Actual bound TCP port.
    pub fn port(&self) -> u16 {
        self.shared.bound_addr.port()
    }

    /// Actual bound socket address.
    pub fn bound_addr(&self) -> SocketAddr {
        self.shared.bound_addr
    }

    pub fn is_running(&self) -> bool {
        !self.shared.stop.load(Ordering::SeqCst)
    }

    /// Current pairing/status snapshot (includes pairing token for desktop QR rendering; never log it).
    pub fn snapshot(&self) -> MobileUiSnapshot {
        self.shared.snapshot()
    }

    pub fn pairing_token(&self) -> String {
        self.shared.pairing_token.clone()
    }

    /// LAN pairing URL (`http://<lan_ip>:<port>/?t=<pairing_token>`).
    pub fn pairing_url(&self) -> String {
        self.shared.snapshot().pairing_url
    }

    /// Subscribes to status snapshot changes (initial snapshot delivered immediately).
    pub fn subscribe_updates(&self) -> Receiver<MobileUiSnapshot> {
        let (tx, rx) = bounded::<MobileUiSnapshot>(16);
        let _ = tx.try_send(self.shared.snapshot());
        self.shared
            .update_subs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(tx);
        rx
    }

    /// Re-scans `themes_dir` for external theme packs and pushes the updated list to clients.
    pub fn refresh_themes(&self) {
        self.shared.refresh_themes();
    }

    /// Re-enumerates active LAN interfaces and refreshes the pairing snapshot.
    pub fn refresh_interfaces(&self) {
        self.shared.refresh_interfaces();
    }

    /// Shared single-writer config store.
    pub fn config_store(&self) -> AppConfigStore {
        self.shared.config_store.clone()
    }

    /// Shared audio command sink.
    pub fn audio(&self) -> Arc<dyn VoiceOutput> {
        Arc::clone(&self.shared.audio)
    }

    /// Shared `UiViewModel` lock.
    pub fn view_model(&self) -> Arc<RwLock<UiViewModel>> {
        Arc::clone(&self.shared.view_model)
    }

    /// Latest `UiViewModel` snapshot.
    pub fn view_model_snapshot(&self) -> UiViewModel {
        self.shared
            .view_model
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

impl Drop for MobileServerHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

// ---------------------------------------------------------------------------
// Shared state
// ---------------------------------------------------------------------------

struct Session {
    session_key: String,
    client_id: String,
    last_heartbeat: Instant,
    audio_unlocked: bool,
    connection: MobileConnectionState,
}

struct ServerCore {
    session: Option<Session>,
    audio_target: MobileAudioTarget,
    revision: u64,
    displaced_client_ids: VecDeque<String>,
}

struct StoredClip {
    clip: Arc<RemoteAudioClip>,
    received_at: Instant,
}

struct AudioRing {
    clips: VecDeque<StoredClip>,
}

#[derive(Clone)]
enum SsePush {
    Audio(Arc<RemoteAudioClip>),
    Clear { hard: bool },
    Themes,
    Displaced,
    Shutdown,
}

struct SseSubscriber {
    id: u64,
    session_key: String,
    tx: Sender<SsePush>,
}

struct ServerShared {
    config_store: AppConfigStore,
    audio: Arc<dyn VoiceOutput>,
    view_model: Arc<RwLock<UiViewModel>>,
    themes_dir: PathBuf,
    is_replay: bool,
    pairing_token: String,
    bound_addr: SocketAddr,
    remote_tx: Sender<RemoteAudioEvent>,
    interfaces: Mutex<Vec<LanInterface>>,
    stop: AtomicBool,
    /// Serializes `SetRemoteRouting` transitions against `shutdown()`.
    /// Lock ordering invariant: ALWAYS acquire `routing_lock` before `state`.
    routing_lock: Mutex<()>,
    state: Mutex<ServerCore>,
    themes: RwLock<Vec<MobileThemePack>>,
    subscribers: Mutex<Vec<SseSubscriber>>,
    ring: Mutex<AudioRing>,
    active_workers: AtomicUsize,
    active_streams: Mutex<BTreeMap<u64, TcpStream>>,
    threads: Mutex<Vec<JoinHandle<()>>>,
    heartbeat_timeout: Duration,
    watchdog_interval: Duration,
    desktop_cb: Option<Arc<dyn Fn(MobileDesktopEvent) + Send + Sync>>,
    update_subs: Mutex<Vec<Sender<MobileUiSnapshot>>>,
}

static SSE_SUBSCRIBER_ID: AtomicU64 = AtomicU64::new(1);
static ACTIVE_STREAM_ID: AtomicU64 = AtomicU64::new(1);

fn wake_ip_for(bound_addr: SocketAddr) -> IpAddr {
    if bound_addr.ip().is_unspecified() {
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    } else {
        bound_addr.ip()
    }
}

fn effective_target(
    target: MobileAudioTarget,
    connection: MobileConnectionState,
    audio_unlocked: bool,
) -> MobileAudioTarget {
    if target == MobileAudioTarget::Phone
        && connection == MobileConnectionState::Connected
        && audio_unlocked
    {
        MobileAudioTarget::Phone
    } else {
        MobileAudioTarget::Pc
    }
}

impl ServerShared {
    fn desktop_event(&self, event: MobileDesktopEvent) {
        if let Some(cb) = &self.desktop_cb {
            cb(event);
        }
    }

    fn audio_target(&self) -> MobileAudioTarget {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .audio_target
    }

    fn themes_snapshot(&self) -> Vec<MobileThemePack> {
        self.themes
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn refresh_themes(&self) {
        let themes = load_all_themes(&self.themes_dir);
        *self.themes.write().unwrap_or_else(|e| e.into_inner()) = themes;
        self.broadcast_all(|_| Some(SsePush::Themes));
        self.desktop_event(MobileDesktopEvent::ThemesReloaded);
        self.publish_snapshot();
    }

    fn refresh_interfaces(&self) {
        let interfaces = enumerate_lan_interfaces();
        *self.interfaces.lock().unwrap_or_else(|e| e.into_inner()) = interfaces;
        self.publish_snapshot();
    }

    fn snapshot(&self) -> MobileUiSnapshot {
        let cfg = self.config_store.snapshot();
        let preferred = cfg.mobile.preferred_lan_ip.clone();
        let interfaces = self
            .interfaces
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let selected_ip = select_preferred_lan_ip(&interfaces, preferred.as_deref());
        let (connection, audio_target, audio_unlocked, session_active, last_age, revision) = {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let audio_target = state.audio_target;
            let revision = state.revision;
            match &state.session {
                Some(session) => (
                    session.connection,
                    audio_target,
                    session.audio_unlocked,
                    true,
                    Some(session.last_heartbeat.elapsed().as_millis() as u64),
                    revision,
                ),
                None => (
                    MobileConnectionState::Waiting,
                    audio_target,
                    false,
                    false,
                    None,
                    revision,
                ),
            }
        };
        let effective_audio_target = effective_target(audio_target, connection, audio_unlocked);
        let external_theme_count = self
            .themes
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|t| !t.builtin)
            .count();
        let port = self.bound_addr.port();
        let selected_for_url = selected_ip.unwrap_or(Ipv4Addr::LOCALHOST);
        let pairing_url = format!(
            "http://{}:{}/?t={}",
            selected_for_url, port, self.pairing_token
        );
        MobileUiSnapshot {
            pairing_token: self.pairing_token.clone(),
            pairing_url,
            port,
            bound_addr: self.bound_addr,
            interfaces,
            selected_ip,
            preferred_lan_ip: preferred,
            connection,
            clients_connected: usize::from(session_active),
            audio_unlocked,
            audio_target,
            effective_audio_target,
            session_active,
            last_heartbeat_age_ms: last_age,
            external_theme_count,
            revision,
        }
    }

    fn publish_snapshot(&self) {
        let snapshot = self.snapshot();
        let mut subs = self
            .update_subs
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        subs.retain(|tx| !matches!(tx.try_send(snapshot.clone()), Err(TrySendError::Disconnected(_))));
    }

    fn touch_revision(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.revision = state.revision.wrapping_add(1);
    }

    fn current_session_key(&self) -> Option<String> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .session
            .as_ref()
            .map(|s| s.session_key.clone())
    }

    fn is_current_session(&self, candidate: &str) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .session
            .as_ref()
            .is_some_and(|s| constant_time_eq(s.session_key.as_bytes(), candidate.as_bytes()))
    }

    fn authenticate(&self, req: &HttpRequest) -> Option<String> {
        let candidate = req
            .headers
            .get("x-apbu-session")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| req.query.get("s").cloned().filter(|s| !s.is_empty()))?;
        if self.is_current_session(&candidate) {
            Some(candidate)
        } else {
            None
        }
    }

    fn is_phone_routed(&self) -> bool {
        if self.stop.load(Ordering::SeqCst) {
            return false;
        }
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.session.as_ref().is_some_and(|session| {
            effective_target(state.audio_target, session.connection, session.audio_unlocked)
                == MobileAudioTarget::Phone
        })
    }

    fn sync_audio_routing(&self) {
        let _routing = self.routing_lock.lock().unwrap_or_else(|e| e.into_inner());
        let route_to_phone = self.is_phone_routed();
        let remote_sink = route_to_phone.then(|| self.remote_tx.clone());
        self.audio.send_command(AudioCommand::SetRemoteRouting {
            remote_sink,
            local_suppressed: route_to_phone,
        });
    }

    fn register_stream(&self, stream: &TcpStream) -> Option<u64> {
        let id = ACTIVE_STREAM_ID.fetch_add(1, Ordering::Relaxed);
        let cloned = stream.try_clone().ok();
        let mut guard = self
            .active_streams
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if self.stop.load(Ordering::SeqCst) {
            return None;
        }
        if let Some(cloned) = cloned {
            guard.insert(id, cloned);
        }
        Some(id)
    }

    fn unregister_stream(&self, id: u64) {
        self.active_streams
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&id);
    }

    fn shutdown_active_streams(&self) {
        let drained: Vec<TcpStream> = {
            let guard = self
                .active_streams
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            guard.values().filter_map(|s| s.try_clone().ok()).collect::<Vec<_>>()
        };
        self.active_streams
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        for stream in drained {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    fn handle_pair(&self, client_id: String, repair: bool) -> Result<String, &'static str> {
        let session_key = random_hex(32);
        let (old_key, displaced_other) = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if repair
                && state
                    .displaced_client_ids
                    .iter()
                    .any(|id| id == &client_id)
            {
                return Err("displaced");
            }
            if !repair {
                state.displaced_client_ids.retain(|id| id != &client_id);
            }
            let prev = state.session.as_ref().map(|s| {
                (s.session_key.clone(), s.client_id.clone())
            });
            let (old_key, displaced_other) = match prev {
                Some((old_k, old_cid)) => {
                    let same_client = old_cid == client_id;
                    if !same_client {
                        state.displaced_client_ids.retain(|id| id != &old_cid);
                        state.displaced_client_ids.push_back(old_cid);
                        while state.displaced_client_ids.len() > MAX_DISPLACED_CLIENTS {
                            state.displaced_client_ids.pop_front();
                        }
                    }
                    (Some(old_k), !same_client || !repair)
                }
                None => (None, false),
            };
            state.session = Some(Session {
                session_key: session_key.clone(),
                client_id,
                last_heartbeat: Instant::now(),
                audio_unlocked: false,
                connection: MobileConnectionState::Connected,
            });
            state.revision = state.revision.wrapping_add(1);
            (old_key, displaced_other)
        };
        tracing::info!(repair, "mobile client paired");
        if let Some(old_key) = old_key {
            if displaced_other {
                self.send_displaced(&old_key);
                self.desktop_event(MobileDesktopEvent::ClientDisplaced);
            } else {
                // Self-repair of the same client closes previous SSE without firing ClientDisplaced.
                let mut subs = self
                    .subscribers
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                subs.retain(|sub| {
                    if sub.session_key == old_key {
                        let _ = sub.tx.try_send(SsePush::Shutdown);
                        false
                    } else {
                        true
                    }
                });
            }
        }
        // New controller starts locked: disable remote sink and keep PC audio audible until unlocked.
        self.sync_audio_routing();
        self.desktop_event(MobileDesktopEvent::ClientPaired);
        self.desktop_event(MobileDesktopEvent::ConnectionChanged(
            MobileConnectionState::Connected,
        ));
        self.publish_snapshot();
        Ok(session_key)
    }

    fn handle_audio_unlock(&self, session_key: &str) -> bool {
        let (target, was_fallback) = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let target = state.audio_target;
            let Some(session) = state.session.as_mut() else {
                return false;
            };
            if !constant_time_eq(session.session_key.as_bytes(), session_key.as_bytes()) {
                return false;
            }
            let was_fallback = session.connection == MobileConnectionState::Fallback;
            session.audio_unlocked = true;
            session.last_heartbeat = Instant::now();
            session.connection = MobileConnectionState::Connected;
            state.revision = state.revision.wrapping_add(1);
            (target, was_fallback)
        };
        self.sync_audio_routing();
        let force_local = target != MobileAudioTarget::Phone;
        self.audio.send_command(AudioCommand::PlaySystemClip {
            clip: ClipId::MobileNavConnected,
            force_local,
        });
        if was_fallback {
            self.desktop_event(MobileDesktopEvent::AudioRestored);
        }
        self.desktop_event(MobileDesktopEvent::ConnectionChanged(
            MobileConnectionState::Connected,
        ));
        self.publish_snapshot();
        true
    }

    fn handle_heartbeat(&self, session_key: &str, audio_unlocked: Option<bool>) -> bool {
        let mut routing_changed = false;
        let mut connection_changed = false;
        let mut reconnected_from_fallback = false;
        {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let target = state.audio_target;
            let Some(session) = state.session.as_mut() else {
                return false;
            };
            if !constant_time_eq(session.session_key.as_bytes(), session_key.as_bytes()) {
                return false;
            }
            session.last_heartbeat = Instant::now();
            let was_unlocked = session.audio_unlocked;
            if let Some(unlocked) = audio_unlocked {
                session.audio_unlocked = unlocked;
            }
            let was_connection = session.connection;
            if session.connection != MobileConnectionState::Connected {
                session.connection = MobileConnectionState::Connected;
                connection_changed = true;
                reconnected_from_fallback = was_connection == MobileConnectionState::Fallback;
            }
            if target == MobileAudioTarget::Phone
                && ((session.audio_unlocked && (reconnected_from_fallback || !was_unlocked))
                    || (!session.audio_unlocked && was_unlocked))
            {
                routing_changed = true;
            }
            state.revision = state.revision.wrapping_add(1);
        }
        if routing_changed {
            self.sync_audio_routing();
        }
        if reconnected_from_fallback {
            self.desktop_event(MobileDesktopEvent::AudioRestored);
        }
        if connection_changed {
            self.desktop_event(MobileDesktopEvent::ConnectionChanged(
                MobileConnectionState::Connected,
            ));
        }
        self.publish_snapshot();
        true
    }

    fn apply_settings(&self, patch: SettingsPatch) -> bool {
        if self.stop.load(Ordering::SeqCst) {
            return false;
        }
        let SettingsPatch {
            voice_pack,
            tier,
            volume,
            muted,
            audio_target,
            lite_hud_enabled,
            theme_id,
            custom_accent,
            custom_route_color,
            aircraft_icon,
        } = patch;
        let has_config_changes = voice_pack.is_some()
            || tier.is_some()
            || volume.is_some()
            || muted.is_some()
            || lite_hud_enabled.is_some()
            || theme_id.is_some()
            || custom_accent.is_some()
            || custom_route_color.is_some()
            || aircraft_icon.is_some();
        if has_config_changes {
            if self.stop.load(Ordering::SeqCst) {
                return false;
            }
            let debounce = volume.is_some();
            self.config_store.mutate_config(debounce, false, move |cfg| {
                if let Some(pack) = voice_pack {
                    cfg.audio.voice_pack = pack;
                }
                if let Some(tier) = tier {
                    cfg.audio.tier = tier;
                }
                if let Some(volume) = volume {
                    cfg.audio.volume = volume;
                }
                if let Some(muted) = muted {
                    cfg.audio.muted = muted;
                }
                if let Some(enabled) = lite_hud_enabled {
                    cfg.mobile.lite_hud_enabled = enabled;
                }
                if let Some(theme_id) = theme_id {
                    cfg.mobile.theme_id = theme_id;
                }
                if let Some(accent) = custom_accent {
                    cfg.mobile.custom_accent = accent;
                }
                if let Some(route_color) = custom_route_color {
                    cfg.mobile.custom_route_color = route_color;
                }
                if let Some(icon) = aircraft_icon {
                    cfg.mobile.aircraft_icon = icon;
                }
            });
        }
        if let Some(target) = audio_target {
            self.apply_audio_target(target);
        }
        self.touch_revision();
        self.desktop_event(MobileDesktopEvent::SettingsChanged);
        self.publish_snapshot();
        true
    }

    fn apply_audio_target(&self, target: MobileAudioTarget) {
        let now = Instant::now();
        let (changed, phone_fresh) = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if state.audio_target == target {
                (false, false)
            } else {
                state.audio_target = target;
                let mut phone_fresh = false;
                if let Some(session) = state.session.as_mut() {
                    let is_fresh = now.duration_since(session.last_heartbeat) <= self.heartbeat_timeout;
                    if target == MobileAudioTarget::Pc {
                        if is_fresh {
                            session.connection = MobileConnectionState::Connected;
                        }
                    } else if is_fresh {
                        session.connection = MobileConnectionState::Connected;
                        phone_fresh = session.audio_unlocked;
                    } else {
                        session.connection = MobileConnectionState::Fallback;
                    }
                }
                (true, phone_fresh)
            }
        };
        if !changed {
            return;
        }
        self.sync_audio_routing();
        match target {
            MobileAudioTarget::Phone => {
                if phone_fresh {
                    self.audio.send_command(AudioCommand::PlaySystemClip {
                        clip: ClipId::AudioRoutedPhone,
                        force_local: false,
                    });
                } else {
                    self.audio.send_command(AudioCommand::PlaySystemClip {
                        clip: ClipId::AudioRoutedPc,
                        force_local: true,
                    });
                }
            }
            MobileAudioTarget::Pc => {
                self.audio.send_command(AudioCommand::PlaySystemClip {
                    clip: ClipId::AudioRoutedPc,
                    force_local: true,
                });
            }
        }
        self.desktop_event(MobileDesktopEvent::AudioTargetChanged(target));
        self.publish_snapshot();
    }

    fn watchdog_tick(&self) {
        let now = Instant::now();
        let fired_target = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let target = state.audio_target;
            if let Some(session) = state.session.as_mut() {
                if session.connection == MobileConnectionState::Connected
                    && now.duration_since(session.last_heartbeat) > self.heartbeat_timeout
                {
                    session.connection = MobileConnectionState::Fallback;
                    state.revision = state.revision.wrapping_add(1);
                    Some(target)
                } else {
                    None
                }
            } else {
                None
            }
        };
        if let Some(target) = fired_target {
            if target == MobileAudioTarget::Phone {
                tracing::warn!("mobile heartbeat timeout; falling back to PC audio");
                self.sync_audio_routing();
                self.audio.send_command(AudioCommand::PlaySystemClip {
                    clip: ClipId::MobileNavDisconnected,
                    force_local: true,
                });
                self.desktop_event(MobileDesktopEvent::WatchdogFallback);
            } else {
                tracing::warn!("mobile heartbeat timeout while in PC audio mode");
            }
            self.desktop_event(MobileDesktopEvent::ConnectionChanged(
                MobileConnectionState::Fallback,
            ));
            self.publish_snapshot();
        }
    }

    fn publish_audio_clip(&self, clip: RemoteAudioClip) {
        if !self.is_phone_routed() {
            return;
        }
        let clip = Arc::new(clip);
        {
            let mut ring = self.ring.lock().unwrap_or_else(|e| e.into_inner());
            ring.clips.push_back(StoredClip {
                clip: Arc::clone(&clip),
                received_at: Instant::now(),
            });
            while ring.clips.len() > AUDIO_RING_CAPACITY {
                ring.clips.pop_front();
            }
        }
        self.broadcast_all(|_| Some(SsePush::Audio(Arc::clone(&clip))));
    }

    fn publish_audio_clear(&self, hard: bool) {
        if hard {
            let mut ring = self.ring.lock().unwrap_or_else(|e| e.into_inner());
            ring.clips.clear();
        }
        self.broadcast_all(|_| Some(SsePush::Clear { hard }));
    }

    fn recent_clips_after(&self, after_seq: u64) -> Vec<Arc<RemoteAudioClip>> {
        let ring = self.ring.lock().unwrap_or_else(|e| e.into_inner());
        ring.clips
            .iter()
            .filter(|stored| {
                stored.clip.seq > after_seq && stored.received_at.elapsed() <= SSE_REPLAY_MAX_AGE
            })
            .map(|stored| Arc::clone(&stored.clip))
            .collect()
    }

    fn audio_by_seq(&self, seq: u64) -> Option<Arc<RemoteAudioClip>> {
        let ring = self.ring.lock().unwrap_or_else(|e| e.into_inner());
        ring.clips
            .iter()
            .rev()
            .find(|stored| stored.clip.seq == seq)
            .map(|stored| Arc::clone(&stored.clip))
    }

    fn now_playing(&self) -> Option<Arc<RemoteAudioClip>> {
        let ring = self.ring.lock().unwrap_or_else(|e| e.into_inner());
        let latest = ring.clips.back()?;
        let active_window = Duration::from_millis(latest.clip.duration_ms) + Duration::from_millis(500);
        if latest.received_at.elapsed() <= active_window {
            Some(Arc::clone(&latest.clip))
        } else {
            None
        }
    }

    fn build_state_json(&self) -> String {
        let vm = self
            .view_model
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let cfg = self.config_store.snapshot();
        let (connection, audio_target, audio_unlocked) = {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let audio_target = state.audio_target;
            match &state.session {
                Some(session) => (session.connection, audio_target, session.audio_unlocked),
                None => (MobileConnectionState::Waiting, audio_target, false),
            }
        };
        let effective = effective_target(audio_target, connection, audio_unlocked);
        let audio_now_playing = self.audio.status().now_playing.and_then(|np| {
            let active_window = np.duration + Duration::from_millis(500);
            if np.started_at.elapsed() <= active_window {
                Some(Arc::new(RemoteAudioClip {
                    seq: np.seq,
                    clip_id: np.clip_id,
                    priority: np.priority,
                    caption: np.caption,
                    duration_ms: np.duration.as_millis() as u64,
                    interrupt: false,
                    wav_bytes: Arc::from(&[][..]),
                }))
            } else {
                None
            }
        });
        let now_playing = audio_now_playing.or_else(|| {
            if effective == MobileAudioTarget::Phone {
                self.now_playing()
            } else {
                None
            }
        });
        state_json(
            &vm,
            &cfg,
            connection.as_str(),
            audio_target,
            effective,
            audio_unlocked,
            now_playing.as_deref(),
        )
    }

    fn broadcast_all(&self, make_push: impl Fn(&str) -> Option<SsePush>) {
        let mut subs = self
            .subscribers
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        subs.retain(|sub| {
            let Some(push) = make_push(&sub.session_key) else {
                return true;
            };
            !matches!(sub.tx.try_send(push), Err(TrySendError::Disconnected(_)))
        });
    }

    fn send_displaced(&self, old_key: &str) {
        if old_key.is_empty() {
            return;
        }
        let mut subs = self
            .subscribers
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        subs.retain(|sub| {
            if sub.session_key == old_key {
                let _ = sub.tx.try_send(SsePush::Displaced);
                false
            } else {
                true
            }
        });
    }

    fn shutdown_sse(&self) {
        let mut subs = self
            .subscribers
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        for sub in subs.drain(..) {
            let _ = sub.tx.try_send(SsePush::Shutdown);
        }
    }
}

// ---------------------------------------------------------------------------
// Background threads
// ---------------------------------------------------------------------------

struct WorkerSlotGuard {
    active_workers: Arc<ServerShared>,
}

impl Drop for WorkerSlotGuard {
    fn drop(&mut self) {
        self.active_workers
            .active_workers
            .fetch_sub(1, Ordering::SeqCst);
    }
}

fn accept_loop(shared: Arc<ServerShared>, listener: TcpListener) {
    while !shared.stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _peer)) => {
                if shared.stop.load(Ordering::SeqCst) {
                    let _ = stream.shutdown(Shutdown::Both);
                    break;
                }
                let mut threads = shared.threads.lock().unwrap_or_else(|e| e.into_inner());
                threads.retain(|handle| !handle.is_finished());
                if shared.stop.load(Ordering::SeqCst) {
                    let _ = stream.shutdown(Shutdown::Both);
                    break;
                }
                if shared.active_workers.load(Ordering::SeqCst) >= MAX_WORKERS {
                    drop(threads);
                    let mut stream = stream;
                    let _ = stream.set_write_timeout(Some(Duration::from_millis(80)));
                    write_response(
                        &mut stream,
                        503,
                        "application/json; charset=utf-8",
                        &[],
                        error_json("busy").as_bytes(),
                    );
                    continue;
                }
                shared.active_workers.fetch_add(1, Ordering::SeqCst);
                let worker_shared = Arc::clone(&shared);
                let spawn = thread::Builder::new()
                    .name("tj-mobile-http".to_string())
                    .spawn(move || {
                        let _slot = WorkerSlotGuard {
                            active_workers: Arc::clone(&worker_shared),
                        };
                        handle_connection(Arc::clone(&worker_shared), stream);
                    });
                match spawn {
                    Ok(handle) => {
                        threads.push(handle);
                    }
                    Err(err) => {
                        shared.active_workers.fetch_sub(1, Ordering::SeqCst);
                        tracing::warn!(%err, "failed to spawn mobile HTTP worker thread");
                    }
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => {
                if shared.stop.load(Ordering::SeqCst) {
                    break;
                }
                tracing::warn!(%err, "mobile server accept failed");
                thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

fn audio_pump_loop(shared: Arc<ServerShared>, rx: Receiver<RemoteAudioEvent>) {
    while !shared.stop.load(Ordering::SeqCst) {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(RemoteAudioEvent::Clip(clip)) => shared.publish_audio_clip(clip),
            Ok(RemoteAudioEvent::Clear { hard }) => shared.publish_audio_clear(hard),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

fn watchdog_loop(shared: Arc<ServerShared>) {
    while !shared.stop.load(Ordering::SeqCst) {
        let mut waited = Duration::ZERO;
        while waited < shared.watchdog_interval {
            if shared.stop.load(Ordering::SeqCst) {
                return;
            }
            let step = (shared.watchdog_interval - waited).min(Duration::from_millis(50));
            thread::sleep(step);
            waited += step;
        }
        if shared.stop.load(Ordering::SeqCst) {
            return;
        }
        shared.watchdog_tick();
    }
}

// ---------------------------------------------------------------------------
// HTTP parsing / responses
// ---------------------------------------------------------------------------

struct HttpRequest {
    method: String,
    path: String,
    query: BTreeMap<String, String>,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReadError {
    Closed,
    Timeout,
    BadRequest,
    HeaderTooLarge,
    BodyTooLarge,
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn read_http_request(stream: &mut TcpStream, stop: &AtomicBool) -> Result<HttpRequest, ReadError> {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
    let _ = stream.set_write_timeout(Some(SSE_WRITE_TIMEOUT));
    let deadline = Instant::now() + READ_TIMEOUT_TOTAL;
    let mut buf: Vec<u8> = Vec::with_capacity(1024);
    let mut tmp = [0u8; 2048];

    let header_end = loop {
        if let Some(pos) = find_header_end(&buf) {
            break pos;
        }
        if buf.len() > MAX_HEADER_BYTES {
            return Err(ReadError::HeaderTooLarge);
        }
        if stop.load(Ordering::SeqCst) {
            return Err(ReadError::Closed);
        }
        if Instant::now() >= deadline {
            return Err(ReadError::Timeout);
        }
        match stream.read(&mut tmp) {
            Ok(0) => return Err(ReadError::Closed),
            Ok(n) => {
                buf.extend_from_slice(&tmp[..n]);
                if buf.len() > MAX_HEADER_BYTES && find_header_end(&buf).is_none() {
                    return Err(ReadError::HeaderTooLarge);
                }
            }
            Err(err)
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => return Err(ReadError::Closed),
        }
    };
    if header_end > MAX_HEADER_BYTES {
        return Err(ReadError::HeaderTooLarge);
    }

    let head = String::from_utf8_lossy(&buf[..header_end]).into_owned();
    let mut lines = head.split("\r\n");
    let request_line = lines.next().ok_or(ReadError::BadRequest)?;
    let mut parts = request_line.split_whitespace();
    let method = parts
        .next()
        .filter(|s| !s.is_empty())
        .ok_or(ReadError::BadRequest)?
        .to_string();
    let target = parts
        .next()
        .filter(|s| !s.is_empty())
        .ok_or(ReadError::BadRequest)?;
    let version = parts.next().unwrap_or("");
    if !version.starts_with("HTTP/1.") {
        return Err(ReadError::BadRequest);
    }
    let (path, query) = parse_target(target);

    let mut headers = BTreeMap::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let Some((name, value)) = line.split_once(':') else {
            return Err(ReadError::BadRequest);
        };
        headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
    }
    if headers.contains_key("transfer-encoding") {
        return Err(ReadError::BadRequest);
    }
    let content_length = match headers.get("content-length") {
        Some(raw) => raw.parse::<usize>().map_err(|_| ReadError::BadRequest)?,
        None => 0,
    };
    if content_length > MAX_BODY_BYTES {
        return Err(ReadError::BodyTooLarge);
    }

    let body_start = header_end + 4;
    let mut body = buf
        .get(body_start..)
        .map(|slice| slice.to_vec())
        .unwrap_or_default();
    if body.len() > MAX_BODY_BYTES {
        return Err(ReadError::BodyTooLarge);
    }
    while body.len() < content_length {
        if stop.load(Ordering::SeqCst) {
            return Err(ReadError::Closed);
        }
        if Instant::now() >= deadline {
            return Err(ReadError::Timeout);
        }
        match stream.read(&mut tmp) {
            Ok(0) => return Err(ReadError::Closed),
            Ok(n) => {
                body.extend_from_slice(&tmp[..n]);
                if body.len() > MAX_BODY_BYTES {
                    return Err(ReadError::BodyTooLarge);
                }
            }
            Err(err)
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => return Err(ReadError::Closed),
        }
    }
    body.truncate(content_length);
    Ok(HttpRequest {
        method,
        path,
        query,
        headers,
        body,
    })
}

fn parse_target(target: &str) -> (String, BTreeMap<String, String>) {
    let mut query = BTreeMap::new();
    let (path, raw_query) = match target.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (target, None),
    };
    if let Some(raw_query) = raw_query {
        for pair in raw_query.split('&') {
            if pair.is_empty() {
                continue;
            }
            let (key, value) = match pair.split_once('=') {
                Some((k, v)) => (k, v),
                None => (pair, ""),
            };
            query.insert(percent_decode(key), percent_decode(value));
        }
    }
    (percent_decode(path), query)
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (hex_digit(bytes[i + 1]), hex_digit(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn status_reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        206 => "Partial Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        409 => "Conflict",
        413 => "Payload Too Large",
        416 => "Range Not Satisfiable",
        431 => "Request Header Fields Too Large",
        503 => "Service Unavailable",
        _ => "Error",
    }
}

fn write_response_maybe_body(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    extra_headers: &[(&str, &str)],
    body: &[u8],
    send_body: bool,
) {
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\n",
        status,
        status_reason(status),
        content_type,
        body.len()
    );
    for (name, value) in extra_headers {
        let _ = write!(head, "{name}: {value}\r\n");
    }
    head.push_str("\r\n");
    let _ = stream.write_all(head.as_bytes());
    if send_body && !body.is_empty() {
        let _ = stream.write_all(body);
    }
    let _ = stream.flush();
}

fn write_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    extra_headers: &[(&str, &str)],
    body: &[u8],
) {
    write_response_maybe_body(stream, status, content_type, extra_headers, body, true);
}

fn write_json_response(stream: &mut TcpStream, status: u16, json: &str) {
    write_response(
        stream,
        status,
        "application/json; charset=utf-8",
        &[("Cache-Control", "no-store")],
        json.as_bytes(),
    );
}

const KEEPALIVE_MP4: &[u8] = include_bytes!("../../web/keepalive.mp4");

fn parse_byte_range(header: &str, total_len: usize) -> Option<(usize, usize)> {
    if total_len == 0 {
        return None;
    }
    let spec = header.trim().strip_prefix("bytes=")?;
    let (start_s, end_s) = spec.split_once('-')?;
    let start_s = start_s.trim();
    let end_s = end_s.trim();
    if start_s.is_empty() {
        let suffix: usize = end_s.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total_len.saturating_sub(suffix);
        return Some((start, total_len - 1));
    }
    let start: usize = start_s.parse().ok()?;
    if start >= total_len {
        return None;
    }
    let end = if end_s.is_empty() {
        total_len - 1
    } else {
        end_s.parse::<usize>().ok()?.min(total_len - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}

fn serve_static(
    stream: &mut TcpStream,
    path: &str,
    range_header: Option<&str>,
    head_only: bool,
) -> bool {
    if path == "/keepalive.mp4" {
        let total = KEEPALIVE_MP4.len();
        if let Some(range) = range_header {
            match parse_byte_range(range, total) {
                Some((start, end)) => {
                    let content_range = format!("bytes {start}-{end}/{total}");
                    write_response_maybe_body(
                        stream,
                        206,
                        "video/mp4",
                        &[
                            ("Cache-Control", "no-store"),
                            ("Accept-Ranges", "bytes"),
                            ("Content-Range", &content_range),
                        ],
                        &KEEPALIVE_MP4[start..=end],
                        !head_only,
                    );
                }
                None => {
                    let content_range = format!("bytes */{total}");
                    write_response_maybe_body(
                        stream,
                        416,
                        "video/mp4",
                        &[
                            ("Cache-Control", "no-store"),
                            ("Accept-Ranges", "bytes"),
                            ("Content-Range", &content_range),
                        ],
                        &[],
                        false,
                    );
                }
            }
        } else {
            write_response_maybe_body(
                stream,
                200,
                "video/mp4",
                &[("Cache-Control", "no-store"), ("Accept-Ranges", "bytes")],
                KEEPALIVE_MP4,
                !head_only,
            );
        }
        return true;
    }
    let asset = match path {
        "/" => (
            "text/html; charset=utf-8",
            include_str!("../../web/index.html"),
        ),
        "/app.css" => ("text/css; charset=utf-8", include_str!("../../web/app.css")),
        "/app.js" => (
            "application/javascript; charset=utf-8",
            include_str!("../../web/app.js"),
        ),
        "/manifest.webmanifest" => (
            "application/manifest+json; charset=utf-8",
            include_str!("../../web/manifest.webmanifest"),
        ),
        "/icon.svg" => ("image/svg+xml; charset=utf-8", include_str!("../../web/icon.svg")),
        _ => return false,
    };
    write_response_maybe_body(
        stream,
        200,
        asset.0,
        &[("Cache-Control", "no-store")],
        asset.1.as_bytes(),
        !head_only,
    );
    true
}

struct ActiveStreamGuard {
    shared: Arc<ServerShared>,
    id: u64,
}

impl Drop for ActiveStreamGuard {
    fn drop(&mut self) {
        self.shared.unregister_stream(self.id);
    }
}

fn handle_connection(shared: Arc<ServerShared>, mut stream: TcpStream) {
    let Some(stream_id) = shared.register_stream(&stream) else {
        let _ = stream.shutdown(Shutdown::Both);
        return;
    };
    let _stream_guard = ActiveStreamGuard {
        shared: Arc::clone(&shared),
        id: stream_id,
    };
    match read_http_request(&mut stream, &shared.stop) {
        Ok(req) => serve_request(&shared, &mut stream, req),
        Err(ReadError::HeaderTooLarge) => {
            write_json_response(&mut stream, 431, &error_json("headers_too_large"));
        }
        Err(ReadError::BodyTooLarge) => {
            write_json_response(&mut stream, 413, &error_json("payload_too_large"));
        }
        Err(ReadError::Timeout) => {
            write_json_response(&mut stream, 408, &error_json("timeout"));
        }
        Err(ReadError::BadRequest) => {
            write_json_response(&mut stream, 400, &error_json("bad_request"));
        }
        Err(ReadError::Closed) => {}
    }
}

fn serve_request(shared: &Arc<ServerShared>, stream: &mut TcpStream, req: HttpRequest) {
    let method = req.method.as_str();
    let path = req.path.as_str();

    if matches!(method, "GET" | "HEAD")
        && serve_static(
            stream,
            path,
            req.headers.get("range").map(String::as_str),
            method == "HEAD",
        )
    {
        return;
    }

    if path == "/api/pair" {
        if method != "POST" {
            write_json_response(stream, 405, &error_json("method_not_allowed"));
            return;
        }
        let Some(pair_req) = parse_pair_body(&req.body) else {
            write_json_response(stream, 401, &error_json("invalid_token"));
            return;
        };
        if !constant_time_eq(
            pair_req.token.as_bytes(),
            shared.pairing_token.as_bytes(),
        ) {
            write_json_response(stream, 401, &error_json("invalid_token"));
            return;
        }
        let session = match shared.handle_pair(pair_req.client_id, pair_req.repair) {
            Ok(session) => session,
            Err(code) => {
                write_json_response(stream, 409, &error_json(code));
                return;
            }
        };
        let cfg = shared.config_store.snapshot();
        let target = shared.audio_target();
        let themes = shared.themes_snapshot();
        let body = pair_response_json(&session, &cfg, target, &themes, shared.is_replay);
        write_json_response(stream, 200, &body);
        return;
    }

    if !path.starts_with("/api/") {
        write_json_response(stream, 404, &error_json("not_found"));
        return;
    }

    let Some(session_key) = shared.authenticate(&req) else {
        write_json_response(stream, 401, &error_json("unauthorized"));
        return;
    };

    match (method, path) {
        ("GET", "/api/events") => {
            let after_seq = req
                .query
                .get("after")
                .or_else(|| req.headers.get("last-event-id"))
                .and_then(|raw| raw.trim().parse::<u64>().ok());
            handle_sse(shared, stream, session_key, after_seq);
        }
        ("POST", "/api/audio_unlock") => {
            if shared.handle_audio_unlock(&session_key) {
                write_json_response(stream, 200, &ok_json());
            } else {
                write_json_response(stream, 401, &error_json("unauthorized"));
            }
        }
        ("POST", "/api/heartbeat") => match parse_heartbeat_body(&req.body) {
            Ok(audio_unlocked) => {
                if shared.handle_heartbeat(&session_key, audio_unlocked) {
                    write_json_response(stream, 200, &ok_json());
                } else {
                    write_json_response(stream, 401, &error_json("unauthorized"));
                }
            }
            Err(_) => write_json_response(stream, 400, &error_json("invalid_request")),
        },
        ("POST", "/api/settings") => {
            if shared.stop.load(Ordering::SeqCst) {
                write_json_response(stream, 503, &error_json("shutting_down"));
                return;
            }
            match parse_settings_patch(&req.body) {
                Ok(patch) => {
                    if shared.apply_settings(patch) {
                        write_json_response(stream, 200, &ok_json());
                    } else {
                        write_json_response(stream, 503, &error_json("shutting_down"));
                    }
                }
                Err(_) => write_json_response(stream, 400, &error_json("invalid_settings")),
            }
        }
        ("POST", "/api/audition") => {
            let default_pack = shared.config_store.snapshot().audio.voice_pack;
            match parse_audition_pack(&req.body, default_pack) {
                Ok(pack) => {
                    shared.config_store.audition_next_clip(pack);
                    write_json_response(stream, 200, &ok_json());
                }
                Err(_) => write_json_response(stream, 400, &error_json("invalid_request")),
            }
        }
        ("GET", p) if p.starts_with("/api/audio/") => {
            let Some(seq) = parse_audio_seq(p) else {
                write_json_response(stream, 404, &error_json("not_found"));
                return;
            };
            match shared.audio_by_seq(seq) {
                Some(clip) => write_response(
                    stream,
                    200,
                    "audio/wav",
                    &[("Cache-Control", "no-store")],
                    &clip.wav_bytes,
                ),
                None => write_json_response(stream, 404, &error_json("not_found")),
            }
        }
        (_, "/api/events")
        | (_, "/api/audio_unlock")
        | (_, "/api/heartbeat")
        | (_, "/api/settings")
        | (_, "/api/audition") => {
            write_json_response(stream, 405, &error_json("method_not_allowed"));
        }
        (_, p) if p.starts_with("/api/audio/") => {
            write_json_response(stream, 405, &error_json("method_not_allowed"));
        }
        _ => {
            write_json_response(stream, 404, &error_json("not_found"));
        }
    }
}

fn parse_audio_seq(path: &str) -> Option<u64> {
    let rest = path.strip_prefix("/api/audio/")?;
    let number = rest.strip_suffix(".wav")?;
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    number.parse::<u64>().ok()
}

// ---------------------------------------------------------------------------
// SSE handler
// ---------------------------------------------------------------------------

struct SseRegistration {
    shared: Arc<ServerShared>,
    id: u64,
}

impl Drop for SseRegistration {
    fn drop(&mut self) {
        let mut subs = self
            .shared
            .subscribers
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        subs.retain(|sub| sub.id != self.id);
    }
}

fn write_sse_chunk(stream: &mut TcpStream, payload: &str) -> std::io::Result<()> {
    let mut frame = format!("{:x}\r\n", payload.len()).into_bytes();
    frame.extend_from_slice(payload.as_bytes());
    frame.extend_from_slice(b"\r\n");
    stream.write_all(&frame)?;
    stream.flush()
}

fn write_sse_event(stream: &mut TcpStream, event: &str, data: &str) -> std::io::Result<()> {
    let payload = format!("event: {event}\ndata: {data}\n\n");
    write_sse_chunk(stream, &payload)
}

fn handle_sse(
    shared: &Arc<ServerShared>,
    stream: &mut TcpStream,
    session_key: String,
    after_seq: Option<u64>,
) {
    let (tx, rx) = bounded::<SsePush>(32);
    let id = SSE_SUBSCRIBER_ID.fetch_add(1, Ordering::Relaxed);
    {
        let mut subs = shared
            .subscribers
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let other_count = subs
            .iter()
            .filter(|sub| sub.session_key != session_key)
            .count();
        if other_count >= MAX_SSE_SUBSCRIBERS {
            drop(subs);
            write_json_response(stream, 503, &error_json("too_many_sse"));
            return;
        }
        subs.retain(|sub| {
            if sub.session_key == session_key {
                let _ = sub.tx.try_send(SsePush::Shutdown);
                false
            } else {
                true
            }
        });
        subs.push(SseSubscriber {
            id,
            session_key: session_key.clone(),
            tx,
        });
    }
    let _registration = SseRegistration {
        shared: Arc::clone(shared),
        id,
    };

    if shared.stop.load(Ordering::SeqCst) {
        return;
    }
    if !shared.is_current_session(&session_key) {
        write_json_response(stream, 401, &error_json("unauthorized"));
        return;
    }
    let _ = stream.set_write_timeout(Some(SSE_WRITE_TIMEOUT));
    let _ = stream.set_read_timeout(Some(Duration::from_millis(1)));
    let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nCache-Control: no-cache, no-transform\r\nConnection: keep-alive\r\nTransfer-Encoding: chunked\r\nX-Accel-Buffering: no\r\n\r\n";
    if stream.write_all(head.as_bytes()).is_err() || stream.flush().is_err() {
        return;
    }

    let themes = shared.themes_snapshot();
    if write_sse_event(stream, "themes", &themes_json(&themes)).is_err() {
        return;
    }
    let mut last_state_json = shared.build_state_json();
    if write_sse_event(stream, "state", &last_state_json).is_err() {
        return;
    }
    // Replay unexpired ring clips after `?after=<seq>` / `Last-Event-ID` on reconnect.
    if let Some(after) = after_seq {
        for clip in shared.recent_clips_after(after) {
            let data = audio_event_json(&clip, &session_key);
            if write_sse_event(stream, "audio", &data).is_err() {
                return;
            }
        }
    }
    let mut last_state_sent = Instant::now();
    let mut last_state_check = Instant::now();
    let mut last_ping = Instant::now();
    let mut last_client_check = Instant::now();
    let mut peek_buf = [0u8; 1];

    'sse: loop {
        if shared.stop.load(Ordering::SeqCst) {
            break;
        }
        let mut flashes: Vec<SsePush> = Vec::new();
        match rx.recv_timeout(SSE_STATE_TICK) {
            Ok(push) => flashes.push(push),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        while let Ok(push) = rx.try_recv() {
            flashes.push(push);
            if flashes.len() >= 64 {
                break;
            }
        }
        for push in flashes {
            match push {
                SsePush::Audio(clip) => {
                    let data = audio_event_json(&clip, &session_key);
                    if write_sse_event(stream, "audio", &data).is_err() {
                        return;
                    }
                }
                SsePush::Clear { hard } => {
                    let data = if hard {
                        "{\"hard\":true}"
                    } else {
                        "{\"hard\":false}"
                    };
                    if write_sse_event(stream, "clear", data).is_err() {
                        return;
                    }
                }
                SsePush::Themes => {
                    let themes = shared.themes_snapshot();
                    if write_sse_event(stream, "themes", &themes_json(&themes)).is_err() {
                        return;
                    }
                }
                SsePush::Displaced => {
                    let _ = write_sse_event(stream, "displaced", "{}");
                    break 'sse;
                }
                SsePush::Shutdown => break 'sse,
            }
        }
        if shared.stop.load(Ordering::SeqCst) {
            break;
        }
        if !shared.is_current_session(&session_key) {
            let _ = write_sse_event(stream, "displaced", "{}");
            break;
        }
        if last_state_check.elapsed() >= SSE_STATE_TICK {
            last_state_check = Instant::now();
            let state = shared.build_state_json();
            let should_send = state != last_state_json
                || last_state_sent.elapsed() >= SSE_STATE_KEEPALIVE;
            if should_send {
                if write_sse_event(stream, "state", &state).is_err() {
                    return;
                }
                last_state_json = state;
                last_state_sent = Instant::now();
            }
        }
        if last_ping.elapsed() >= SSE_PING_INTERVAL {
            if write_sse_chunk(stream, ": ping\n\n").is_err() {
                return;
            }
            last_ping = Instant::now();
        }
        if last_client_check.elapsed() >= Duration::from_millis(300) {
            last_client_check = Instant::now();
            match stream.peek(&mut peek_buf) {
                Ok(0) => break,
                Ok(_) => {}
                Err(err)
                    if matches!(
                        err.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) => {}
                Err(_) => break,
            }
        }
    }
    if !shared.stop.load(Ordering::SeqCst) {
        let _ = stream.write_all(b"0\r\n\r\n");
        let _ = stream.flush();
    }
}

// ---------------------------------------------------------------------------
// Request body parsers
// ---------------------------------------------------------------------------

struct PairBody {
    token: String,
    client_id: String,
    repair: bool,
}

fn parse_pair_body(body: &[u8]) -> Option<PairBody> {
    let text = std::str::from_utf8(body).ok()?;
    let value = parse_json(text).ok()?;
    let map = value.as_object()?;
    let token = map.get("token")?.as_str()?.to_string();
    let client_id = map
        .get("client_id")
        .and_then(JsonValue::as_str)
        .map(sanitize_client_id)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_string());
    let repair = map
        .get("repair")
        .and_then(JsonValue::as_bool)
        .unwrap_or(false);
    Some(PairBody {
        token,
        client_id,
        repair,
    })
}

fn sanitize_client_id(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
        .take(128)
        .collect::<String>()
        .trim()
        .to_string()
}

fn parse_heartbeat_body(body: &[u8]) -> Result<Option<bool>, String> {
    let text = std::str::from_utf8(body).map_err(|_| "body is not UTF-8".to_string())?;
    if text.trim().is_empty() {
        return Ok(None);
    }
    let value = parse_json(text).map_err(|e| e.to_string())?;
    let map = value
        .as_object()
        .ok_or_else(|| "body must be an object".to_string())?;
    match map.get("audio_unlocked") {
        None | Some(JsonValue::Null) => Ok(None),
        Some(JsonValue::Bool(v)) => Ok(Some(*v)),
        _ => Err("audio_unlocked must be a boolean".to_string()),
    }
}

#[derive(Default)]
struct SettingsPatch {
    voice_pack: Option<tj_core::VoicePackId>,
    tier: Option<tj_core::GuidanceTier>,
    volume: Option<f32>,
    muted: Option<bool>,
    audio_target: Option<MobileAudioTarget>,
    lite_hud_enabled: Option<bool>,
    theme_id: Option<String>,
    custom_accent: Option<Option<String>>,
    custom_route_color: Option<Option<String>>,
    aircraft_icon: Option<String>,
}

fn parse_voice_pack(raw: &str) -> Option<tj_core::VoicePackId> {
    match raw {
        "pro_nav" => Some(tj_core::VoicePackId::ProNav),
        "meme_copilot" => Some(tj_core::VoicePackId::MemeCopilot),
        "pro_nav_en" => Some(tj_core::VoicePackId::ProNavEn),
        _ => None,
    }
}

fn parse_tier(raw: &str) -> Option<tj_core::GuidanceTier> {
    match raw {
        "minimal" => Some(tj_core::GuidanceTier::Minimal),
        "standard" => Some(tj_core::GuidanceTier::Standard),
        "detailed" => Some(tj_core::GuidanceTier::Detailed),
        _ => None,
    }
}

fn parse_audio_target(raw: &str) -> Option<MobileAudioTarget> {
    match raw {
        "phone" => Some(MobileAudioTarget::Phone),
        "pc" => Some(MobileAudioTarget::Pc),
        _ => None,
    }
}

fn parse_custom_color_field(value: &JsonValue) -> Result<Option<String>, String> {
    match value {
        JsonValue::Null => Ok(None),
        JsonValue::String(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            let bytes = trimmed.as_bytes();
            if bytes.len() == 7
                && bytes[0] == b'#'
                && bytes[1..].iter().all(u8::is_ascii_hexdigit)
            {
                Ok(Some(trimmed.to_string()))
            } else {
                Err("color must be #RRGGBB or empty/null".to_string())
            }
        }
        _ => Err("color must be a string or null".to_string()),
    }
}

fn is_valid_theme_id(raw: &str) -> bool {
    !raw.is_empty()
        && raw.len() <= 64
        && raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn parse_settings_patch(body: &[u8]) -> Result<SettingsPatch, String> {
    let text = std::str::from_utf8(body).map_err(|_| "body is not UTF-8".to_string())?;
    let value = parse_json(text).map_err(|e| e.to_string())?;
    let map = value
        .as_object()
        .ok_or_else(|| "settings body must be a JSON object".to_string())?;
    let mut patch = SettingsPatch::default();
    for (key, value) in map {
        match key.as_str() {
            "voice_pack" => {
                let raw = value
                    .as_str()
                    .ok_or_else(|| "voice_pack must be a string".to_string())?;
                patch.voice_pack = Some(parse_voice_pack(raw).ok_or_else(|| "unknown voice_pack".to_string())?);
            }
            "tier" => {
                let raw = value
                    .as_str()
                    .ok_or_else(|| "tier must be a string".to_string())?;
                patch.tier = Some(parse_tier(raw).ok_or_else(|| "unknown tier".to_string())?);
            }
            "volume" => {
                let number = value
                    .as_f64()
                    .ok_or_else(|| "volume must be a number".to_string())?;
                let volume = number as f32;
                if !volume.is_finite() {
                    return Err("volume must be finite".to_string());
                }
                patch.volume = Some(volume.clamp(0.0, 1.0));
            }
            "muted" => {
                patch.muted = Some(
                    value
                        .as_bool()
                        .ok_or_else(|| "muted must be a boolean".to_string())?,
                );
            }
            "audio_target" => {
                let raw = value
                    .as_str()
                    .ok_or_else(|| "audio_target must be a string".to_string())?;
                patch.audio_target = Some(
                    parse_audio_target(raw).ok_or_else(|| "unknown audio_target".to_string())?,
                );
            }
            "lite_hud_enabled" => {
                patch.lite_hud_enabled = Some(value.as_bool().ok_or_else(|| {
                    "lite_hud_enabled must be a boolean".to_string()
                })?);
            }
            "theme_id" => {
                let raw = value
                    .as_str()
                    .ok_or_else(|| "theme_id must be a string".to_string())?;
                if !is_valid_theme_id(raw) {
                    return Err("invalid theme_id".to_string());
                }
                patch.theme_id = Some(raw.to_string());
            }
            "custom_accent" => {
                patch.custom_accent = Some(parse_custom_color_field(value)?);
            }
            "custom_route_color" => {
                patch.custom_route_color = Some(parse_custom_color_field(value)?);
            }
            "aircraft_icon" => {
                let raw = value
                    .as_str()
                    .ok_or_else(|| "aircraft_icon must be a string".to_string())?;
                if !["classic_jet", "paper_plane", "chibi_prop", "arrow_beacon"].contains(&raw) {
                    return Err("unknown aircraft_icon".to_string());
                }
                patch.aircraft_icon = Some(raw.to_string());
            }
            other => return Err(format!("unknown settings field '{other}'")),
        }
    }
    Ok(patch)
}

fn parse_audition_pack(
    body: &[u8],
    default_pack: tj_core::VoicePackId,
) -> Result<tj_core::VoicePackId, String> {
    let text = std::str::from_utf8(body).map_err(|_| "body is not UTF-8".to_string())?;
    if text.trim().is_empty() {
        return Ok(default_pack);
    }
    let value = parse_json(text).map_err(|e| e.to_string())?;
    let map = value
        .as_object()
        .ok_or_else(|| "body must be an object".to_string())?;
    match map.get("voice_pack") {
        None | Some(JsonValue::Null) => Ok(default_pack),
        Some(JsonValue::String(raw)) => {
            parse_voice_pack(raw).ok_or_else(|| "unknown voice_pack".to_string())
        }
        Some(_) => Err("voice_pack must be a string".to_string()),
    }
}

// ---------------------------------------------------------------------------
// Utilities
// ---------------------------------------------------------------------------

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn random_hex(bytes: usize) -> String {
    use windows::Win32::Security::Cryptography::{
        BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
    };

    let mut buf = vec![0u8; bytes];
    if !buf.is_empty() {
        // SAFETY: `buf` is a uniquely owned mutable slice valid for the duration of the call,
        // and `BCRYPT_USE_SYSTEM_PREFERRED_RNG` requires `halgorithm` to be `None`.
        let status = unsafe { BCryptGenRandom(None, &mut buf, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
        assert!(
            status.is_ok(),
            "BCryptGenRandom failed with NTSTATUS 0x{:08x}",
            status.0 as u32
        );
    }
    let mut out = String::with_capacity(bytes * 2);
    for byte in buf {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crossbeam_channel::{bounded, Receiver};
    use std::fs;
    use std::sync::Mutex as StdMutex;
    use tj_audio::RecordingVoiceOutput;
    use tj_core::{
        AppCommand, AttachStatus, ChecklistDots, EngineDiagnostics, FlightPhase, NavViewModel,
        RoleMode, SessionMode, UserConfig, VoicePackId,
    };

    struct TestServer {
        handle: MobileServerHandle,
        store: AppConfigStore,
        audio: Arc<RecordingVoiceOutput>,
        config_path: PathBuf,
        temp_dir: PathBuf,
        events: Arc<StdMutex<Vec<MobileDesktopEvent>>>,
        _engine_rx: Receiver<AppCommand>,
    }

    impl Drop for TestServer {
        fn drop(&mut self) {
            self.handle.shutdown();
            self.store.shutdown();
            let _ = fs::remove_dir_all(&self.temp_dir);
        }
    }

    fn temp_dir(tag: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(1);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "tj_mobile_server_{tag}_{}_{}",
            std::process::id(),
            n
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn initial_vm() -> UiViewModel {
        UiViewModel {
            updated_at_ms: 0,
            attach_status: AttachStatus::Searching,
            replay: None,
            role: RoleMode::Standby,
            session: SessionMode::Solo,
            crew_count: 1,
            phase: FlightPhase::Lobby,
            guidance_tier: tj_core::GuidanceTier::Standard,
            active_voice_pack: VoicePackId::ProNav,
            muted: false,
            nav: NavViewModel::default(),
            telemetry: None,
            checklist: ChecklistDots::default(),
            active_alerts: Vec::new(),
            caption_pill: None,
            map: None,
            standby_p0_wakeup: false,
            diagnostics: EngineDiagnostics::default(),
        }
    }

    fn start_test_server(
        tag: &str,
        persist_enabled: bool,
        heartbeat_timeout: Duration,
        watchdog_interval: Duration,
    ) -> TestServer {
        let dir = temp_dir(tag);
        let config_path = dir.join("config.toml");
        let themes_dir = dir.join("themes");
        fs::create_dir_all(&themes_dir).unwrap();
        let (engine_tx, engine_rx) = bounded::<AppCommand>(32);
        let audio = Arc::new(RecordingVoiceOutput::new());
        let store = AppConfigStore::new(
            config_path.clone(),
            UserConfig::default(),
            engine_tx,
            audio.clone(),
            persist_enabled,
        );
        let view_model = Arc::new(RwLock::new(initial_vm()));
        let events = Arc::new(StdMutex::new(Vec::new()));
        let cb_events = Arc::clone(&events);
        let callback = Arc::new(move |event: MobileDesktopEvent| {
            cb_events.lock().unwrap().push(event);
        });
        let params = MobileServerParams::new(
            store.clone(),
            audio.clone(),
            view_model,
            themes_dir,
            false,
        )
        .with_bind_addr("127.0.0.1:0".parse().unwrap())
        .with_heartbeat_timeout(heartbeat_timeout)
        .with_watchdog_interval(watchdog_interval)
        .with_desktop_callback(callback);
        let handle = MobileServerHandle::start(params).expect("start mobile server");
        TestServer {
            handle,
            store,
            audio,
            config_path,
            temp_dir: dir,
            events,
            _engine_rx: engine_rx,
        }
    }

    fn http_request(
        port: u16,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> (u16, String, Vec<u8>) {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut request = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: {}\r\nConnection: close\r\n",
            body.len()
        );
        for (name, value) in headers {
            let _ = write!(request, "{name}: {value}\r\n");
        }
        request.push_str("\r\n");
        stream.write_all(request.as_bytes()).unwrap();
        stream.write_all(body).unwrap();
        let mut response = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => response.extend_from_slice(&buf[..n]),
                Err(err)
                    if matches!(
                        err.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    break;
                }
                Err(_) => break,
            }
        }
        let Some(pos) = response.windows(4).position(|w| w == b"\r\n\r\n") else {
            return (0, String::new(), Vec::new());
        };
        let head = String::from_utf8_lossy(&response[..pos]).into_owned();
        let status = head
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(0);
        (status, head, response[pos + 4..].to_vec())
    }

    fn pair(port: u16, token: &str, client_id: &str) -> String {
        let body = format!("{{\"token\":\"{token}\",\"client_id\":\"{client_id}\"}}");
        let (status, _, resp) = http_request(
            port,
            "POST",
            "/api/pair",
            &[("Content-Type", "application/json")],
            body.as_bytes(),
        );
        assert_eq!(status, 200, "pair failed: {:?}", String::from_utf8_lossy(&resp));
        let json = parse_json(std::str::from_utf8(&resp).unwrap()).unwrap();
        json.get("session")
            .and_then(JsonValue::as_str)
            .unwrap()
            .to_string()
    }

    fn wait_until(timeout: Duration, mut cond: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if cond() {
                return true;
            }
            thread::sleep(Duration::from_millis(10));
        }
        cond()
    }

    #[test]
    fn static_routes_auth_and_valid_pairing_follow_protocol() {
        let server = start_test_server(
            "pair",
            false,
            DEFAULT_HEARTBEAT_TIMEOUT,
            DEFAULT_WATCHDOG_INTERVAL,
        );
        let port = server.handle.port();
        assert_ne!(port, 0);

        // Static route is public.
        let (status, head, body) = http_request(port, "GET", "/", &[], &[]);
        assert_eq!(status, 200);
        assert!(head.to_ascii_lowercase().contains("text/html"));
        assert!(!body.is_empty());

        // API routes require auth.
        for (method, path) in [
            ("GET", "/api/events"),
            ("GET", "/api/audio/1.wav"),
            ("POST", "/api/heartbeat"),
            ("POST", "/api/settings"),
            ("POST", "/api/audio_unlock"),
        ] {
            let (status, _, _) = http_request(port, method, path, &[], b"{}");
            assert_eq!(status, 401, "{method} {path} must be 401 without session");
        }

        // Invalid pairing token.
        let token = server.handle.snapshot().pairing_token;
        let bad = http_request(
            port,
            "POST",
            "/api/pair",
            &[],
            b"{\"token\":\"definitely-wrong\",\"client_id\":\"phone\"}",
        );
        assert_eq!(bad.0, 401);
        let bad_json = parse_json(std::str::from_utf8(&bad.2).unwrap()).unwrap();
        assert_eq!(
            bad_json.get("error").and_then(JsonValue::as_str),
            Some("invalid_token")
        );

        // Valid pairing response.
        let body = format!("{{\"token\":\"{token}\",\"client_id\":\"phone-1\"}}");
        let (status, _, resp) = http_request(
            port,
            "POST",
            "/api/pair",
            &[("Content-Type", "application/json")],
            body.as_bytes(),
        );
        assert_eq!(status, 200);
        let json = parse_json(std::str::from_utf8(&resp).unwrap()).unwrap();
        let session = json.get("session").and_then(JsonValue::as_str).unwrap();
        assert!(!session.is_empty());
        assert_eq!(json.get("protocol_version").and_then(JsonValue::as_f64), Some(1.0));
        assert_eq!(json.get("language").and_then(JsonValue::as_str), Some("zh_cn"));
        assert_eq!(json.get("is_replay"), Some(&JsonValue::Bool(false)));
        let config = json.get("config").unwrap();
        assert_eq!(config.get("voice_pack").and_then(JsonValue::as_str), Some("pro_nav"));
        assert_eq!(config.get("tier").and_then(JsonValue::as_str), Some("standard"));
        assert_eq!(config.get("volume").and_then(JsonValue::as_f64), Some(0.85));
        assert_eq!(config.get("muted"), Some(&JsonValue::Bool(false)));
        assert_eq!(config.get("audio_target").and_then(JsonValue::as_str), Some("phone"));
        assert_eq!(
            config.get("lite_hud_enabled"),
            Some(&JsonValue::Bool(false))
        );
        assert_eq!(
            config.get("theme_id").and_then(JsonValue::as_str),
            Some("aero_twin")
        );
        assert_eq!(config.get("custom_accent"), Some(&JsonValue::Null));
        assert_eq!(config.get("custom_route_color"), Some(&JsonValue::Null));
        assert_eq!(
            config.get("aircraft_icon").and_then(JsonValue::as_str),
            Some("classic_jet")
        );
        let themes = json.get("themes").and_then(JsonValue::as_array).unwrap();
        assert_eq!(themes.len(), 4);
        assert_eq!(themes[0].get("id").and_then(JsonValue::as_str), Some("aero_twin"));
        assert_eq!(
            themes[0]
                .get("tokens")
                .and_then(|t| t.get("accent"))
                .and_then(JsonValue::as_str),
            Some("#38BDF8")
        );

        // Header auth heartbeat.
        let (status, _, resp) = http_request(
            port,
            "POST",
            "/api/heartbeat",
            &[("X-APBU-Session", session)],
            b"{\"audio_unlocked\":false}",
        );
        assert_eq!(status, 200);
        assert_eq!(
            parse_json(std::str::from_utf8(&resp).unwrap())
                .unwrap()
                .get("ok"),
            Some(&JsonValue::Bool(true))
        );

        // Query auth on audio endpoint (missing audio -> 404).
        let (status, _, _) = http_request(
            port,
            "GET",
            &format!("/api/audio/999.wav?s={session}"),
            &[],
            &[],
        );
        assert_eq!(status, 404);
    }

    #[test]
    fn settings_route_goes_through_config_store_and_never_writes_when_disabled() {
        let server = start_test_server(
            "settings",
            false,
            DEFAULT_HEARTBEAT_TIMEOUT,
            DEFAULT_WATCHDOG_INTERVAL,
        );
        let port = server.handle.port();
        let token = server.handle.snapshot().pairing_token;
        let session = pair(port, &token, "settings-phone");

        let body = r##"{"voice_pack":"meme_copilot","tier":"detailed","volume":0.9,"muted":false,"audio_target":"pc","lite_hud_enabled":true,"theme_id":"obsidian_cockpit","custom_accent":"#FF6B35","custom_route_color":"#0EA5E9","aircraft_icon":"paper_plane"}"##;
        let (status, _, resp) = http_request(
            port,
            "POST",
            "/api/settings",
            &[("X-APBU-Session", &session)],
            body.as_bytes(),
        );
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&resp));
        let cfg = server.store.snapshot();
        assert_eq!(cfg.audio.voice_pack, VoicePackId::MemeCopilot);
        assert_eq!(cfg.audio.tier, tj_core::GuidanceTier::Detailed);
        assert!((cfg.audio.volume - 0.9).abs() < 1e-6);
        assert!(cfg.mobile.lite_hud_enabled);
        assert_eq!(cfg.mobile.theme_id, "obsidian_cockpit");
        assert_eq!(cfg.mobile.custom_accent.as_deref(), Some("#FF6B35"));
        assert_eq!(cfg.mobile.custom_route_color.as_deref(), Some("#0EA5E9"));
        assert_eq!(cfg.mobile.aircraft_icon, "paper_plane");

        let commands = server.audio.commands();
        assert!(commands.iter().any(|c| matches!(
            c,
            AudioCommand::SetRemoteRouting {
                local_suppressed: false,
                ..
            }
        )));
        assert!(commands.iter().any(|c| matches!(
            c,
            AudioCommand::PlaySystemClip {
                clip: ClipId::AudioRoutedPc,
                force_local: true
            }
        )));

        // Clearing colors with "" restores None and changes volume + mute.
        let clear_body = r##"{"custom_accent":"","custom_route_color":null,"volume":0.4,"muted":true,"voice_pack":"pro_nav"}"##;
        let (status, _, _) = http_request(
            port,
            "POST",
            "/api/settings",
            &[("X-APBU-Session", &session)],
            clear_body.as_bytes(),
        );
        assert_eq!(status, 200);
        let cfg = server.store.snapshot();
        assert_eq!(cfg.mobile.custom_accent, None);
        assert_eq!(cfg.mobile.custom_route_color, None);
        assert!((cfg.audio.volume - 0.4).abs() < 1e-6);
        assert!(cfg.audio.muted);
        assert_eq!(cfg.audio.voice_pack, VoicePackId::ProNav);

        // Malicious/invalid settings are rejected without mutating the store.
        let before = server.store.snapshot();
        for bad in [
            r##"{"custom_accent":"#fff; } body { background: red"}"##,
            r##"{"theme_id":"bad id!"}"##,
            r##"{"aircraft_icon":"spaceship"}"##,
            r##"{"audio_target":"speaker"}"##,
            r##"{"unknown_field":1}"##,
        ] {
            let (status, _, _) = http_request(
                port,
                "POST",
                "/api/settings",
                &[("X-APBU-Session", &session)],
                bad.as_bytes(),
            );
            assert_eq!(status, 400, "payload should be rejected: {bad}");
        }
        assert_eq!(server.store.snapshot(), before);

        // Unlock audio on the phone first, then switching back to phone plays AudioRoutedPhone on phone.
        let (status, _, _) = http_request(
            port,
            "POST",
            "/api/audio_unlock",
            &[("X-APBU-Session", &session)],
            b"{}",
        );
        assert_eq!(status, 200);
        let (status, _, _) = http_request(
            port,
            "POST",
            "/api/settings",
            &[("X-APBU-Session", &session)],
            b"{\"audio_target\":\"pc\"}",
        );
        assert_eq!(status, 200);
        server.audio.clear();
        let (status, _, _) = http_request(
            port,
            "POST",
            "/api/settings",
            &[("X-APBU-Session", &session)],
            b"{\"audio_target\":\"phone\"}",
        );
        assert_eq!(status, 200);
        let commands = server.audio.commands();
        assert!(commands.iter().any(|c| matches!(
            c,
            AudioCommand::SetRemoteRouting {
                remote_sink: Some(_),
                local_suppressed: true,
            }
        )));
        assert!(commands.iter().any(|c| matches!(
            c,
            AudioCommand::PlaySystemClip {
                clip: ClipId::AudioRoutedPhone,
                force_local: false
            }
        )));

        assert!(!server.config_path.exists());
        drop(server);
    }

    #[test]
    fn watchdog_falls_back_after_timeout_and_heartbeat_restores_suppression() {
        let server = start_test_server(
            "watchdog",
            false,
            Duration::from_millis(150),
            Duration::from_millis(20),
        );
        let port = server.handle.port();
        let token = server.handle.snapshot().pairing_token;
        let session = pair(port, &token, "watchdog-phone");

        let (status, _, _) = http_request(
            port,
            "POST",
            "/api/audio_unlock",
            &[("X-APBU-Session", &session)],
            b"{}",
        );
        assert_eq!(status, 200);
        let snap = server.handle.snapshot();
        assert_eq!(snap.connection, MobileConnectionState::Connected);
        assert!(snap.audio_unlocked);
        assert_eq!(snap.effective_audio_target, MobileAudioTarget::Phone);
        assert!(server.audio.commands().iter().any(|c| matches!(
            c,
            AudioCommand::PlaySystemClip {
                clip: ClipId::MobileNavConnected,
                force_local: false
            }
        )));
        assert!(server.audio.commands().iter().any(|c| matches!(
            c,
            AudioCommand::SetRemoteRouting {
                remote_sink: Some(_),
                local_suppressed: true,
            }
        )));

        server.audio.clear();
        assert!(
            wait_until(Duration::from_secs(3), || {
                server.handle.snapshot().connection == MobileConnectionState::Fallback
            }),
            "watchdog did not trigger fallback in time"
        );
        let snap = server.handle.snapshot();
        assert_eq!(snap.connection, MobileConnectionState::Fallback);
        assert_eq!(snap.effective_audio_target, MobileAudioTarget::Pc);
        let commands = server.audio.commands();
        assert!(commands.iter().any(|c| matches!(
            c,
            AudioCommand::SetRemoteRouting {
                remote_sink: None,
                local_suppressed: false,
            }
        )));
        assert!(commands.iter().any(|c| matches!(
            c,
            AudioCommand::PlaySystemClip {
                clip: ClipId::MobileNavDisconnected,
                force_local: true
            }
        )));
        assert!(server
            .events
            .lock()
            .unwrap()
            .contains(&MobileDesktopEvent::WatchdogFallback));

        // Reconnect via heartbeat with audio_unlocked=true restores PC suppression.
        server.audio.clear();
        let (status, _, _) = http_request(
            port,
            "POST",
            "/api/heartbeat",
            &[("X-APBU-Session", &session)],
            b"{\"audio_unlocked\":true}",
        );
        assert_eq!(status, 200);
        let snap = server.handle.snapshot();
        assert_eq!(snap.connection, MobileConnectionState::Connected);
        assert_eq!(snap.effective_audio_target, MobileAudioTarget::Phone);
        assert!(server.audio.commands().iter().any(|c| matches!(
            c,
            AudioCommand::SetRemoteRouting {
                remote_sink: Some(_),
                local_suppressed: true,
            }
        )));
        assert!(server
            .events
            .lock()
            .unwrap()
            .contains(&MobileDesktopEvent::AudioRestored));
    }

    #[test]
    fn remote_audio_ring_and_wav_endpoint() {
        let server = start_test_server(
            "audio",
            false,
            DEFAULT_HEARTBEAT_TIMEOUT,
            DEFAULT_WATCHDOG_INTERVAL,
        );
        let port = server.handle.port();
        let token = server.handle.snapshot().pairing_token;
        let session = pair(port, &token, "audio-phone");
        let (status, _, _) = http_request(
            port,
            "POST",
            "/api/audio_unlock",
            &[("X-APBU-Session", &session)],
            b"{}",
        );
        assert_eq!(status, 200);
        let sink = server
            .audio
            .commands()
            .into_iter()
            .find_map(|cmd| match cmd {
                AudioCommand::SetRemoteRouting {
                    remote_sink: Some(tx),
                    ..
                } => Some(tx),
                _ => None,
            })
            .expect("remote audio sink must be registered after audio unlock");

        for seq in 1..=10u64 {
            let clip = RemoteAudioClip {
                seq,
                clip_id: ClipId::NavRem10km,
                priority: tj_core::Priority::P2Normal,
                caption: std::sync::Arc::from(format!("clip-{seq}")),
                duration_ms: 2000,
                interrupt: seq == 10,
                wav_bytes: std::sync::Arc::from(format!("RIFF-{seq}").into_bytes()),
            };
            sink.send(RemoteAudioEvent::Clip(clip)).unwrap();
        }
        assert!(
            wait_until(Duration::from_secs(2), || {
                server.handle.shared.audio_by_seq(10).is_some()
            }),
            "audio pump did not consume clips"
        );

        // Latest 8 clips retained (seq 3..=10).
        let (status, head, body) = http_request(
            port,
            "GET",
            &format!("/api/audio/10.wav?s={session}"),
            &[],
            &[],
        );
        assert_eq!(status, 200);
        assert!(head.to_ascii_lowercase().contains("content-type: audio/wav"));
        assert!(head.to_ascii_lowercase().contains("cache-control: no-store"));
        assert_eq!(body, b"RIFF-10");

        let (status, _, body) = http_request(
            port,
            "GET",
            &format!("/api/audio/3.wav?s={session}"),
            &[],
            &[],
        );
        assert_eq!(status, 200);
        assert_eq!(body, b"RIFF-3");

        for evicted in [1u64, 2] {
            let (status, _, _) = http_request(
                port,
                "GET",
                &format!("/api/audio/{evicted}.wav?s={session}"),
                &[],
                &[],
            );
            assert_eq!(status, 404, "seq {evicted} should have been evicted");
        }
    }

    fn read_until(stream: &mut TcpStream, acc: &mut Vec<u8>, needle: &str, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
        let mut buf = [0u8; 2048];
        loop {
            if String::from_utf8_lossy(acc).contains(needle) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            match stream.read(&mut buf) {
                Ok(0) => return String::from_utf8_lossy(acc).contains(needle),
                Ok(n) => acc.extend_from_slice(&buf[..n]),
                Err(err)
                    if matches!(
                        err.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) => {}
                Err(_) => return String::from_utf8_lossy(acc).contains(needle),
            }
        }
    }

    fn decode_chunked_prefix(raw: &[u8]) -> (String, String, bool) {
        let text = String::from_utf8_lossy(raw);
        let Some((head, body)) = text.split_once("\r\n\r\n") else {
            return (text.into_owned(), String::new(), false);
        };
        let mut cursor = body.as_bytes();
        let mut decoded = Vec::new();
        let mut complete = false;
        while let Some(pos) = cursor.windows(2).position(|w| w == b"\r\n") {
            let size_str = String::from_utf8_lossy(&cursor[..pos]);
            let Ok(size) = usize::from_str_radix(size_str.trim(), 16) else {
                break;
            };
            cursor = &cursor[pos + 2..];
            if size == 0 {
                complete = true;
                break;
            }
            if cursor.len() < size + 2 {
                break;
            }
            decoded.extend_from_slice(&cursor[..size]);
            assert_eq!(&cursor[size..size + 2], b"\r\n", "chunk missing CRLF terminator");
            cursor = &cursor[size + 2..];
        }
        (
            head.to_string(),
            String::from_utf8_lossy(&decoded).into_owned(),
            complete,
        )
    }

    #[test]
    fn sse_streams_state_audio_and_displaced_on_takeover() {
        let server = start_test_server(
            "sse",
            false,
            DEFAULT_HEARTBEAT_TIMEOUT,
            DEFAULT_WATCHDOG_INTERVAL,
        );
        let port = server.handle.port();
        let token = server.handle.snapshot().pairing_token;
        let session1 = pair(port, &token, "phone-1");
        let (status, _, _) = http_request(
            port,
            "POST",
            "/api/audio_unlock",
            &[("X-APBU-Session", &session1)],
            b"{}",
        );
        assert_eq!(status, 200);

        let mut stream1 = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream1
            .set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        let req = format!(
            "GET /api/events?s={session1} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: keep-alive\r\n\r\n"
        );
        stream1.write_all(req.as_bytes()).unwrap();
        let mut acc1 = Vec::new();
        assert!(
            read_until(&mut stream1, &mut acc1, "event: state", Duration::from_secs(2)),
            "SSE did not send initial state: {}",
            String::from_utf8_lossy(&acc1)
        );
        let (head1, decoded1, _) = decode_chunked_prefix(&acc1);
        let head1_lc = head1.to_ascii_lowercase();
        assert!(head1_lc.contains("text/event-stream"), "missing SSE content-type: {head1}");
        assert!(
            head1_lc.contains("transfer-encoding: chunked"),
            "missing Transfer-Encoding: chunked header: {head1}"
        );
        assert!(decoded1.contains("event: themes"), "decoded={decoded1}");
        assert!(decoded1.contains("event: state"), "decoded={decoded1}");
        assert!(decoded1.contains("\"vm\":"), "decoded={decoded1}");
        assert!(decoded1.contains("\"mobile\":"), "decoded={decoded1}");
        assert!(decoded1.contains("\"connection\":\"connected\""), "decoded={decoded1}");

        // Audio event push on the same SSE stream.
        let sink = server
            .audio
            .commands()
            .into_iter()
            .find_map(|cmd| match cmd {
                AudioCommand::SetRemoteRouting {
                    remote_sink: Some(tx),
                    ..
                } => Some(tx),
                _ => None,
            })
            .unwrap();
        sink.send(RemoteAudioEvent::Clip(RemoteAudioClip {
            seq: 5,
            clip_id: ClipId::NavRem10km,
            priority: tj_core::Priority::P2Normal,
            caption: std::sync::Arc::from("剩余10公里"),
            duration_ms: 1500,
            interrupt: false,
            wav_bytes: std::sync::Arc::from(&b"RIFF"[..]),
        }))
        .unwrap();
        assert!(
            read_until(&mut stream1, &mut acc1, "event: audio", Duration::from_secs(2)),
            "SSE did not push audio event: {}",
            String::from_utf8_lossy(&acc1)
        );
        let (_, decoded1, _) = decode_chunked_prefix(&acc1);
        assert!(decoded1.contains(&format!("/api/audio/5.wav?s={session1}")));

        // Second phone takes over: old stream gets `displaced`, old session becomes invalid.
        let session2 = pair(port, &token, "phone-2");
        assert!(
            read_until(&mut stream1, &mut acc1, "event: displaced", Duration::from_secs(2)),
            "old SSE client did not receive displaced: {}",
            String::from_utf8_lossy(&acc1)
        );
        let (_, decoded1, complete1) = decode_chunked_prefix(&acc1);
        assert!(decoded1.contains("event: displaced"));
        assert!(
            read_until(&mut stream1, &mut acc1, "0\r\n\r\n", Duration::from_secs(1)) || complete1,
            "SSE stream did not terminate with chunked EOF"
        );
        let (status, _, _) = http_request(
            port,
            "POST",
            "/api/heartbeat",
            &[("X-APBU-Session", &session1)],
            b"{\"audio_unlocked\":true}",
        );
        assert_eq!(status, 401, "old session must be invalidated after takeover");

        // New session works.
        let (status, _, _) = http_request(
            port,
            "POST",
            "/api/heartbeat",
            &[("X-APBU-Session", &session2)],
            b"{\"audio_unlocked\":true}",
        );
        assert_eq!(status, 200);
        drop(stream1);
    }

    #[test]
    fn shutdown_is_fast_and_cleans_audio_sink_and_suppression() {
        let server = start_test_server(
            "shutdown",
            false,
            DEFAULT_HEARTBEAT_TIMEOUT,
            DEFAULT_WATCHDOG_INTERVAL,
        );
        let port = server.handle.port();
        let token = server.handle.snapshot().pairing_token;
        let session = pair(port, &token, "shutdown-phone");

        // Open an idle half-sent HTTP request and an SSE stream to verify shutdown does not wait for them.
        let mut idle = TcpStream::connect(("127.0.0.1", port)).unwrap();
        idle.write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n").unwrap();
        let mut sse = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let req = format!(
            "GET /api/events?s={session} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: keep-alive\r\n\r\n"
        );
        sse.write_all(req.as_bytes()).unwrap();
        let mut acc = Vec::new();
        assert!(read_until(&mut sse, &mut acc, "event: state", Duration::from_secs(2)));

        server.audio.clear();
        let started = Instant::now();
        server.handle.shutdown();
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_millis(500),
            "shutdown took {elapsed:?}, expected < 500ms"
        );
        assert!(!server.handle.is_running());
        let commands = server.audio.commands();
        assert!(commands.iter().any(|c| matches!(
            c,
            AudioCommand::SetRemoteRouting {
                remote_sink: None,
                local_suppressed: false,
            }
        )));

        // Idempotent second shutdown returns immediately.
        let again = Instant::now();
        server.handle.shutdown();
        assert!(again.elapsed() < Duration::from_millis(100));
    }

    #[test]
    fn rejects_oversized_header_and_body() {
        let server = start_test_server(
            "limits",
            false,
            DEFAULT_HEARTBEAT_TIMEOUT,
            DEFAULT_WATCHDOG_INTERVAL,
        );
        let port = server.handle.port();

        // > 8 KiB header.
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let big_header = format!("GET / HTTP/1.1\r\nX-Pad: {}\r\n\r\n", "a".repeat(9000));
        stream.write_all(big_header.as_bytes()).unwrap();
        let mut resp = Vec::new();
        let _ = stream.read_to_end(&mut resp);
        let text = String::from_utf8_lossy(&resp);
        assert!(text.starts_with("HTTP/1.1 431"), "unexpected response: {text}");

        // > 16 KiB body: send only the header (Content-Length too large must be rejected up front).
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let big_head = "POST /api/pair HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 17408\r\n\r\n";
        stream.write_all(big_head.as_bytes()).unwrap();
        let mut resp = Vec::new();
        let _ = stream.read_to_end(&mut resp);
        let text = String::from_utf8_lossy(&resp);
        assert!(text.starts_with("HTTP/1.1 413"), "unexpected response: {text}");
    }

    #[test]
    fn audition_route_uses_requested_or_current_pack() {
        let server = start_test_server(
            "audition",
            false,
            DEFAULT_HEARTBEAT_TIMEOUT,
            DEFAULT_WATCHDOG_INTERVAL,
        );
        let port = server.handle.port();
        let token = server.handle.snapshot().pairing_token;
        let session = pair(port, &token, "audition-phone");
        server.audio.clear();
        let (status, _, _) = http_request(
            port,
            "POST",
            "/api/audition",
            &[("X-APBU-Session", &session)],
            b"{\"voice_pack\":\"meme_copilot\"}",
        );
        assert_eq!(status, 200);
        assert!(server.audio.commands().iter().any(|c| matches!(
            c,
            AudioCommand::AuditionClip {
                pack: VoicePackId::MemeCopilot,
                ..
            }
        )));
        let (status, _, _) = http_request(
            port,
            "POST",
            "/api/audition",
            &[("X-APBU-Session", &session)],
            b"{}",
        );
        assert_eq!(status, 200);
        assert!(server.audio.commands().iter().any(|c| matches!(
            c,
            AudioCommand::AuditionClip {
                pack: VoicePackId::ProNav,
                ..
            }
        )));
    }

    #[test]
    fn pc_audio_mode_never_enables_remote_sink_or_broadcasts_audio() {
        let server = start_test_server(
            "pc_no_echo",
            false,
            DEFAULT_HEARTBEAT_TIMEOUT,
            DEFAULT_WATCHDOG_INTERVAL,
        );
        let port = server.handle.port();
        let token = server.handle.snapshot().pairing_token;

        // Before pairing/unlock: remote sink must never be installed.
        assert!(
            !server.audio.commands().iter().any(|c| matches!(
                c,
                AudioCommand::SetRemoteRouting {
                    remote_sink: Some(_),
                    ..
                }
            )),
            "start() must not enable remote audio sink before a phone unlocks"
        );

        let session = pair(port, &token, "pc-phone");
        let (status, _, _) = http_request(
            port,
            "POST",
            "/api/audio_unlock",
            &[("X-APBU-Session", &session)],
            b"{}",
        );
        assert_eq!(status, 200);
        let remote_tx = server
            .audio
            .commands()
            .into_iter()
            .rev()
            .find_map(|c| match c {
                AudioCommand::SetRemoteRouting {
                    remote_sink: Some(tx),
                    ..
                } => Some(tx),
                _ => None,
            })
            .expect("unlock should install remote sink");

        let mut sse = TcpStream::connect(("127.0.0.1", port)).unwrap();
        sse.set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        let req = format!(
            "GET /api/events?s={session} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: keep-alive\r\n\r\n"
        );
        sse.write_all(req.as_bytes()).unwrap();
        let mut acc = Vec::new();
        assert!(read_until(&mut sse, &mut acc, "event: state", Duration::from_secs(2)));

        // Switch to PC mode: must clear remote sink and unsuppress local output atomically.
        server.audio.clear();
        let (status, _, _) = http_request(
            port,
            "POST",
            "/api/settings",
            &[("X-APBU-Session", &session)],
            b"{\"audio_target\":\"pc\"}",
        );
        assert_eq!(status, 200);
        let cmds = server.audio.commands();
        assert!(cmds.iter().any(|c| matches!(
            c,
            AudioCommand::SetRemoteRouting {
                remote_sink: None,
                local_suppressed: false,
            }
        )));

        // In-flight clip arriving after switching to PC must be ignored.
        let _ = remote_tx.send(RemoteAudioEvent::Clip(RemoteAudioClip {
            seq: 99,
            clip_id: ClipId::NavRem10km,
            priority: tj_core::Priority::P2Normal,
            caption: std::sync::Arc::from("leaked"),
            duration_ms: 1000,
            interrupt: false,
            wav_bytes: std::sync::Arc::from(&b"RIFF"[..]),
        }));
        assert!(
            !read_until(&mut sse, &mut acc, "event: audio", Duration::from_millis(350)),
            "PC audio mode must never broadcast SSE audio events"
        );
        assert!(server.handle.shared.audio_by_seq(99).is_none());
    }

    #[test]
    fn same_session_sse_reconnect_closes_previous_subscriber() {
        let server = start_test_server(
            "sse_dedup",
            false,
            DEFAULT_HEARTBEAT_TIMEOUT,
            DEFAULT_WATCHDOG_INTERVAL,
        );
        let port = server.handle.port();
        let token = server.handle.snapshot().pairing_token;
        let session = pair(port, &token, "reconnect-phone");

        let mut streams = Vec::new();
        for _ in 0..4 {
            let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
            s.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
            let req = format!(
                "GET /api/events?s={session} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: keep-alive\r\n\r\n"
            );
            s.write_all(req.as_bytes()).unwrap();
            let mut acc = Vec::new();
            assert!(read_until(&mut s, &mut acc, "event: state", Duration::from_secs(2)));
            streams.push(s);
        }
        assert!(
            wait_until(Duration::from_secs(2), || {
                server
                    .handle
                    .shared
                    .subscribers
                    .lock()
                    .unwrap()
                    .len()
                    == 1
            }),
            "expected exactly 1 active SSE subscriber for the same session"
        );
        drop(streams);
    }

    #[test]
    fn apply_settings_returns_false_after_shutdown() {
        let server = start_test_server(
            "shutdown_settings",
            false,
            DEFAULT_HEARTBEAT_TIMEOUT,
            DEFAULT_WATCHDOG_INTERVAL,
        );
        server.handle.shutdown();
        let mut req = HttpRequest {
            method: "POST".to_string(),
            path: "/api/settings".to_string(),
            query: BTreeMap::new(),
            headers: BTreeMap::new(),
            body: br#"{"muted":true}"#.to_vec(),
        };
        let patch = parse_settings_patch(&req.body).unwrap();
        let before = server.store.snapshot().audio.muted;
        assert!(!server.handle.shared.apply_settings(patch));
        assert_eq!(server.store.snapshot().audio.muted, before);
        req.body.clear();
    }

    #[test]
    fn watchdog_updates_connection_state_in_pc_audio_mode_without_disconnect_clip() {
        let server = start_test_server(
            "watchdog_pc",
            false,
            Duration::from_millis(150),
            Duration::from_millis(50),
        );
        let port = server.handle.port();
        let token = server.handle.snapshot().pairing_token;
        let session = pair(port, &token, "pc-watchdog-phone");
        let (status, _, _) = http_request(
            port,
            "POST",
            "/api/settings",
            &[("X-APBU-Session", &session)],
            b"{\"audio_target\":\"pc\"}",
        );
        assert_eq!(status, 200);
        server.audio.clear();
        assert!(
            wait_until(Duration::from_secs(2), || {
                server.handle.snapshot().connection == MobileConnectionState::Fallback
            }),
            "watchdog should mark session Fallback even in PC audio mode"
        );
        assert!(
            !server.audio.commands().iter().any(|c| matches!(
                c,
                AudioCommand::PlaySystemClip {
                    clip: ClipId::MobileNavDisconnected,
                    ..
                }
            )),
            "PC audio mode must not play MobileNavDisconnected on timeout"
        );
    }

    #[test]
    fn keepalive_mp4_serves_200_and_range_206_and_static_uses_no_store() {
        let server = start_test_server(
            "keepalive_mp4",
            false,
            DEFAULT_HEARTBEAT_TIMEOUT,
            DEFAULT_WATCHDOG_INTERVAL,
        );
        let port = server.handle.port();

        let (status, headers, body) = http_request(port, "GET", "/keepalive.mp4", &[], b"");
        assert_eq!(status, 200);
        assert!(body.len() <= 4096, "keepalive.mp4 too large: {}", body.len());
        let h_lower = headers.to_ascii_lowercase();
        assert!(h_lower.contains("content-type: video/mp4"), "headers: {headers}");
        assert!(h_lower.contains("accept-ranges: bytes"), "headers: {headers}");
        assert!(h_lower.contains("cache-control: no-store"), "headers: {headers}");
        assert!(body.windows(4).any(|w| w == b"ftyp"));
        assert!(body.windows(4).any(|w| w == b"moov"));
        assert!(body.windows(4).any(|w| w == b"mdat"));

        let (status_r, headers_r, body_r) = http_request(
            port,
            "GET",
            "/keepalive.mp4",
            &[("Range", "bytes=0-15")],
            b"",
        );
        assert_eq!(status_r, 206);
        assert_eq!(body_r.len(), 16);
        assert_eq!(body_r, &body[..16]);
        let expected_range = format!("content-range: bytes 0-15/{}", body.len());
        assert!(
            headers_r.to_ascii_lowercase().contains(&expected_range),
            "headers: {headers_r}"
        );

        let (status_bad, _, _) = http_request(
            port,
            "GET",
            "/keepalive.mp4",
            &[("Range", "bytes=99999-100000")],
            b"",
        );
        assert_eq!(status_bad, 416);

        for path in ["/", "/app.css", "/app.js", "/manifest.webmanifest", "/icon.svg"] {
            let (st, hdrs, _) = http_request(port, "GET", path, &[], b"");
            assert_eq!(st, 200, "GET {path} failed");
            assert!(
                hdrs.to_ascii_lowercase().contains("cache-control: no-store"),
                "GET {path} should use Cache-Control: no-store; got: {hdrs}"
            );
        }

        // HEAD /keepalive.mp4 returns complete headers with empty body.
        let (head_st, head_hdrs, head_body) =
            http_request(port, "HEAD", "/keepalive.mp4", &[], b"");
        assert_eq!(head_st, 200);
        assert!(head_body.is_empty(), "HEAD must not send body");
        let hl = head_hdrs.to_ascii_lowercase();
        assert!(hl.contains(&format!("content-length: {}", body.len())));
        assert!(hl.contains("accept-ranges: bytes"));
    }

    #[test]
    fn sse_replays_recent_audio_pushes_clear_and_blocks_displaced_repair() {
        let server = start_test_server(
            "r4_sse_pair",
            false,
            DEFAULT_HEARTBEAT_TIMEOUT,
            DEFAULT_WATCHDOG_INTERVAL,
        );
        let port = server.handle.port();
        let token = server.handle.snapshot().pairing_token;

        // Phone A pairs and unlocks audio.
        let sess_a = pair(port, &token, "phone-a");
        let (st, _, _) = http_request(
            port,
            "POST",
            "/api/audio_unlock",
            &[("X-APBU-Session", &sess_a)],
            b"{}",
        );
        assert_eq!(st, 200);
        let remote_tx = server
            .audio
            .commands()
            .into_iter()
            .rev()
            .find_map(|c| match c {
                AudioCommand::SetRemoteRouting {
                    remote_sink: Some(tx),
                    ..
                } => Some(tx),
                _ => None,
            })
            .unwrap();

        // Same-client repair succeeds without emitting ClientDisplaced.
        server.events.lock().unwrap().clear();
        let body_self_repair =
            format!(r#"{{"token":"{token}","client_id":"phone-a","repair":true}}"#);
        let (st, _, resp) = http_request(
            port,
            "POST",
            "/api/pair",
            &[],
            body_self_repair.as_bytes(),
        );
        assert_eq!(st, 200);
        let sess_a2 = parse_json(std::str::from_utf8(&resp).unwrap())
            .unwrap()
            .get("session")
            .and_then(JsonValue::as_str)
            .unwrap()
            .to_string();
        assert!(
            !server
                .events
                .lock()
                .unwrap()
                .contains(&MobileDesktopEvent::ClientDisplaced),
            "same-client repair must not emit ClientDisplaced"
        );
        let (st, _, _) = http_request(
            port,
            "POST",
            "/api/audio_unlock",
            &[("X-APBU-Session", &sess_a2)],
            b"{}",
        );
        assert_eq!(st, 200);

        // Emit clip #11 and #12 while SSE is disconnected; reconnect with ?after=11 must replay #12 only.
        for seq in [11u64, 12u64] {
            remote_tx
                .send(RemoteAudioEvent::Clip(RemoteAudioClip {
                    seq,
                    clip_id: ClipId::NavRem10km,
                    priority: tj_core::Priority::P2Normal,
                    caption: std::sync::Arc::from(format!("c{seq}")),
                    duration_ms: 1000,
                    interrupt: false,
                    wav_bytes: std::sync::Arc::from(&b"RIFF"[..]),
                }))
                .unwrap();
        }
        assert!(wait_until(Duration::from_secs(2), || {
            server.handle.shared.audio_by_seq(12).is_some()
        }));

        let mut sse = TcpStream::connect(("127.0.0.1", port)).unwrap();
        sse.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
        let req = format!(
            "GET /api/events?s={sess_a2}&after=11 HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: keep-alive\r\n\r\n"
        );
        sse.write_all(req.as_bytes()).unwrap();
        let mut acc = Vec::new();
        assert!(read_until(&mut sse, &mut acc, "event: audio", Duration::from_secs(2)));
        let (_, decoded, _) = decode_chunked_prefix(&acc);
        assert!(decoded.contains("/api/audio/12.wav"), "decoded={decoded}");
        assert!(!decoded.contains("/api/audio/11.wav"), "decoded={decoded}");

        // Clear event pushes event: clear and wipes ring.
        remote_tx.send(RemoteAudioEvent::Clear { hard: true }).unwrap();
        assert!(read_until(&mut sse, &mut acc, "event: clear", Duration::from_secs(2)));
        assert!(server.handle.shared.audio_by_seq(12).is_none());

        // Phone B takes over; phone A's repair:true gets 409 displaced, manual scan takes over.
        let _sess_b = pair(port, &token, "phone-b");
        let (st_repair, _, resp_repair) = http_request(
            port,
            "POST",
            "/api/pair",
            &[],
            body_self_repair.as_bytes(),
        );
        assert_eq!(st_repair, 409);
        assert!(String::from_utf8_lossy(&resp_repair).contains("displaced"));

        let body_manual = format!(r#"{{"token":"{token}","client_id":"phone-a"}}"#);
        let (st_manual, _, _) =
            http_request(port, "POST", "/api/pair", &[], body_manual.as_bytes());
        assert_eq!(st_manual, 200);
        drop(sse);
    }

    #[test]
    fn random_hex_produces_valid_unique_hex_strings() {
        assert_eq!(random_hex(0), "");
        let a = random_hex(16);
        let b = random_hex(32);
        let c = random_hex(32);
        assert_eq!(a.len(), 32);
        assert_eq!(b.len(), 64);
        assert_eq!(c.len(), 64);
        for s in [&a, &b, &c] {
            assert!(
                s.bytes()
                    .all(|ch| ch.is_ascii_digit() || (b'a'..=b'f').contains(&ch)),
                "unexpected non-hex char in {s}"
            );
        }
        assert_ne!(b, c);
    }

    #[test]
    fn routing_lock_serializes_sync_audio_routing_before_shutdown_clear() {
        struct GatedVoiceOutput {
            arm_next_phone: AtomicBool,
            entered_tx: Sender<()>,
            release_rx: Receiver<()>,
            routing_events: StdMutex<Vec<(bool, bool)>>,
        }

        impl VoiceOutput for GatedVoiceOutput {
            fn enqueue(&self, _req: tj_core::VoiceRequest) {}

            fn send_command(&self, cmd: AudioCommand) {
                if let AudioCommand::SetRemoteRouting {
                    remote_sink,
                    local_suppressed,
                } = cmd
                {
                    let has_sink = remote_sink.is_some();
                    if has_sink && self.arm_next_phone.swap(false, Ordering::SeqCst) {
                        let _ = self.entered_tx.send(());
                        let _ = self.release_rx.recv();
                    }
                    self.routing_events
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push((has_sink, local_suppressed));
                }
            }

            fn status(&self) -> tj_audio::AudioStatus {
                tj_audio::AudioStatus::default()
            }

            fn shutdown(&self) {}
        }

        let dir = temp_dir("routing_lock");
        let config_path = dir.join("config.toml");
        let themes_dir = dir.join("themes");
        fs::create_dir_all(&themes_dir).unwrap();
        let (engine_tx, _engine_rx) = bounded::<AppCommand>(32);
        let (entered_tx, entered_rx) = bounded::<()>(1);
        let (release_tx, release_rx) = bounded::<()>(1);
        let audio = Arc::new(GatedVoiceOutput {
            arm_next_phone: AtomicBool::new(false),
            entered_tx,
            release_rx,
            routing_events: StdMutex::new(Vec::new()),
        });
        let audio_dyn: Arc<dyn VoiceOutput> = audio.clone();
        let store = AppConfigStore::new(
            config_path,
            UserConfig::default(),
            engine_tx,
            Arc::clone(&audio_dyn),
            false,
        );
        let vm = Arc::new(RwLock::new(initial_vm()));
        let handle = Arc::new(
            MobileServerHandle::start(
                MobileServerParams::new(store.clone(), audio_dyn, vm, themes_dir, false)
                    .with_bind_addr("127.0.0.1:0".parse().unwrap()),
            )
            .unwrap(),
        );
        let port = handle.port();
        let token = handle.snapshot().pairing_token;
        let session = pair(port, &token, "race-phone");
        let (st, _, _) = http_request(
            port,
            "POST",
            "/api/audio_unlock",
            &[("X-APBU-Session", &session)],
            b"{}",
        );
        assert_eq!(st, 200);
        audio.routing_events.lock().unwrap().clear();

        // Force the next phone-routed SetRemoteRouting call to pause inside send_command.
        audio.arm_next_phone.store(true, Ordering::SeqCst);
        let sync_shared = Arc::clone(&handle.shared);
        let sync_thread = thread::spawn(move || sync_shared.sync_audio_routing());
        entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();

        let (done_tx, done_rx) = bounded::<()>(1);
        let shutdown_handle = Arc::clone(&handle);
        let shutdown_thread = thread::spawn(move || {
            shutdown_handle.shutdown();
            let _ = done_tx.send(());
        });

        // Shutdown must wait for routing_lock while the in-flight sync holds it.
        assert!(
            done_rx.recv_timeout(Duration::from_millis(50)).is_err(),
            "shutdown cleared routing while sync_audio_routing held routing_lock"
        );
        let _ = release_tx.send(());
        sync_thread.join().unwrap();
        shutdown_thread.join().unwrap();

        let events = audio.routing_events.lock().unwrap().clone();
        assert_eq!(events, vec![(true, true), (false, false)]);

        store.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }
}
