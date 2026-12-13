mod events;

use super::rtp::SrtpCredentials;
use super::{RgbaFrame, StreamTransportState, StreamViewer, VideoCodec};
use crate::camera::STREAM_ANNOUNCE_STALE_AFTER;
use crate::group::GroupId;
use crate::profile::Identity;
use crate::time::now_ts;
use std::collections::HashMap;
use web_time::{Duration, Instant};

#[cfg(test)]
use crate::felrax_message::StreamAnnounce;

const MAX_ACTIVE_VIEWERS: usize = 2;
const STREAM_FRAME_STALE_AFTER: Duration = Duration::from_secs(5);

fn is_permanent_stream_failure(error: &str) -> bool {
    [
        "disabled in this build",
        "decoding is unavailable",
        "decoder is unavailable",
        "support is unavailable",
        "no working",
        "not supported on this platform",
        "invalid Iroh camera address",
        "identity does not match",
        "RTP address is not multicast",
        "invalid RTP multicast address",
        "invalid port",
    ]
    .iter()
    .any(|reason| error.contains(reason))
}

fn lease_last_seen(sent_at: u64) -> Instant {
    let now = now_ts().seconds.max(0) as u64;
    let age = now
        .saturating_sub(sent_at)
        .min(STREAM_ANNOUNCE_STALE_AFTER.as_secs());
    Instant::now() - Duration::from_secs(age)
}

#[derive(Clone)]
pub struct StreamInfo {
    pub stream_uid: String,
    pub is_rtp: bool,
    pub multicast_group: String,
    pub rtp_port: i32,
    pub callsign: String,
    pub codec: VideoCodec,
}

pub struct ReceivedCameraFrame {
    pub stream_uid: String,
    pub generation: u64,
    pub frame: RgbaFrame,
    pub frames_received: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamViewStatus {
    NotWatching,
    WaitingForOffer,
    Connecting,
    Connected,
    WaitingForKeyframe,
    Receiving,
    Live,
    Stalled,
    Retrying(String),
    Failed(String),
}

struct ViewerSession {
    viewer: StreamViewer,
    generation: u64,
    started_at: Instant,
    last_frame_time: Option<Instant>,
}

impl ViewerSession {
    fn new(viewer: StreamViewer, generation: u64) -> Self {
        Self {
            viewer,
            generation,
            started_at: Instant::now(),
            last_frame_time: None,
        }
    }

    fn should_restart_for_updated_offer(&self) -> bool {
        if self
            .viewer
            .decoder_error()
            .as_deref()
            .is_some_and(is_permanent_stream_failure)
        {
            return false;
        }

        match self.viewer.transport_state() {
            StreamTransportState::Failed(error) => !is_permanent_stream_failure(&error),
            StreamTransportState::Starting
            | StreamTransportState::Connecting
            | StreamTransportState::Connected
            | StreamTransportState::WaitingForKeyframe
            | StreamTransportState::Receiving
            | StreamTransportState::Reconnecting(_)
            | StreamTransportState::Stopped => true,
        }
    }
}

struct RetryState {
    attempts: u8,
    retry_at: Instant,
    last_error: String,
}

#[derive(Default)]
pub struct CameraStreamManager {
    streams: HashMap<String, StreamInfo>,
    viewers: HashMap<String, ViewerSession>,
    callsigns: HashMap<String, String>,
    pending_removal: HashMap<String, Instant>,
    stream_groups: HashMap<String, HashMap<GroupId, Instant>>,
    announcement_times: HashMap<(String, GroupId), u64>,
    active_tickets: HashMap<String, Vec<u8>>,
    rtp_credentials: HashMap<(String, GroupId), SrtpCredentials>,
    watched_streams: Vec<String>,
    watching: bool,
    automatic_watch: bool,
    manual_watch_selection: bool,
    identity: Option<Identity>,
    retry_states: HashMap<String, RetryState>,
    next_generation: u64,
}

impl CameraStreamManager {
    pub fn streams(&self) -> impl Iterator<Item = &StreamInfo> {
        self.streams.values()
    }

    pub fn stream_count(&self) -> usize {
        self.streams.len()
    }

    pub fn streams_empty(&self) -> bool {
        self.streams.is_empty()
    }

    pub fn has_active_viewers(&self) -> bool {
        self.watching
            && self
                .viewers
                .values()
                .any(|session| session.viewer.is_running())
    }

