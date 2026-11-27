mod audio;

#[cfg(target_os = "android")]
use crate::platform::jni;
use crate::{
    envelope::EnvelopeBuilder,
    felrax_message::{CameraMediaKind, CameraSignal, CameraSignalType},
    group::{GroupId, MemberStatus},
    map::command_publish_policy,
    network::protocol_worker::{GroupMessageWorkerHandle, OutboundGroupMessage},
    profile::{ProfileStoreHandle, VoiceMode},
};
use audio::{AudioSession, DecodedFrame};
use base64::Engine as _;
use bytes::Bytes;
use crossbeam_channel::{Receiver, Sender, bounded};
use iroh::Watcher as _;
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::{runtime::Runtime, task::JoinHandle as TokioJoinHandle};

const VOICE_ALPN: &[u8] = b"felrax-voice";
const OFFER_REFRESH: Duration = Duration::from_secs(15);
const SIGNAL_MAX_AGE: Duration = Duration::from_secs(60);
const TRANSMITTER_STALE_AFTER: Duration = Duration::from_secs(45);

pub type VoiceServiceHandle = Arc<VoiceService>;

#[derive(Clone, Debug)]
pub struct VoiceSnapshot {
    pub active: bool,
    pub starting: bool,
    pub status: String,
    pub error: Option<String>,
    pub mode: VoiceMode,
    pub muted: bool,
    pub transmitting: bool,
    pub microphone_available: bool,
    pub receive_only: bool,
    pub active_groups: Vec<GroupId>,
    pub speakers: Vec<String>,
    pub volume: u8,
}

impl Default for VoiceSnapshot {
    fn default() -> Self {
        Self {
            active: false,
            starting: false,
            status: "Voice off".to_owned(),
            error: None,
            mode: VoiceMode::PushToTalk,
            muted: false,
            transmitting: false,
            microphone_available: false,
            receive_only: false,
            active_groups: Vec::new(),
            speakers: Vec::new(),
            volume: 80,
        }
    }
}

