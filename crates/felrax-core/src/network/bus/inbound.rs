use super::transport::{body_kind, queue_error_name};
use super::{
    INBOUND_DEDUP_CAPACITY, InboundEnvelope, NetworkBus, RouteHistoryStatus, ServerConnectionState,
    ServerReplayDiagnostics, receive_discovery_packet,
};
use crate::{
    diagnostics::short_binary_id,
    envelope::{EnvelopeError, random_message_id},
    felrax_message::{Ack, Envelope, ReplayStatus, Version, envelope},
    group::{UNSET, encode_group_id},
    network::{
        NetworkError,
        monitor::{NetworkIngressSource, NetworkMonitor},
    },
};
use crossbeam_channel::{Sender, TrySendError};
use prost::Message as _;
use std::sync::atomic::Ordering;

#[cfg(not(target_arch = "wasm32"))]
use super::HISTORY_QUEUE_WAIT;

impl NetworkBus {
    fn decode_envelope(&self, bytes: &[u8]) -> Result<Envelope, NetworkError> {
        Envelope::decode(bytes).map_err(|e| EnvelopeError::Decode(e.to_string()).into())
    }

    pub(super) fn encode_envelope(&self, env: &Envelope) -> Result<Vec<u8>, NetworkError> {
        let mut out = Vec::with_capacity(env.encoded_len());
        env.encode(&mut out)
            .map_err(|e| EnvelopeError::Encode(e.to_string()))?;
        Ok(out)
    }

    fn encode_ack(&self, uid: &[u8], ok: bool) -> Vec<u8> {
        self.encode_envelope(&Envelope {
            version: Version::Version1 as i32,
            transport_uid: random_message_id(),
            group_id: encode_group_id(UNSET),
            body: Some(envelope::Body::Ack(Ack {
                uid: uid.to_vec(),
                ok,
            })),
        })
        .unwrap_or_default()
    }