    pub fn max_active_viewers(&self) -> usize {
        MAX_ACTIVE_VIEWERS
    }

    pub fn is_watched(&self, stream_uid: &str) -> bool {
        self.watched_streams.iter().any(|uid| uid == stream_uid)
    }

    pub fn set_watching(&mut self, watching: bool) -> bool {
        if self.watching == watching {
            return false;
        }
        self.watching = watching;
        if !watching {
            for session in self.viewers.values() {
                session.viewer.stop();
            }
            self.viewers.clear();
            self.retry_states.clear();
            return true;
        }

        if self.watched_streams.is_empty() && !self.manual_watch_selection {
            self.automatic_watch = true;
        }
        self.fill_automatic_watchers();
        self.start_watched_viewers();
        true
    }

    pub fn set_watched(&mut self, stream_uid: &str, watched: bool) {
        self.manual_watch_selection = true;
        if !watched {
            self.automatic_watch = false;
            self.watched_streams.retain(|uid| uid != stream_uid);
            self.stop_viewer(stream_uid);
            return;
        }
        if !self.streams.contains_key(stream_uid) {
            return;
        }
        self.automatic_watch = false;
        if self.is_watched(stream_uid) {
            return;
        }
        if self.watched_streams.len() >= MAX_ACTIVE_VIEWERS {
            let evicted = self.watched_streams.remove(0);
            self.stop_viewer(&evicted);
        }
        self.watched_streams.push(stream_uid.to_owned());
        if self.watching {
            self.start_watched_viewer(stream_uid, false);
        }
    }

    pub fn view_status(&self, stream_uid: &str) -> StreamViewStatus {
        if !self.is_watched(stream_uid) {
            return StreamViewStatus::NotWatching;
        }
        let Some(session) = self.viewers.get(stream_uid) else {
            if let Some(retry) = self.retry_states.get(stream_uid) {
                return StreamViewStatus::Retrying(retry.last_error.clone());
            }
            return if self.has_source(stream_uid) {
                StreamViewStatus::Connecting
            } else {
                StreamViewStatus::WaitingForOffer
            };
        };
        if let Some(error) = session.viewer.decoder_error() {
            return StreamViewStatus::Failed(error);
        }
        if let Some(last_frame) = session.last_frame_time {
            return if last_frame.elapsed() < STREAM_FRAME_STALE_AFTER {
                StreamViewStatus::Live
            } else {
                StreamViewStatus::Stalled
            };
        }
        match session.viewer.transport_state() {
            StreamTransportState::Starting | StreamTransportState::Connecting => {
                StreamViewStatus::Connecting
            }
            StreamTransportState::Connected => StreamViewStatus::Connected,
            StreamTransportState::WaitingForKeyframe => StreamViewStatus::WaitingForKeyframe,
            StreamTransportState::Receiving => StreamViewStatus::Receiving,
            StreamTransportState::Reconnecting(error) => StreamViewStatus::Retrying(error),
            StreamTransportState::Failed(error) => StreamViewStatus::Failed(error),
            StreamTransportState::Stopped => self
                .retry_states
                .get(stream_uid)
                .map(|retry| StreamViewStatus::Retrying(retry.last_error.clone()))
                .unwrap_or_else(|| {
                    if session.started_at.elapsed() < Duration::from_secs(1) {
                        StreamViewStatus::Connecting
                    } else {
                        StreamViewStatus::Retrying("transport stopped".to_owned())
                    }
                }),
        }
    }

    pub fn viewer_generation(&self, stream_uid: &str) -> Option<u64> {
        self.viewers
            .get(stream_uid)
            .map(|session| session.generation)
    }

    pub(super) fn insert_viewer(&mut self, stream_uid: String, viewer: StreamViewer) {
        self.next_generation = self.next_generation.wrapping_add(1).max(1);
        self.viewers
            .insert(stream_uid, ViewerSession::new(viewer, self.next_generation));
    }

    pub(super) fn has_source(&self, stream_uid: &str) -> bool {
        let Some(stream) = self.streams.get(stream_uid) else {
            return self.active_tickets.contains_key(stream_uid);
        };
        if !stream.is_rtp {
            return self.active_tickets.contains_key(stream_uid);
        }
        self.stream_groups.get(stream_uid).is_some_and(|groups| {
            groups.keys().any(|group_id| {
                self.rtp_credentials.keys().any(|(uid, credential_group)| {
                    uid == stream_uid && credential_group == group_id
                })
            })
        })
    }