pub struct VoiceService {
    commands: Sender<VoiceCommand>,
    snapshot: Arc<RwLock<VoiceSnapshot>>,
    transmit: Arc<AtomicBool>,
    volume: Arc<AtomicU32>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl VoiceService {
    pub fn new(
        profile_store: ProfileStoreHandle,
        protocol_worker: GroupMessageWorkerHandle,
    ) -> Self {
        let settings = profile_store.profile().read().settings.clone();
        let initial = VoiceSnapshot {
            mode: settings.voice_mode,
            volume: settings.voice_volume.min(100),
            ..VoiceSnapshot::default()
        };
        let snapshot = Arc::new(RwLock::new(initial));
        let transmit = Arc::new(AtomicBool::new(false));
        let volume = Arc::new(AtomicU32::new(f32::from(snapshot.read().volume).to_bits()));
        let (commands, receiver) = bounded(128);
        let worker_snapshot = snapshot.clone();
        let worker_transmit = transmit.clone();
        let worker_volume = volume.clone();
        let worker = thread::Builder::new()
            .name("felrax-voice-service".to_owned())
            .spawn(move || {
                VoiceWorker::new(
                    profile_store,
                    protocol_worker,
                    worker_snapshot,
                    worker_transmit,
                    worker_volume,
                )
                .run(receiver);
            });
        let worker = match worker {
            Ok(worker) => Some(worker),
            Err(error) => {
                let mut state = snapshot.write();
                state.status = "Voice unavailable".to_owned();
                state.error = Some(format!("Unable to start voice service: {error}"));
                None
            }
        };
        Self {
            commands,
            snapshot,
            transmit,
            volume,
            worker: Mutex::new(worker),
        }
    }

    pub fn snapshot(&self) -> VoiceSnapshot {
        self.snapshot.read().clone()
    }

    pub fn start(&self, groups: Vec<GroupId>) {
        if groups.is_empty() {
            let mut state = self.snapshot.write();
            state.active_groups.clear();
            state.error = Some("Select at least one group for voice".to_owned());
            return;
        }
        if let Err(error) = set_microphone_foreground_active(true) {
            let mut state = self.snapshot.write();
            state.error = Some(error);
            return;
        }
        {
            let mut state = self.snapshot.write();
            state.starting = true;
            state.status = "Starting voice…".to_owned();
            state.error = None;
            state.active_groups.clone_from(&groups);
        }
        if self.commands.try_send(VoiceCommand::Start(groups)).is_err() {
            let _ = set_microphone_foreground_active(false);
            let mut state = self.snapshot.write();
            state.starting = false;
            state.active_groups.clear();
            state.status = "Voice unavailable".to_owned();
            state.error = Some("The voice service is not accepting requests".to_owned());
        }
    }

    pub fn stop(&self) {
        let _ = set_microphone_foreground_active(false);
        self.transmit.store(false, Ordering::Release);
        {
            let mut state = self.snapshot.write();
            state.active = false;
            state.starting = false;
            state.transmitting = false;
            state.receive_only = false;
            state.active_groups.clear();
            state.status = "Voice off".to_owned();
            state.speakers.clear();
            state.error = None;
        }
        let _ = self.commands.try_send(VoiceCommand::Stop);
    }

    pub fn set_mode(&self, mode: VoiceMode) {
        self.snapshot.write().mode = mode;
        self.update_transmit_state(false);
    }

    pub fn set_ptt_held(&self, held: bool) {
        self.update_transmit_state(held);
    }

    pub fn set_muted(&self, muted: bool) {
        self.snapshot.write().muted = muted;
        self.update_transmit_state(false);
    }

    pub fn set_volume(&self, volume: u8) {
        let volume = volume.min(100);
        self.snapshot.write().volume = volume;
        self.volume
            .store(f32::from(volume).to_bits(), Ordering::Relaxed);
    }

    pub fn receive_signal(&self, group_id: GroupId, signal: CameraSignal, callsign: String) {
        let _ = self
            .commands
            .try_send(VoiceCommand::Signal(group_id, signal, callsign));
    }

    fn update_transmit_state(&self, ptt_held: bool) {
        let mut state = self.snapshot.write();
        state.transmitting = state.active
            && state.microphone_available
            && match state.mode {
                VoiceMode::PushToTalk => ptt_held,
                VoiceMode::AlwaysOn => !state.muted,
            };
        self.transmit.store(state.transmitting, Ordering::Release);
    }
}

impl Drop for VoiceService {
    fn drop(&mut self) {
        let _ = self.commands.send(VoiceCommand::Shutdown);
        if let Some(worker) = self.worker.get_mut().take() {
            let _ = worker.join();
        }
    }
}

enum VoiceCommand {
    Start(Vec<GroupId>),
    Stop,
    Signal(GroupId, CameraSignal, String),
    Shutdown,
}

struct VoiceWorker {
    profile_store: ProfileStoreHandle,
    protocol_worker: GroupMessageWorkerHandle,
    snapshot: Arc<RwLock<VoiceSnapshot>>,
    transmit: Arc<AtomicBool>,
    volume: Arc<AtomicU32>,
    session: Option<VoiceSession>,
}

impl VoiceWorker {
    fn new(
        profile_store: ProfileStoreHandle,
        protocol_worker: GroupMessageWorkerHandle,
        snapshot: Arc<RwLock<VoiceSnapshot>>,
        transmit: Arc<AtomicBool>,
        volume: Arc<AtomicU32>,
    ) -> Self {
        Self {
            profile_store,
            protocol_worker,
            snapshot,
            transmit,
            volume,
            session: None,
        }
    }

    fn run(mut self, commands: Receiver<VoiceCommand>) {
        let runtime = match tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
        {
            Ok(runtime) => runtime,
            Err(error) => {
                self.set_error(format!("Unable to start voice network runtime: {error}"));
                return;
            }
        };
        let mut membership_check_at = Instant::now();
        loop {
            match commands.recv_timeout(Duration::from_millis(10)) {
                Ok(VoiceCommand::Start(groups)) => self.start(&runtime, groups),
                Ok(VoiceCommand::Stop) => self.stop(&runtime),
                Ok(VoiceCommand::Signal(group, signal, callsign)) => {
                    self.handle_signal(&runtime, group, signal, callsign)
                }
                Ok(VoiceCommand::Shutdown)
                | Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                    self.stop(&runtime);
                    break;
                }
                Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
            }
            self.send_pending_packets();
            if let Some(session) = self.session.as_mut() {
                session.refresh_offer();
                session.prune_stale_transmitters();
                if membership_check_at.elapsed() >= Duration::from_secs(1) {
                    session.prune_group_memberships(&self.profile_store);
                    membership_check_at = Instant::now();
                }
            }
            if self
                .session
                .as_ref()
                .is_some_and(|session| session.receive_only && session.transmitters.is_empty())
            {
                self.stop(&runtime);
            }
            runtime.block_on(tokio::task::yield_now());
        }
    }