    fn enqueue_history(
        sender: &Sender<InboundEnvelope>,
        inbound: InboundEnvelope,
    ) -> Result<(), &'static str> {
        #[cfg(target_arch = "wasm32")]
        {
            sender.try_send(inbound).map_err(|error| match error {
                TrySendError::Full(_) => "full",
                TrySendError::Disconnected(_) => "disconnected",
            })
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            sender
                .send_timeout(inbound, HISTORY_QUEUE_WAIT)
                .map_err(|error| match error {
                    crossbeam_channel::SendTimeoutError::Timeout(_) => "timeout",
                    crossbeam_channel::SendTimeoutError::Disconnected(_) => "disconnected",
                })
        }
    }

    fn queue_control_inbound(&self, env: Envelope, source: NetworkIngressSource) -> bool {
        let message_id = short_binary_id(&env.transport_uid);
        let transport_uid = env.transport_uid.clone();
        let inbound = InboundEnvelope {
            envelope: env,
            source,
        };
        let queued = if matches!(
            inbound.source,
            NetworkIngressSource::History
                | NetworkIngressSource::Snapshot
                | NetworkIngressSource::Archive
        ) {
            Self::enqueue_history(&self.inner.tx_control_inbound, inbound)
        } else {
            self.inner
                .tx_control_inbound
                .try_send(inbound)
                .map_err(|error| match error {
                    TrySendError::Full(_) => "full",
                    TrySendError::Disconnected(_) => "disconnected",
                })
        };
        match queued {
            Ok(()) => {
                self.wake();
                true
            }
            Err(error) => {
                self.inner
                    .monitor
                    .mark_discarded(&transport_uid, "control-queue-full");
                log::warn!(
                    "Unable to queue control message={} reason={}",
                    message_id,
                    error
                );
                self.forget_inbound_id(&transport_uid);
                false
            }
        }
    }

    pub fn receive_bytes(&self, bytes: &[u8], source: NetworkIngressSource) -> Vec<u8> {
        self.receive_bytes_from_server(None, bytes, source)
    }

    pub fn receive_server_bytes(
        &self,
        server_id: impl Into<String>,
        bytes: &[u8],
        source: NetworkIngressSource,
    ) -> Vec<u8> {
        self.receive_bytes_from_server(Some(server_id.into()), bytes, source)
    }

    fn receive_bytes_from_server(
        &self,
        server_id: Option<String>,
        bytes: &[u8],
        source: NetworkIngressSource,
    ) -> Vec<u8> {
        let env = match self.decode_envelope(bytes) {
            Ok(env) => env,
            Err(err) => {
                self.inner
                    .monitor
                    .record_invalid_inbound(bytes.len(), source);
                log::error!("Failed to decode envelope: {err}");
                return self.encode_ack(&[], false);
            }
        };

        if source.is_history()
            && let Some(server_id) = server_id
        {
            self.remember_server_envelope(&env.transport_uid, server_id);
        }

        if !source.is_route_history() {
            self.inner.monitor.record_inbound(&env, bytes.len(), source);
        }

        let inbound_id_reserved = !env.transport_uid.is_empty();
        if inbound_id_reserved && !self.accept_inbound_id(&env.transport_uid) {
            if source.is_history() {
                self.inner
                    .server_envelopes
                    .lock()
                    .remove(&env.transport_uid);
            }
            self.inner
                .monitor
                .mark_discarded(&env.transport_uid, "duplicate-envelope");
            log::trace!(
                "Ignoring duplicate inbound envelope={}",
                short_binary_id(&env.transport_uid)
            );
            return self.encode_ack(&env.transport_uid, true);
        }

        log::debug!(
            "APP RX message={} group={} type={} env={}B",
            short_binary_id(&env.transport_uid),
            short_binary_id(&env.group_id),
            body_kind(&env),
            bytes.len()
        );

        if let Some(envelope::Body::ReplayStatus(status)) = env.body.as_ref() {
            log::debug!(
                "Received history status active={} scanned={} total={} server_total={}",
                status.active,
                status.scanned,
                status.total,
                status.server_total,
            );
        }

        match env.body.as_ref() {
            Some(envelope::Body::StaticGroup(_)) | Some(envelope::Body::Transport(_)) => {}
            Some(envelope::Body::Ack(ack)) => {
                self.inner.monitor.mark_acknowledged(&ack.uid, ack.ok);
                return self.encode_ack(&env.transport_uid, true);
            }
            Some(envelope::Body::ReplayStatus(status)) => {
                self.apply_replay_status(status);
                let queued = self.queue_control_inbound(env.clone(), source);
                return self.encode_ack(&env.transport_uid, queued);
            }
            Some(envelope::Body::Discovery(payload)) => {
                if let Err(error) = receive_discovery_packet(&payload.packet) {
                    self.inner
                        .monitor
                        .mark_discarded(&env.transport_uid, "invalid-discovery");
                    log::warn!(
                        "Dropping invalid discovery message={}: {}",
                        short_binary_id(&env.transport_uid),
                        error
                    );

                    return self.encode_ack(&env.transport_uid, false);
                }

                let queued = self.queue_control_inbound(env.clone(), source);
                return self.encode_ack(&env.transport_uid, queued);
            }
            _ => {
                log::error!("Invalid envelope body: {:?}", env.body);
                return self.encode_ack(&env.transport_uid, false);
            }
        }
        if source.is_route_history() {
            let inbound = InboundEnvelope {
                envelope: env.clone(),
                source,
            };
            match Self::enqueue_history(&self.inner.tx_inbound, inbound) {
                Ok(()) => {
                    self.wake();
                    return self.encode_ack(&env.transport_uid, true);
                }
                Err(error) => {
                    self.inner
                        .monitor
                        .mark_discarded(&env.transport_uid, "route-history-queue-timeout");
                    self.forget_inbound_id(&env.transport_uid);
                    log::warn!(
                        "Failed to queue route history message={} reason={}",
                        short_binary_id(&env.transport_uid),
                        error
                    );
                    return self.encode_ack(&env.transport_uid, false);
                }
            }
        }
        if matches!(
            source,
            NetworkIngressSource::History
                | NetworkIngressSource::Snapshot
                | NetworkIngressSource::Archive
        ) {
            let inbound = InboundEnvelope {
                envelope: env.clone(),
                source,
            };
            match Self::enqueue_history(&self.inner.tx_inbound, inbound) {
                Ok(()) => {
                    self.wake();
                    return self.encode_ack(&env.transport_uid, true);
                }
                Err(error) => {
                    self.inner
                        .monitor
                        .mark_discarded(&env.transport_uid, "history-queue-timeout");
                    self.forget_inbound_id(&env.transport_uid);
                    log::warn!(
                        "Failed to queue history message={} reason={}",
                        short_binary_id(&env.transport_uid),
                        error
                    );
                    return self.encode_ack(&env.transport_uid, false);
                }
            }
        }
        if source == NetworkIngressSource::Stream {
            if let Err(error) = self.inner.tx_live_inbound.try_send(InboundEnvelope {
                envelope: env.clone(),
                source,
            }) {
                self.inner
                    .monitor
                    .mark_discarded(&env.transport_uid, "live-inbound-queue-full");
                log::warn!(
                    "Failed to queue live inbound message={} reason={}",
                    short_binary_id(&env.transport_uid),
                    queue_error_name(&error)
                );
                self.forget_inbound_id(&env.transport_uid);
                return self.encode_ack(&env.transport_uid, false);
            }
            self.wake();
            return self.encode_ack(&env.transport_uid, true);
        }
        if let Err(error) = self.inner.tx_inbound.try_send(InboundEnvelope {
            envelope: env.clone(),
            source,
        }) {
            self.inner
                .monitor
                .mark_discarded(&env.transport_uid, "inbound-queue-full");
            log::warn!(
                "Failed to queue inbound message={} reason={}",
                short_binary_id(&env.transport_uid),
                queue_error_name(&error)
            );
            self.forget_inbound_id(&env.transport_uid);
            return self.encode_ack(&env.transport_uid, false);
        }
        self.wake();
        self.encode_ack(&env.transport_uid, true)
    }

    fn remember_server_envelope(&self, uid: &[u8], server_id: String) {
        if uid.is_empty() {
            return;
        }
        let mut entries = self.inner.server_envelopes.lock();
        if entries.len() >= INBOUND_DEDUP_CAPACITY
            && let Some(oldest) = entries.keys().next().cloned()
        {
            entries.remove(&oldest);
        }
        entries.insert(uid.to_vec(), server_id);
    }

    pub fn update_server_replay(
        &self,
        server_id: impl Into<String>,
        diagnostics: ServerReplayDiagnostics,
    ) {
        let server_id = server_id.into();
        let mut replay = self.inner.server_replay.lock();
        let prior = replay.get(&server_id).copied().unwrap_or_default();
        replay.insert(
            server_id,
            ServerReplayDiagnostics {
                filtered: diagnostics.filtered.saturating_add(prior.filtered),
                decrypt_failed: prior.decrypt_failed,
                ..diagnostics
            },
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn register_server_replay(&self, server_id: impl Into<String>) {
        self.inner
            .server_replay
            .lock()
            .entry(server_id.into())
            .or_default();
    }

    pub(crate) fn note_server_history_decrypt_failure(&self, uid: &[u8]) {
        let Some(server_id) = self.inner.server_envelopes.lock().remove(uid) else {
            return;
        };
        let mut replay = self.inner.server_replay.lock();
        let diagnostics = replay.entry(server_id).or_default();
        diagnostics.decrypt_failed = diagnostics.decrypt_failed.saturating_add(1);
    }

    pub(crate) fn note_server_history_filtered(&self, uid: &[u8], reason: &str) {
        if reason == "unknown-group-sender" {
            self.forget_inbound_id(uid);
        }
        let Some(server_id) = self.inner.server_envelopes.lock().remove(uid) else {
            return;
        };
        if reason == "unknown-or-disabled-group" {
            self.forget_inbound_id(uid);
        }
        let mut replay = self.inner.server_replay.lock();
        let diagnostics = replay.entry(server_id).or_default();
        diagnostics.filtered = diagnostics.filtered.saturating_add(1);
        log::debug!(
            "Felrax server client history envelope filtered reason={} envelope={}",
            reason,
            short_binary_id(uid)
        );
    }

    pub fn server_replay_diagnostics(&self, server_id: &str) -> Option<ServerReplayDiagnostics> {
        self.inner.server_replay.lock().get(server_id).copied()
    }

    pub fn update_server_connection(
        &self,
        server_id: impl Into<String>,
        state: ServerConnectionState,
    ) {
        self.inner
            .server_connections
            .lock()
            .insert(server_id.into(), state);
        self.wake();
    }

    pub fn server_connection(&self, server_id: &str) -> Option<ServerConnectionState> {
        self.inner.server_connections.lock().get(server_id).copied()
    }

    pub fn stage_server_checkpoint(&self, server_id: String, replay_cache: Vec<u8>) {
        if replay_cache.is_empty() {
            return;
        }
        self.inner
            .pending_server_checkpoints
            .lock()
            .insert(server_id, replay_cache);
        self.wake();
    }

    pub(crate) fn request_server_history_reset(&self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.clear_pending_server_checkpoints();
            self.inner
                .server_history_reset_generation
                .fetch_add(1, Ordering::AcqRel);
            self.wake();
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn server_history_reset_generation(&self) -> usize {
        self.inner
            .server_history_reset_generation
            .load(Ordering::Acquire)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn clear_pending_server_checkpoints(&self) {
        self.inner.pending_server_checkpoints.lock().clear();
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn clear_server_checkpoints(&self, server_id: &str) {
        let prefix = format!("{server_id}::");
        self.inner
            .pending_server_checkpoints
            .lock()
            .retain(|checkpoint_id, _| {
                checkpoint_id != server_id && !checkpoint_id.starts_with(&prefix)
            });
    }

    pub(crate) fn has_pending_server_checkpoints(&self) -> bool {
        !self.inner.pending_server_checkpoints.lock().is_empty()
    }

    pub(crate) fn take_pending_server_checkpoints(&self) -> Vec<(String, Vec<u8>)> {
        self.inner
            .pending_server_checkpoints
            .lock()
            .drain()
            .collect()
    }

    pub fn try_recv_inbound(&self) -> Option<InboundEnvelope> {
        self.inner
            .rx_control_inbound
            .try_recv()
            .ok()
            .or_else(|| self.inner.rx_live_inbound.try_recv().ok())
            .or_else(|| self.inner.rx_inbound.try_recv().ok())
    }

    pub fn has_inbound(&self) -> bool {
        !self.inner.rx_control_inbound.is_empty()
            || !self.inner.rx_live_inbound.is_empty()
            || !self.inner.rx_inbound.is_empty()
    }

    pub fn replay_status(&self) -> ReplayStatus {
        *self.inner.replay_status.read()
    }

    pub fn try_replay_status(&self) -> Option<ReplayStatus> {
        self.inner.replay_status.try_read().map(|status| *status)
    }

    pub fn request_chat_history(&self) {
        if !self
            .inner
            .chat_history_requested
            .swap(true, Ordering::AcqRel)
        {
            log::info!("Felrax chat archive requested");
            self.wake();
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn chat_history_requested(&self) -> bool {
        self.inner.chat_history_requested.load(Ordering::Acquire)
    }

    pub fn request_route_history(&self) {
        let first_request = !self
            .inner
            .route_history_requested
            .swap(true, Ordering::AcqRel);
        if !first_request {
            return;
        }
        log::info!("Felrax route history requested by Track History panel");
        let mut status = self.inner.route_history_status.write();
        status.requested = true;
        status.completed = false;
        status.failed = false;
        status.attempts = 0;
        status.last_error = None;
        status.scanned = 0;
        status.total = 0;
        drop(status);
        self.wake();
    }

    pub fn route_history_status(&self) -> RouteHistoryStatus {
        self.inner.route_history_status.read().clone()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn route_history_requested(&self) -> bool {
        self.inner.route_history_requested.load(Ordering::Acquire)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn route_history_worker_started(&self) {
        self.inner
            .route_history_workers
            .fetch_add(1, Ordering::AcqRel);
        let mut status = self.inner.route_history_status.write();
        status.active = true;
        status.completed = false;
        drop(status);
        self.wake();
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn route_history_attempt_started(&self) {
        let mut status = self.inner.route_history_status.write();
        status.active = true;
        status.completed = false;
        status.failed = false;
        status.attempts = status.attempts.saturating_add(1);
        status.last_error = None;
        drop(status);
        self.wake();
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn route_history_attempt_failed(&self, error: impl Into<String>) {
        let mut status = self.inner.route_history_status.write();
        status.active = false;
        status.completed = false;
        status.failed = true;
        status.last_error = Some(error.into());
        drop(status);
        self.wake();
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn report_route_history_progress(&self, scanned: usize, total: u64) {
        let mut status = self.inner.route_history_status.write();
        status.active = true;
        status.scanned = scanned as u64;
        status.total = total;
        drop(status);
        self.wake();
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn route_history_worker_finished(&self) {
        let remaining = match self.inner.route_history_workers.try_update(
            Ordering::AcqRel,
            Ordering::Acquire,
            |count| Some(count.saturating_sub(1)),
        ) {
            Ok(previous) => previous.saturating_sub(1),
            Err(current) => current,
        };
        let mut status = self.inner.route_history_status.write();
        status.active = remaining > 0;
        if remaining <= 1 && status.requested {
            status.completed = true;
        }
        drop(status);
        self.wake();
    }

    pub fn report_replay_status(&self, active: bool, scanned: u64, total: u64) {
        self.report_replay_status_with_server_total(active, scanned, total, 0);
    }

    pub fn report_replay_status_with_server_total(
        &self,
        active: bool,
        scanned: u64,
        total: u64,
        server_total: u64,
    ) {
        self.apply_replay_status(&ReplayStatus {
            active,
            scanned,
            total,
            server_total,
        });
        self.wake();
    }

    fn apply_replay_status(&self, status: &ReplayStatus) {
        *self.inner.replay_status.write() = *status;
    }

    pub fn monitor(&self) -> NetworkMonitor {
        self.inner.monitor.clone()
    }

    fn accept_inbound_id(&self, id: &[u8]) -> bool {
        let mut state = self.inner.inbound_ids.lock();
        if !state.values.insert(id.to_vec()) {
            return false;
        }
        state.order.push_back(id.to_vec());
        while state.order.len() > INBOUND_DEDUP_CAPACITY {
            if let Some(oldest) = state.order.pop_front() {
                state.values.remove(&oldest);
            }
        }
        true
    }

    pub(crate) fn forget_inbound_id(&self, id: &[u8]) {
        if id.is_empty() {
            return;
        }
        let mut state = self.inner.inbound_ids.lock();
        if state.values.remove(id)
            && let Some(position) = state.order.iter().position(|value| value.as_slice() == id)
        {
            state.order.remove(position);
        }
    }
}