    fn fill_automatic_watchers(&mut self) {
        if !self.watching || !self.automatic_watch {
            return;
        }
        let own_uid = self.identity.as_ref().map(|identity| identity.uid.as_str());
        let mut streams = self
            .streams
            .values()
            .filter(|stream| Some(stream.stream_uid.as_str()) != own_uid)
            .map(|stream| (stream.callsign.to_lowercase(), stream.stream_uid.clone()))
            .collect::<Vec<_>>();
        streams.sort();
        let watched = streams
            .into_iter()
            .take(MAX_ACTIVE_VIEWERS)
            .map(|(_, uid)| uid)
            .collect::<Vec<_>>();
        let removed = self
            .watched_streams
            .iter()
            .filter(|uid| !watched.contains(uid))
            .cloned()
            .collect::<Vec<_>>();
        for stream_uid in removed {
            self.stop_viewer(&stream_uid);
        }
        self.watched_streams = watched;
    }

    fn start_watched_viewers(&mut self) {
        if !self.watching {
            return;
        }
        self.fill_automatic_watchers();
        let watched = self.watched_streams.clone();
        for stream_uid in watched {
            self.start_watched_viewer(&stream_uid, false);
        }
    }

    pub(super) fn start_watched_viewer(&mut self, stream_uid: &str, retry_now: bool) {
        if !self.watching || !self.is_watched(stream_uid) || self.viewers.contains_key(stream_uid) {
            return;
        }
        if !retry_now
            && self
                .retry_states
                .get(stream_uid)
                .is_some_and(|retry| retry.retry_at > Instant::now())
        {
            return;
        }
        let Some(stream) = self.streams.get(stream_uid).cloned() else {
            return;
        };
        if !self.has_source(stream_uid) {
            return;
        }

        if stream.is_rtp {
            let credentials = self.stream_groups.get(stream_uid).and_then(|groups| {
                groups
                    .keys()
                    .find_map(|group_id| {
                        self.rtp_credentials
                            .get(&(stream_uid.to_owned(), *group_id))
                    })
                    .cloned()
            });
            if let Some(credentials) = credentials {
                self.open_rtp(stream, credentials);
            }
            return;
        }

        let (Some(ticket), Some(identity)) = (
            self.active_tickets.get(stream_uid).cloned(),
            self.identity.clone(),
        ) else {
            return;
        };
        self.open_iroh(ticket, stream_uid, identity, stream.codec);
    }

    pub(super) fn stop_viewer(&mut self, stream_uid: &str) {
        if let Some(session) = self.viewers.remove(stream_uid) {
            session.viewer.stop();
        }
        self.retry_states.remove(stream_uid);
    }