    fn start(&mut self, runtime: &Runtime, groups: Vec<GroupId>) {
        if self.session.is_some() {
            self.stop(runtime);
        }
        match VoiceSession::start(
            runtime,
            groups,
            true,
            self.profile_store.clone(),
            self.protocol_worker.clone(),
            self.snapshot.clone(),
            self.transmit.clone(),
            self.volume.clone(),
        ) {
            Ok(session) => {
                let mut state = self.snapshot.write();
                state.active = true;
                state.starting = false;
                state.microphone_available = session.audio.microphone_available();
                state.receive_only = false;
                state.active_groups.clone_from(&session.groups);
                state.status = if state.microphone_available {
                    "Voice active".to_owned()
                } else {
                    "Listening; microphone unavailable".to_owned()
                };
                state.error = session.input_error.clone();
                drop(state);
                self.session = Some(session);
                self.update_transmit(false);
            }
            Err(error) => self.set_error(error),
        }
    }

    fn start_receive(&mut self, runtime: &Runtime, group_id: GroupId) {
        if self.session.is_some() {
            return;
        }
        match VoiceSession::start(
            runtime,
            vec![group_id],
            false,
            self.profile_store.clone(),
            self.protocol_worker.clone(),
            self.snapshot.clone(),
            self.transmit.clone(),
            self.volume.clone(),
        ) {
            Ok(session) => {
                let mut state = self.snapshot.write();
                state.active = true;
                state.starting = false;
                state.microphone_available = false;
                state.receive_only = true;
                state.active_groups.clone_from(&session.groups);
                state.transmitting = false;
                state.status = "Listening to stream audio".to_owned();
                state.error = None;
                drop(state);
                self.session = Some(session);
            }
            Err(error) => self.set_error(error),
        }
    }

    fn stop(&mut self, runtime: &Runtime) {
        if let Some(session) = self.session.take() {
            publish_voice_signal(
                &self.profile_store,
                &self.protocol_worker,
                &session.groups,
                CameraSignalType::Leave,
                String::new(),
            );
            session.stop(runtime);
        }
        self.transmit.store(false, Ordering::Release);
        let _ = set_microphone_foreground_active(false);
        let mut state = self.snapshot.write();
        state.active = false;
        state.starting = false;
        state.transmitting = false;
        state.microphone_available = false;
        state.receive_only = false;
        state.active_groups.clear();
        state.speakers.clear();
        state.status = "Voice off".to_owned();
    }

    fn handle_signal(
        &mut self,
        runtime: &Runtime,
        group_id: GroupId,
        signal: CameraSignal,
        callsign: String,
    ) {
        let own_uid = self.profile_store.profile().read().identity.uid.clone();
        if signal.from_uid == own_uid
            || (!signal.to_uid.is_empty() && signal.to_uid != own_uid)
            || !self.active_group_member(group_id, &signal.from_uid)
        {
            return;
        }
        let signal_type = CameraSignalType::try_from(signal.r#type).ok();
        match signal_type {
            Some(CameraSignalType::Leave) => {
                let Some(session) = self.session.as_mut() else {
                    return;
                };
                if !session.groups.contains(&group_id) {
                    return;
                }
                session
                    .transmitters
                    .remove(&(group_id, signal.from_uid.clone()));
                session
                    .network
                    .remove_peer_from_group(&signal.from_uid, group_id);
                if session.receive_only && session.transmitters.is_empty() {
                    self.stop(runtime);
                }
            }
            Some(CameraSignalType::Offer) => {
                let age_ms = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as i64
                    - signal.ts_ms;
                if age_ms < 0 || age_ms as u128 > SIGNAL_MAX_AGE.as_millis() {
                    return;
                }
                let Ok(offer) = VoiceOffer::decode(&signal.payload) else {
                    log::debug!("Ignoring invalid voice offer from {}", signal.from_uid);
                    return;
                };
                if offer.can_transmit {
                    if self.session.is_none() {
                        self.start_receive(runtime, group_id);
                    } else if self
                        .session
                        .as_ref()
                        .is_some_and(|session| session.receive_only)
                    {
                        self.add_receive_group(group_id);
                    }
                }
                let Some(session) = self.session.as_mut() else {
                    return;
                };
                if !session.groups.contains(&group_id) {
                    return;
                }
                if offer.can_transmit {
                    session
                        .transmitters
                        .insert((group_id, signal.from_uid.clone()), Instant::now());
                }
                session.network.connect(
                    runtime,
                    group_id,
                    &signal.from_uid,
                    callsign,
                    &offer,
                    session.audio.decoded_frames.clone(),
                    self.snapshot.clone(),
                );
            }
            _ => {}
        }
    }

    fn add_receive_group(&mut self, group_id: GroupId) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if !session.receive_only || session.groups.contains(&group_id) {
            return;
        }
        session.add_receive_group(group_id);
        self.snapshot
            .write()
            .active_groups
            .clone_from(&session.groups);
    }

