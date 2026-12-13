use super::super::rtp::SrtpCredentials;
use super::super::{IrohStream, RtpStream, StreamViewer, VideoCodec};
use super::{CameraStreamManager, ReceivedCameraFrame, StreamInfo, ViewerSession, lease_last_seen};
use crate::{
    camera::{STREAM_ANNOUNCE_STALE_AFTER, stream_announcement_is_fresh},
    felrax_message::{CameraSignal, CameraSignalType, StreamAnnounce, StreamTransport},
    group::GroupId,
    map::{CameraUiEvent, MapStateHandle},
    profile::Identity,
    time::now_ts,
};
use std::collections::HashSet;
use web_time::Instant;
impl CameraStreamManager {
    pub fn decoder_error(&self, stream_uid: &str) -> Option<String> {
        self.viewers
            .get(stream_uid)
            .and_then(|session| session.viewer.decoder_error())
    }

    pub fn poll_frames(&mut self) -> Vec<ReceivedCameraFrame> {
        let mut updates = Vec::new();
        let mut recovered = Vec::new();
        for (stream_uid, session) in &mut self.viewers {
            let mut latest = None;
            let mut frames_received = 0;
            while let Ok(frame) = session.viewer.frame_rx.try_recv() {
                latest = Some(frame);
                frames_received += 1;
            }
            if let Some(frame) = latest {
                if session.last_frame_time.is_none() {
                    log::info!(
                        "Camera viewer produced its first decoded frame uid={} generation={} startup_ms={} size={}x{}",
                        stream_uid,
                        session.generation,
                        session.started_at.elapsed().as_millis(),
                        frame.width,
                        frame.height
                    );
                }
                session.last_frame_time = Some(Instant::now());
                recovered.push(stream_uid.clone());
                updates.push(ReceivedCameraFrame {
                    stream_uid: stream_uid.clone(),
                    generation: session.generation,
                    frame,
                    frames_received,
                });
            }
        }
        for stream_uid in recovered {
            self.retry_states.remove(&stream_uid);
        }
        updates
    }