    pub(super) fn retry_stopped_viewers(&mut self, now: Instant) {
        let retry_candidates = self
            .watched_streams
            .iter()
            .filter_map(|stream_uid| {
                let session = self.viewers.get(stream_uid)?;
                let transport_state = session.viewer.transport_state();
                let decoder_error = session.viewer.decoder_error();
                if decoder_error
                    .as_deref()
                    .is_some_and(is_permanent_stream_failure)
                    || matches!(&transport_state, StreamTransportState::Failed(error) if is_permanent_stream_failure(error))
                {
                    return None;
                }
                let stale = match session.last_frame_time {
                    Some(last_frame) => last_frame.elapsed() > Duration::from_secs(20),
                    None => session.started_at.elapsed() > Duration::from_secs(45),
                };
                let stopped = !session.viewer.is_running();
                (stopped || stale).then(|| {
                    let error = decoder_error.or_else(|| match transport_state {
                            StreamTransportState::Failed(error)
                            | StreamTransportState::Reconnecting(error) => Some(error),
                            _ if stale => Some("video frames stopped arriving".to_owned()),
                            _ => Some("stream viewer stopped".to_owned()),
                        })
                        .unwrap_or_else(|| "stream viewer stopped".to_owned());
                    (stream_uid.clone(), error)
                })
            })
            .collect::<Vec<_>>();

        for (stream_uid, error) in retry_candidates {
            let retry = self
                .retry_states
                .entry(stream_uid.clone())
                .or_insert(RetryState {
                    attempts: 0,
                    retry_at: now + Duration::from_secs(1),
                    last_error: error.clone(),
                });
            retry.last_error = error;
            if retry.retry_at > now {
                continue;
            }

            if let Some(session) = self.viewers.remove(&stream_uid) {
                session.viewer.stop();
            }
            retry.attempts = retry.attempts.saturating_add(1);
            let delay = 1_u64
                .checked_shl(u32::from(retry.attempts.min(4)))
                .unwrap_or(16)
                .min(15);
            retry.retry_at = now + Duration::from_secs(delay);
            log::warn!(
                "Restarting camera viewer uid={} attempt={} next_backoff={}s error={}",
                stream_uid,
                retry.attempts,
                delay,
                retry.last_error
            );
            self.start_watched_viewer(&stream_uid, true);
        }
    }
}

impl Drop for CameraStreamManager {
    fn drop(&mut self) {
        for session in self.viewers.values() {
            session.viewer.stop();
        }
        self.viewers.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CameraStreamManager, Duration, GroupId, Instant, STREAM_ANNOUNCE_STALE_AFTER,
        StreamAnnounce, now_ts,
    };
    fn announcement(active: bool) -> StreamAnnounce {
        StreamAnnounce {
            stream_uid: "camera".to_owned(),
            active,
            ..Default::default()
        }
    }

    #[test]
    fn old_and_unknown_stops_do_not_schedule_removal() {
        let mut manager = CameraStreamManager::default();
        let group = GroupId::from_be_bytes([1; 16]);
        let now = now_ts().seconds.max(0) as u64;
        for _ in 0..1_000 {
            manager.upsert_stream(group, &announcement(false), "sender", now);
            manager.upsert_stream(group, &announcement(true), "sender", now.saturating_sub(91));
            manager.upsert_stream(
                group,
                &announcement(false),
                "sender",
                now.saturating_sub(91),
            );
            manager.tick_removals();
        }
        assert!(manager.streams_empty());
        assert!(manager.pending_removal.is_empty());
    }

    #[test]
    fn older_stop_does_not_remove_newer_live_stream() {
        let mut manager = CameraStreamManager::default();
        let group = GroupId::from_be_bytes([2; 16]);
        let now = now_ts().seconds.max(0) as u64;
        manager.upsert_stream(group, &announcement(true), "sender", now);
        manager.upsert_stream(group, &announcement(false), "sender", now.saturating_sub(1));
        assert_eq!(manager.stream_count(), 1);
        assert!(manager.pending_removal.is_empty());
        manager.upsert_stream(group, &announcement(false), "sender", now);
        assert!(manager.pending_removal.contains_key("camera"));
    }

    #[test]
    fn expired_stream_is_removed_once() {
        let mut manager = CameraStreamManager::default();
        let group = GroupId::from_be_bytes([3; 16]);
        let now = now_ts().seconds.max(0) as u64;
        manager.upsert_stream(group, &announcement(true), "sender", now);
        manager
            .stream_groups
            .get_mut("camera")
            .unwrap()
            .insert(group, Instant::now() - STREAM_ANNOUNCE_STALE_AFTER);
        assert!(!manager.tick_removals());
        manager
            .pending_removal
            .insert("camera".to_owned(), Instant::now() - Duration::from_secs(1));
        assert!(manager.tick_removals());
        assert!(!manager.tick_removals());
    }

    #[test]
    fn delayed_start_does_not_resurrect_a_stopped_stream() {
        let mut manager = CameraStreamManager::default();
        let group = GroupId::from_be_bytes([4; 16]);
        let now = now_ts().seconds.max(0) as u64;
        manager.upsert_stream(group, &announcement(true), "sender", now.saturating_sub(2));
        manager.upsert_stream(group, &announcement(false), "sender", now);
        manager
            .pending_removal
            .insert("camera".to_owned(), Instant::now() - Duration::from_secs(1));
        assert!(manager.tick_removals());
        manager.upsert_stream(group, &announcement(true), "sender", now.saturating_sub(1));
        assert!(manager.streams_empty());
        manager.upsert_stream(group, &announcement(true), "sender", now.saturating_add(1));
        assert_eq!(manager.stream_count(), 1);
    }
}