    fn active_group_member(&self, group_id: GroupId, member_uid: &str) -> bool {
        self.profile_store
            .profile()
            .read()
            .groups
            .send_group(group_id)
            .and_then(|group| group.members.get(member_uid))
            .is_some_and(|member| member.status == MemberStatus::Active)
    }

    fn send_pending_packets(&mut self) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        while let Ok(packet) = session.audio.encoded_packets.try_recv() {
            session.network.send_packet(packet);
        }
    }

    fn update_transmit(&self, ptt_held: bool) {
        let mut state = self.snapshot.write();
        state.transmitting = state.active
            && state.microphone_available
            && match state.mode {
                VoiceMode::PushToTalk => ptt_held,
                VoiceMode::AlwaysOn => !state.muted,
            };
        self.transmit.store(state.transmitting, Ordering::Release);
    }

    fn set_error(&self, error: String) {
        let _ = set_microphone_foreground_active(false);
        log::error!("Felrax voice startup failed: {error}");
        let mut state = self.snapshot.write();
        state.active = false;
        state.starting = false;
        state.receive_only = false;
        state.active_groups.clear();
        state.status = "Voice unavailable".to_owned();
        state.error = Some(error);
    }
}

fn set_microphone_foreground_active(active: bool) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        jni::set_microphone_foreground_active(active)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = active;
        Ok(())
    }
}

struct VoiceSession {
    groups: Vec<GroupId>,
    offer_payload: String,
    last_offer: Instant,
    receive_only: bool,
    transmitters: HashMap<(GroupId, String), Instant>,
    audio: AudioSession,
    network: VoiceNetwork,
    profile_store: ProfileStoreHandle,
    protocol_worker: GroupMessageWorkerHandle,
    input_error: Option<String>,
}

impl VoiceSession {
    fn start(
        runtime: &Runtime,
        groups: Vec<GroupId>,
        capture: bool,
        profile_store: ProfileStoreHandle,
        protocol_worker: GroupMessageWorkerHandle,
        snapshot: Arc<RwLock<VoiceSnapshot>>,
        transmit: Arc<AtomicBool>,
        volume: Arc<AtomicU32>,
    ) -> Result<Self, String> {
        let (audio, input_error) = AudioSession::start(capture, transmit, volume)?;
        let can_transmit = capture && audio.microphone_available();
        let own_uid = profile_store.profile().read().identity.uid.clone();
        let network = VoiceNetwork::start(
            runtime,
            own_uid,
            audio.decoded_frames.clone(),
            snapshot,
            can_transmit,
        )?;
        let offer_payload = network.offer_payload.clone();
        publish_voice_signal(
            &profile_store,
            &protocol_worker,
            &groups,
            CameraSignalType::Offer,
            offer_payload.clone(),
        );
        Ok(Self {
            groups,
            offer_payload,
            last_offer: Instant::now(),
            receive_only: !capture,
            transmitters: HashMap::new(),
            audio,
            network,
            profile_store,
            protocol_worker,
            input_error,
        })
    }

    fn add_receive_group(&mut self, group_id: GroupId) {
        self.groups.push(group_id);
        publish_voice_signal(
            &self.profile_store,
            &self.protocol_worker,
            &[group_id],
            CameraSignalType::Offer,
            self.offer_payload.clone(),
        );
    }