    pub fn poll_network_events(
        &mut self,
        map_state: &MapStateHandle,
        identity: Identity,
        static_group_ids: &HashSet<GroupId>,
    ) -> Option<bool> {
        let identity_changed = self
            .identity
            .as_ref()
            .is_some_and(|current| current.uid != identity.uid);
        if identity_changed {
            for session in self.viewers.values() {
                session.viewer.stop();
            }
            self.viewers.clear();
            self.retry_states.clear();
        }
        self.identity = Some(identity.clone());
        let Some(state) = map_state.try_read() else {
            if identity_changed {
                self.start_watched_viewers();
            }
            return None;
        };
        let events = state.take_camera_ui_events();
        drop(state);
        let changed = !events.is_empty();
        for event in events {
            match event {
                CameraUiEvent::Stream {
                    group_id,
                    stream,
                    callsign,
                    sent_at,
                } => {
                    self.upsert_stream(group_id, &stream, &callsign, sent_at);
                }
                CameraUiEvent::IrohOffer {
                    group_id,
                    signal,
                    callsign,
                } => {
                    if (!signal.to_uid.is_empty() && signal.to_uid != identity.uid)
                        || signal.from_uid == identity.uid
                    {
                        continue;
                    }
                    if CameraSignalType::try_from(signal.r#type).ok()
                        != Some(CameraSignalType::Offer)
                    {
                        continue;
                    }
                    use base64::Engine as _;
                    let sent_at = signal.ts_ms.max(0) as u64 / 1_000;
                    let now = now_ts().seconds.max(0) as u64;
                    if !stream_announcement_is_fresh(sent_at, now)
                        || self
                            .announcement_times
                            .get(&(signal.from_uid.clone(), group_id))
                            .is_some_and(|previous| *previous > sent_at)
                    {
                        continue;
                    }
                    if signal.payload.starts_with("SRTP1:") {
                        if !static_group_ids.contains(&group_id) {
                            log::warn!(
                                "Ignoring SRTP key offer outside an encrypted Felrax group sender={}",
                                signal.from_uid
                            );
                            continue;
                        }
                        if let Err(error) = self.on_srtp_offer(
                            group_id,
                            &signal.from_uid,
                            &signal.payload,
                            VideoCodec::from_wire(signal.video_codec),
                        ) {
                            log::warn!(
                                "Ignoring invalid SRTP camera offer from={}: {error}",
                                signal.from_uid
                            );
                        }
                        continue;
                    }
                    match base64::engine::general_purpose::STANDARD.decode(&signal.payload) {
                        Ok(ticket) => self.on_iroh_offer(
                            ticket,
                            &signal,
                            group_id,
                            &callsign,
                            identity.clone(),
                        ),
                        Err(error) => log::warn!(
                            "Ignoring invalid camera stream offer from={}: {error}",
                            signal.from_uid
                        ),
                    }
                }
            }
        }
        if changed || identity_changed {
            self.fill_automatic_watchers();
            self.start_watched_viewers();
        }
        Some(changed)
    }

    pub fn tick_removals(&mut self) -> bool {
        let previous_count = self.streams.len();
        let now_seconds = now_ts().seconds.max(0) as u64;
        self.announcement_times
            .retain(|_, sent_at| stream_announcement_is_fresh(*sent_at, now_seconds));
        let now = Instant::now();
        let mut expired_groups = Vec::new();
        let mut expired_streams = Vec::new();
        for (stream_uid, groups) in &mut self.stream_groups {
            groups.retain(|group_id, last_seen| {
                let active = now.duration_since(*last_seen) < STREAM_ANNOUNCE_STALE_AFTER;
                if !active {
                    expired_groups.push((stream_uid.clone(), *group_id));
                }
                active
            });
            if groups.is_empty() {
                expired_streams.push(stream_uid.clone());
            }
        }
        for (stream_uid, group_id) in expired_groups {
            self.rtp_credentials.remove(&(stream_uid, group_id));
        }
        for stream_uid in expired_streams {
            self.stream_groups.remove(&stream_uid);
            self.pending_removal
                .entry(stream_uid)
                .or_insert_with(Instant::now);
        }

        self.retry_stopped_viewers(now);

        self.pending_removal.retain(|stream_uid, since| {
            if now.duration_since(*since).as_secs() < 1 {
                return true;
            }
            if let Some(session) = self.viewers.get(stream_uid) {
                session.viewer.stop();
            }
            self.streams.remove(stream_uid);
            self.viewers.remove(stream_uid);
            self.active_tickets.remove(stream_uid);
            self.stream_groups.remove(stream_uid);
            self.callsigns.remove(stream_uid);
            self.rtp_credentials.retain(|(uid, _), _| uid != stream_uid);
            self.watched_streams.retain(|uid| uid != stream_uid);
            self.retry_states.remove(stream_uid);
            log::info!("Stream {stream_uid} expired or deactivated and was removed");
            false
        });
        self.streams.len() != previous_count
    }

    pub(super) fn upsert_stream(
        &mut self,
        group_id: GroupId,
        stream: &StreamAnnounce,
        callsign: &str,
        sent_at: u64,
    ) {
        let now = now_ts().seconds.max(0) as u64;
        if !stream_announcement_is_fresh(sent_at, now) {
            return;
        }
        let key = (stream.stream_uid.clone(), group_id);
        if self
            .announcement_times
            .get(&key)
            .is_some_and(|previous| *previous > sent_at)
        {
            return;
        }
        self.announcement_times.insert(key, sent_at);
        let last_seen = lease_last_seen(sent_at);
        if stream.active {
            self.stream_groups
                .entry(stream.stream_uid.clone())
                .or_default()
                .insert(group_id, last_seen);
            self.callsigns
                .insert(stream.stream_uid.clone(), callsign.to_owned());
            self.upsert_active_stream(group_id, stream, callsign);
        } else {
            self.rtp_credentials
                .remove(&(stream.stream_uid.clone(), group_id));
            if let Some(groups) = self.stream_groups.get_mut(&stream.stream_uid) {
                groups.remove(&group_id);
                if groups.is_empty() {
                    self.stream_groups.remove(&stream.stream_uid);
                    self.pending_removal
                        .entry(stream.stream_uid.clone())
                        .or_insert_with(Instant::now);
                }
            } else if self.streams.contains_key(&stream.stream_uid)
                || self.viewers.contains_key(&stream.stream_uid)
            {
                self.pending_removal
                    .entry(stream.stream_uid.clone())
                    .or_insert_with(Instant::now);
            }
        }
    }

    fn on_iroh_offer(
        &mut self,
        ticket_bytes: Vec<u8>,
        signal: &CameraSignal,
        group_id: GroupId,
        callsign: &str,
        identity: Identity,
    ) {
        let from_uid = signal.from_uid.as_str();
        let sent_at = signal.ts_ms.max(0) as u64 / 1_000;
        let codec = VideoCodec::from_wire(signal.video_codec);
        self.pending_removal.remove(from_uid);
        self.stream_groups
            .entry(from_uid.to_owned())
            .or_default()
            .insert(group_id, lease_last_seen(sent_at));
        let ticket_changed = self.active_tickets.get(from_uid) != Some(&ticket_bytes);
        if ticket_changed {
            let restart_viewer = self
                .viewers
                .get(from_uid)
                .is_some_and(ViewerSession::should_restart_for_updated_offer);
            if restart_viewer {
                self.stop_viewer(from_uid);
            }
            log::info!("IROH offer updated from={from_uid} restart_viewer={restart_viewer}");
        }
        self.callsigns
            .insert(from_uid.to_owned(), callsign.to_owned());
        self.active_tickets
            .insert(from_uid.to_owned(), ticket_bytes.clone());
        self.streams
            .entry(from_uid.to_owned())
            .or_insert(StreamInfo {
                stream_uid: from_uid.to_owned(),
                is_rtp: false,
                multicast_group: String::new(),
                rtp_port: 0,
                callsign: callsign.to_owned(),
                codec,
            });
        if let Some(stream) = self.streams.get_mut(from_uid) {
            stream.is_rtp = false;
            stream.multicast_group.clear();
            stream.rtp_port = 0;
            stream.callsign = callsign.to_owned();
            stream.codec = codec;
        }
        self.identity = Some(identity);
        if self.watching && self.is_watched(from_uid) {
            self.start_watched_viewer(from_uid, false);
        }
    }

    pub(super) fn open_iroh(
        &mut self,
        ticket_bytes: Vec<u8>,
        sender_uid: &str,
        identity: Identity,
        codec: VideoCodec,
    ) {
        if !self.watching || !self.is_watched(sender_uid) {
            return;
        }
        if self.viewers.contains_key(sender_uid) {
            return;
        }
        let transport = Box::new(IrohStream::new(
            ticket_bytes,
            sender_uid.to_owned(),
            identity,
            codec,
        ));
        let viewer = StreamViewer::start(transport, sender_uid, codec);
        self.insert_viewer(sender_uid.to_owned(), viewer);
    }

    fn on_srtp_offer(
        &mut self,
        group_id: GroupId,
        from_uid: &str,
        payload: &str,
        codec: VideoCodec,
    ) -> Result<(), String> {
        use base64::Engine as _;

        let encoded = payload
            .strip_prefix("SRTP1:")
            .ok_or_else(|| "missing SRTP offer version".to_owned())?;
        let mut material = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .map_err(|error| format!("invalid SRTP offer encoding: {error}"))?;
        if material.len() != 36 {
            material.fill(0);
            return Err("invalid SRTP AES-128-GCM key material length".to_owned());
        }
        let mut key = [0; 16];
        let mut salt = [0; 12];
        key.copy_from_slice(&material[..16]);
        salt.copy_from_slice(&material[16..28]);
        let ssrc = u32::from_be_bytes(material[28..32].try_into().unwrap());
        let rollover_counter = u32::from_be_bytes(material[32..36].try_into().unwrap());
        material.fill(0);
        let credentials = SrtpCredentials::new(key, salt, ssrc, rollover_counter);
        let credential_key = (from_uid.to_owned(), group_id);
        if self
            .rtp_credentials
            .get(&credential_key)
            .is_some_and(|current| {
                current.same_media_key(&credentials)
                    && current.rollover_counter() > credentials.rollover_counter()
            })
        {
            return Ok(());
        }
        self.rtp_credentials
            .insert(credential_key, credentials.clone());
        if let Some(stream) = self.streams.get_mut(from_uid) {
            stream.codec = codec;
        }
        if self.watching
            && self.is_watched(from_uid)
            && let Some(stream) = self.streams.get(from_uid).cloned()
            && stream.is_rtp
            && self
                .stream_groups
                .get(from_uid)
                .is_some_and(|groups| groups.contains_key(&group_id))
        {
            self.open_rtp(stream, credentials);
        }
        Ok(())
    }

    pub(super) fn open_rtp(&mut self, stream: StreamInfo, credentials: SrtpCredentials) {
        let Ok(port) = u16::try_from(stream.rtp_port) else {
            log::warn!("Ignoring RTP stream with invalid port {}", stream.rtp_port);
            return;
        };
        if port < 1024 {
            log::warn!("Ignoring RTP stream with invalid port {port}");
            return;
        }
        let ssrc = credentials.ssrc().to_be_bytes();
        let rollover_counter = credentials.rollover_counter().to_be_bytes();
        let ticket = [
            credentials.key().as_slice(),
            credentials.salt().as_slice(),
            &ssrc,
            &rollover_counter,
        ]
        .concat();
        if self.active_tickets.get(&stream.stream_uid) == Some(&ticket)
            && self.viewers.contains_key(&stream.stream_uid)
        {
            return;
        }
        if let Some(current) = self.active_tickets.get(&stream.stream_uid)
            && current.len() == 36
            && current[..32] == ticket[..32]
            && self.viewers.contains_key(&stream.stream_uid)
        {
            self.active_tickets
                .insert(stream.stream_uid.clone(), ticket);
            return;
        }
        self.active_tickets
            .insert(stream.stream_uid.clone(), ticket);
        if !self.watching || !self.is_watched(&stream.stream_uid) {
            return;
        }
        self.stop_viewer(&stream.stream_uid);
        let transport = Box::new(RtpStream::new(
            &stream.multicast_group,
            port,
            credentials,
            stream.codec,
        ));
        let viewer = StreamViewer::start(transport, &stream.stream_uid, stream.codec);
        self.insert_viewer(stream.stream_uid.clone(), viewer);
    }

    fn upsert_active_stream(&mut self, group_id: GroupId, stream: &StreamAnnounce, callsign: &str) {
        self.pending_removal.remove(&stream.stream_uid);
        let is_rtp = stream.transport == StreamTransport::RtpUdp as i32;
        let callsign = if callsign.trim().is_empty() {
            self.callsigns
                .get(&stream.stream_uid)
                .cloned()
                .unwrap_or_else(|| "Group member".to_owned())
        } else {
            callsign.to_owned()
        };
        let previous = self.streams.get(&stream.stream_uid).cloned();
        self.streams.insert(
            stream.stream_uid.clone(),
            StreamInfo {
                stream_uid: stream.stream_uid.clone(),
                is_rtp,
                multicast_group: stream.multicast_group.clone(),
                rtp_port: stream.rtp_port,
                callsign,
                codec: VideoCodec::from_wire(stream.video_codec),
            },
        );
        if is_rtp
            && let Some(credentials) = self
                .rtp_credentials
                .get(&(stream.stream_uid.clone(), group_id))
                .cloned()
            && let Some(info) = self.streams.get(&stream.stream_uid).cloned()
        {
            let source_changed = previous.as_ref().is_some_and(|previous| {
                !previous.is_rtp
                    || previous.multicast_group != info.multicast_group
                    || previous.rtp_port != info.rtp_port
                    || previous.codec != info.codec
            });
            if source_changed {
                self.stop_viewer(&stream.stream_uid);
            }
            self.open_rtp(info, credentials);
        }
    }
}