    fn prune_stale_transmitters(&mut self) {
        let stale = self
            .transmitters
            .iter()
            .filter(|(_, last_offer)| last_offer.elapsed() >= TRANSMITTER_STALE_AFTER)
            .map(|(peer, _)| peer.clone())
            .collect::<Vec<_>>();
        for (group_id, user) in stale {
            self.transmitters.remove(&(group_id, user.clone()));
            self.network.remove_peer_from_group(&user, group_id);
        }
    }

    fn prune_group_memberships(&mut self, profile_store: &ProfileStoreHandle) {
        self.network
            .prune_group_memberships(profile_store, &self.groups);
        let profile = profile_store.profile();
        let profile = profile.read();
        self.transmitters.retain(|(group_id, user), _| {
            profile
                .groups
                .send_group(*group_id)
                .and_then(|group| group.members.get(user))
                .is_some_and(|member| member.status == MemberStatus::Active)
        });
    }

    fn refresh_offer(&mut self) {
        if self.last_offer.elapsed() < OFFER_REFRESH {
            return;
        }
        publish_voice_signal(
            &self.profile_store,
            &self.protocol_worker,
            &self.groups,
            CameraSignalType::Offer,
            self.offer_payload.clone(),
        );
        self.last_offer = Instant::now();
    }

    fn stop(self, runtime: &Runtime) {
        self.network.stop(runtime);
    }
}

#[derive(Serialize, Deserialize)]
struct VoiceOffer {
    address: iroh::EndpointAddr,
    can_transmit: bool,
}

impl VoiceOffer {
    fn encode(address: &iroh::EndpointAddr, can_transmit: bool) -> Result<String, String> {
        let bytes = serde_json::to_vec(&Self {
            address: address.clone(),
            can_transmit,
        })
        .map_err(|error| format!("Unable to serialize voice endpoint address: {error}"))?;
        Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
    }

    fn decode(payload: &str) -> Result<Self, String> {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(payload)
            .map_err(|error| format!("Invalid voice offer encoding: {error}"))?;
        serde_json::from_slice(&bytes)
            .map_err(|error| format!("Invalid voice offer payload: {error}"))
    }
}

struct VoiceNetwork {
    endpoint: iroh::Endpoint,
    accept_task: TokioJoinHandle<()>,
    connections: Arc<Mutex<HashMap<String, iroh::endpoint::Connection>>>,
    connecting: Arc<Mutex<HashSet<String>>>,
    endpoint_users: Arc<Mutex<HashMap<[u8; 32], String>>>,
    callsigns: Arc<Mutex<BTreeMap<String, String>>>,
    connected_users: Arc<Mutex<HashSet<String>>>,
    peer_groups: Arc<Mutex<HashMap<String, HashSet<GroupId>>>>,
    own_uid: String,
    snapshot: Arc<RwLock<VoiceSnapshot>>,
    offer_payload: String,
}

impl VoiceNetwork {
    fn start(
        runtime: &Runtime,
        own_uid: String,
        decoded_frames: Sender<DecodedFrame>,
        snapshot: Arc<RwLock<VoiceSnapshot>>,
        can_transmit: bool,
    ) -> Result<Self, String> {
        let endpoint = runtime.block_on(async {
            tokio::time::timeout(
                Duration::from_secs(15),
                iroh::Endpoint::builder(iroh::endpoint::presets::N0)
                    .secret_key(iroh::SecretKey::generate())
                    .clear_address_lookup()
                    .alpns(vec![VOICE_ALPN.to_vec()])
                    .bind(),
            )
            .await
            .map_err(|_| "Voice Iroh endpoint bind timed out".to_owned())?
            .map_err(|error| format!("Unable to bind voice Iroh endpoint: {error}"))
        })?;
        let address = runtime.block_on(async {
            let mut watcher = endpoint.watch_addr();
            tokio::time::timeout(Duration::from_secs(8), async {
                loop {
                    let address = watcher.get();
                    if address.relay_urls().next().is_some() {
                        break address;
                    }
                    if watcher.updated().await.is_err() {
                        break address;
                    }
                }
            })
            .await
            .unwrap_or_else(|_| endpoint.addr())
        });
        let offer_payload = VoiceOffer::encode(&address, can_transmit)?;
        let connections = Arc::new(Mutex::new(HashMap::new()));
        let connecting = Arc::new(Mutex::new(HashSet::new()));
        let endpoint_users = Arc::new(Mutex::new(HashMap::new()));
        let callsigns = Arc::new(Mutex::new(BTreeMap::new()));
        let connected_users = Arc::new(Mutex::new(HashSet::new()));
        let peer_groups = Arc::new(Mutex::new(HashMap::new()));
        let accept_endpoint = endpoint.clone();
        let accept_connections = connections.clone();
        let accept_connecting = connecting.clone();
        let accept_users = endpoint_users.clone();
        let accept_callsigns = callsigns.clone();
        let accept_connected = connected_users.clone();
        let accept_snapshot = snapshot.clone();
        let accept_task = runtime.spawn(async move {
            accept_voice_connections(
                accept_endpoint,
                accept_connections,
                accept_connecting,
                accept_users,
                accept_callsigns,
                accept_connected,
                accept_snapshot,
                decoded_frames,
            )
            .await;
        });
        Ok(Self {
            endpoint,
            accept_task,
            connections,
            connecting,
            endpoint_users,
            callsigns,
            connected_users,
            peer_groups,
            own_uid,
            snapshot,
            offer_payload,
        })
    }

    fn connect(
        &self,
        runtime: &Runtime,
        group_id: GroupId,
        user: &str,
        callsign: String,
        offer: &VoiceOffer,
        decoded_frames: Sender<DecodedFrame>,
        snapshot: Arc<RwLock<VoiceSnapshot>>,
    ) {
        let address = offer.address.clone();
        let endpoint_id = *address.id.as_bytes();
        let mut endpoint_users = self.endpoint_users.lock();
        endpoint_users.retain(|_, endpoint_user| endpoint_user != user);
        endpoint_users.insert(endpoint_id, user.to_owned());
        drop(endpoint_users);
        self.peer_groups
            .lock()
            .entry(user.to_owned())
            .or_default()
            .insert(group_id);
        self.callsigns
            .lock()
            .insert(user.to_owned(), callsign.clone());
        self.update_speakers();

        if self.own_uid.as_str() >= user
            || self.connections.lock().contains_key(user)
            || !self.connecting.lock().insert(user.to_owned())
        {
            return;
        }

        let endpoint = self.endpoint.clone();
        let connections = self.connections.clone();
        let connecting = self.connecting.clone();
        let endpoint_users = self.endpoint_users.clone();
        let callsigns = self.callsigns.clone();
        let connected_users = self.connected_users.clone();
        let speaker = user.to_owned();
        runtime.spawn(async move {
            let result = tokio::time::timeout(
                Duration::from_secs(20),
                endpoint.connect(address, VOICE_ALPN),
            )
            .await;
            let connection = match result {
                Ok(Ok(connection)) => connection,
                Ok(Err(error)) => {
                    connecting.lock().remove(&speaker);
                    log::warn!("Unable to connect to voice peer {speaker}: {error}");
                    return;
                }
                Err(_) => {
                    connecting.lock().remove(&speaker);
                    log::warn!("Voice connection to {speaker} timed out");
                    return;
                }
            };
            register_voice_connection(
                speaker,
                connection,
                connections,
                connecting,
                endpoint_users,
                callsigns,
                connected_users,
                snapshot,
                decoded_frames,
            );
        });
    }

    fn send_packet(&self, packet: Vec<u8>) {
        let data = Bytes::from(packet);
        self.connections.lock().retain(|user, connection| {
            if let Err(error) = connection.send_datagram(data.clone()) {
                log::debug!("Dropping voice packet for {user}: {error}");
                return connection.close_reason().is_none();
            }
            true
        });
    }

    fn remove_peer_from_group(&self, user: &str, group_id: GroupId) {
        let remove_peer = {
            let mut peer_groups = self.peer_groups.lock();
            if let Some(groups) = peer_groups.get_mut(user) {
                groups.remove(&group_id);
                if groups.is_empty() {
                    peer_groups.remove(user);
                    true
                } else {
                    false
                }
            } else {
                true
            }
        };
        if remove_peer {
            self.remove_peer(user);
        }
    }

    fn remove_peer(&self, user: &str) {
        if let Some(connection) = self.connections.lock().remove(user) {
            connection.close(0u32.into(), b"voice stopped");
        }
        self.connecting.lock().remove(user);
        self.callsigns.lock().remove(user);
        self.connected_users.lock().remove(user);
        self.endpoint_users
            .lock()
            .retain(|_, endpoint_user| endpoint_user != user);
        self.peer_groups.lock().remove(user);
        self.refresh_snapshot();
    }

    fn prune_group_memberships(&self, profile_store: &ProfileStoreHandle, groups: &[GroupId]) {
        let active_members = {
            let profile = profile_store.profile();
            let profile = profile.read();
            let mut active_members = HashSet::new();
            for group_id in groups {
                if let Some(group) = profile.groups.send_group(*group_id) {
                    active_members.extend(
                        group
                            .members
                            .iter()
                            .filter(|(_, member)| member.status == MemberStatus::Active)
                            .map(|(uid, _)| (group.id, uid.clone())),
                    );
                }
            }
            active_members
        };
        let removed_users = {
            let mut peer_groups = self.peer_groups.lock();
            let mut removed = Vec::new();
            peer_groups.retain(|user, user_groups| {
                user_groups.retain(|group_id| active_members.contains(&(*group_id, user.clone())));
                if user_groups.is_empty() {
                    removed.push(user.clone());
                    false
                } else {
                    true
                }
            });
            removed
        };
        for user in removed_users {
            self.remove_peer(&user);
        }
    }

    fn update_speakers(&self) {
        self.refresh_snapshot();
    }

    fn refresh_snapshot(&self) {
        let callsigns = self.callsigns.lock().clone();
        let connected = self.connected_users.lock().clone();
        let mut speakers = connected
            .iter()
            .filter_map(|user| callsigns.get(user).cloned())
            .collect::<Vec<_>>();
        speakers.sort_unstable();
        self.snapshot.write().speakers = speakers;
    }

    fn stop(self, runtime: &Runtime) {
        self.accept_task.abort();
        for (_, connection) in self.connections.lock().drain() {
            connection.close(0u32.into(), b"voice stopped");
        }
        runtime.block_on(self.endpoint.close());
    }
}

fn register_voice_connection(
    user: String,
    connection: iroh::endpoint::Connection,
    connections: Arc<Mutex<HashMap<String, iroh::endpoint::Connection>>>,
    connecting: Arc<Mutex<HashSet<String>>>,
    endpoint_users: Arc<Mutex<HashMap<[u8; 32], String>>>,
    callsigns: Arc<Mutex<BTreeMap<String, String>>>,
    connected_users: Arc<Mutex<HashSet<String>>>,
    snapshot: Arc<RwLock<VoiceSnapshot>>,
    decoded_frames: Sender<DecodedFrame>,
) {
    connecting.lock().remove(&user);
    {
        let mut connections = connections.lock();
        if connections.contains_key(&user) {
            connection.close(0u32.into(), b"duplicate voice connection");
            return;
        }
        connections.insert(user.clone(), connection.clone());
    }
    connected_users.lock().insert(user.clone());
    update_voice_speakers(&callsigns, &connected_users, &snapshot);
    let remote_id = *connection.remote_id().as_bytes();
    endpoint_users.lock().insert(remote_id, user.clone());
    let reader_connections = connections.clone();
    let reader_connected = connected_users.clone();
    let reader_callsigns = callsigns.clone();
    let reader_endpoint_users = endpoint_users.clone();
    let reader_snapshot = snapshot.clone();
    tokio::spawn(async move {
        let mut decoder = match opus::Decoder::new(48_000, opus::Channels::Mono) {
            Ok(decoder) => decoder,
            Err(error) => {
                log::error!("Unable to initialize Opus voice decoder: {error}");
                connection.close(0u32.into(), b"voice decoder unavailable");
                return;
            }
        };
        let mut previous_sequence = None;
        while let Ok(packet) = connection.read_datagram().await {
            audio::decode_voice_packet(
                &mut decoder,
                packet.as_ref(),
                &mut previous_sequence,
                &user,
                &decoded_frames,
            );
        }
        let mut connections = reader_connections.lock();
        if connections
            .get(&user)
            .is_some_and(|active| active.remote_id() == connection.remote_id())
        {
            connections.remove(&user);
        }
        reader_connected.lock().remove(&user);
        reader_endpoint_users.lock().remove(&remote_id);
        update_voice_speakers(&reader_callsigns, &reader_connected, &reader_snapshot);
    });
}

async fn accept_voice_connections(
    endpoint: iroh::Endpoint,
    connections: Arc<Mutex<HashMap<String, iroh::endpoint::Connection>>>,
    connecting: Arc<Mutex<HashSet<String>>>,
    endpoint_users: Arc<Mutex<HashMap<[u8; 32], String>>>,
    callsigns: Arc<Mutex<BTreeMap<String, String>>>,
    connected_users: Arc<Mutex<HashSet<String>>>,
    snapshot: Arc<RwLock<VoiceSnapshot>>,
    decoded_frames: Sender<DecodedFrame>,
) {
    while let Some(incoming) = endpoint.accept().await {
        let connection = match incoming.await {
            Ok(connection) => connection,
            Err(error) => {
                log::debug!("Incoming voice connection failed: {error}");
                continue;
            }
        };
        let remote_id = *connection.remote_id().as_bytes();
        let Some(user) = endpoint_users.lock().get(&remote_id).cloned() else {
            connection.close(0u32.into(), b"no active Felrax voice offer");
            continue;
        };
        register_voice_connection(
            user,
            connection,
            connections.clone(),
            connecting.clone(),
            endpoint_users.clone(),
            callsigns.clone(),
            connected_users.clone(),
            snapshot.clone(),
            decoded_frames.clone(),
        );
    }
}

fn update_voice_speakers(
    callsigns: &Mutex<BTreeMap<String, String>>,
    connected_users: &Mutex<HashSet<String>>,
    snapshot: &RwLock<VoiceSnapshot>,
) {
    let callsigns = callsigns.lock().clone();
    let connected_users = connected_users.lock().clone();
    let mut speakers = connected_users
        .iter()
        .filter_map(|user| callsigns.get(user).cloned())
        .collect::<Vec<_>>();
    speakers.sort_unstable();
    snapshot.write().speakers = speakers;
}

fn publish_voice_signal(
    profile_store: &ProfileStoreHandle,
    protocol_worker: &GroupMessageWorkerHandle,
    groups: &[GroupId],
    signal_type: CameraSignalType,
    payload: String,
) {
    if profile_store.is_hosted_view() {
        return;
    }
    let (identity, destinations) = {
        let profile = profile_store.profile();
        let profile = profile.read();
        let destinations = groups
            .iter()
            .filter_map(|group_id| {
                profile.groups.send_group(*group_id).map(|group| {
                    (
                        group.id,
                        group.name.clone(),
                        group.key_epoch,
                        group.protocol,
                    )
                })
            })
            .collect::<Vec<_>>();
        (profile.identity.clone(), destinations)
    };
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64;
    let signal = CameraSignal {
        from_uid: identity.uid.clone(),
        to_uid: String::new(),
        r#type: signal_type as i32,
        payload,
        ts_ms: now_ms,
        video_codec: 0,
        media_kind: CameraMediaKind::Voice as i32,
    };
    let messages = destinations
        .into_iter()
        .map(|(group_id, group_name, epoch, protocol)| {
            let content =
                EnvelopeBuilder::camera_signal_command(&identity, group_id, 0, signal.clone());
            OutboundGroupMessage {
                group_id,
                group_name,
                protocol,
                epoch,
                summary: if signal_type == CameraSignalType::Offer {
                    "action=send kind=voice-offer".to_owned()
                } else {
                    "action=send kind=voice-leave".to_owned()
                },
                policy: command_publish_policy(&content, group_id, &identity.uid),
                content,
                sequence: 0,
                publication: None,
                object_id: None,
                is_pli: false,
            }
        })
        .collect();
    if !protocol_worker.submit_group_messages(messages) {
        log::error!("Unable to queue voice group signal");
    }
}

pub fn microphone_permission_granted() -> Result<bool, String> {
    #[cfg(target_os = "android")]
    {
        jni::microphone_permission_granted()
    }
    #[cfg(not(target_os = "android"))]
    {
        Ok(true)
    }
}

pub fn request_microphone_permission() -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        jni::request_microphone_permission()
    }
    #[cfg(not(target_os = "android"))]
    {
        Ok(())
    }
}
