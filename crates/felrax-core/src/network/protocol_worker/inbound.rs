//! Inbound protocol classification and worker dispatch.
//!
//! The actual protocol handlers live in `inbound_mls` and `inbound_non_mls` so
//! this module makes the three protocol paths visible at the dispatch point.

use super::{GroupMessageProcessor, GroupMessageWorkerResult, GroupWorkerMetrics};
use crate::{
    diagnostics::short_binary_id,
    felrax_message::{Envelope, MlsMessageKind, MlsPayload, envelope::Body},
    group::{self, GroupId, GroupProtocol, decode_group_id, display_group_id, mls},
    network::monitor::NetworkIngressSource,
};
use prost::Message as _;
use std::sync::atomic::Ordering;

#[derive(Debug, Clone, Copy)]
pub(super) enum InboundProtocol {
    Mls(MlsMessageKind),
    StaticGroupKey,
    TransportOnly,
}

impl InboundProtocol {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Mls(_) => "MLS",
            Self::StaticGroupKey => "static-group-key",
            Self::TransportOnly => "transport-only",
        }
    }
}

pub(super) enum InboundOutcome {
    Complete(Option<GroupMessageWorkerResult>),
    Pending,
}

fn classify(body: &Body) -> Option<InboundProtocol> {
    match body {
        Body::StaticGroup(_) => Some(InboundProtocol::StaticGroupKey),
        Body::Transport(_) => Some(InboundProtocol::TransportOnly),
        Body::Mls(payload) => Some(InboundProtocol::Mls(
            MlsMessageKind::try_from(payload.kind).unwrap_or(MlsMessageKind::Unspecified),
        )),
        _ => None,
    }
}

impl GroupMessageProcessor {
    fn current_mls_epoch(&self, group_id: GroupId) -> Option<u64> {
        let profile = self.profile_store.profile();
        let profile = profile.read();
        profile
            .groups
            .receive_group(group_id)
            .map(|group| group.key_epoch)
    }

    fn hold_future_mls_history(
        &self,
        payload: &MlsPayload,
        group_id: GroupId,
        source: NetworkIngressSource,
    ) -> bool {
        if source != NetworkIngressSource::History {
            return false;
        }
        let Ok(Some(message_epoch)) = mls::message_epoch(&payload.message) else {
            return false;
        };
        self.current_mls_epoch(group_id)
            .is_some_and(|current_epoch| message_epoch > current_epoch)
    }

    fn discard_stale_mls_commit(
        &self,
        payload: &MlsPayload,
        group_id: GroupId,
        transport_uid: &[u8],
        source: NetworkIngressSource,
    ) -> bool {
        if source != NetworkIngressSource::History {
            return false;
        }
        let Ok(Some(message_epoch)) = mls::message_epoch(&payload.message) else {
            return false;
        };
        let Some(current_epoch) = self.current_mls_epoch(group_id) else {
            return false;
        };
        if message_epoch >= current_epoch {
            return false;
        }
        self.network
            .note_server_history_filtered(transport_uid, "stale-mls-commit");
        self.network
            .monitor()
            .mark_discarded(transport_uid, "stale-mls-commit");
        log::debug!(
            "Skipping stale MLS history commit message={} group={} message_epoch={} current_epoch={}",
            short_binary_id(transport_uid),
            display_group_id(group_id),
            message_epoch,
            current_epoch
        );
        true
    }

    pub(super) fn process_inbound(
        &mut self,
        envelope: Envelope,
        source: NetworkIngressSource,
        metrics: &GroupWorkerMetrics,
        check_duplicate: bool,
    ) -> InboundOutcome {
        if check_duplicate
            && !envelope.transport_uid.is_empty()
            && !self.accept_envelope_uid(&envelope.transport_uid)
        {
            metrics.deduplicated.fetch_add(1, Ordering::Relaxed);
            self.network
                .monitor()
                .mark_discarded(&envelope.transport_uid, "duplicate-envelope");
            log::trace!(
                "Ignoring duplicate inbound envelope={}",
                short_binary_id(&envelope.transport_uid)
            );
            return InboundOutcome::Complete(None);
        }
        let transport_size = envelope.encoded_len();
        let Some(body) = envelope.body.as_ref() else {
            return InboundOutcome::Complete(None);
        };
        let Some(protocol) = classify(body) else {
            return InboundOutcome::Complete(None);
        };
        let configured_protocol = match protocol {
            InboundProtocol::Mls(_) => GroupProtocol::Mls,
            InboundProtocol::StaticGroupKey => GroupProtocol::StaticGroupKey,
            InboundProtocol::TransportOnly => GroupProtocol::TransportOnly,
        };
        if !configured_protocol.is_available() {
            self.network
                .monitor()
                .mark_discarded(&envelope.transport_uid, "protocol-not-compiled");
            log::warn!(
                "Ignoring {} envelope: protocol is not compiled into this Felrax build",
                protocol.label()
            );
            return InboundOutcome::Complete(None);
        }
        if matches!(
            &protocol,
            InboundProtocol::StaticGroupKey | InboundProtocol::TransportOnly
        ) {
            self.persistence.mark_dirty();
            let Some(group_id) = decode_group_id(&envelope.group_id) else {
                return InboundOutcome::Complete(None);
            };
            return self.process_stateless_group_application(
                envelope,
                group_id,
                protocol,
                transport_size,
                source,
                metrics,
            );
        }
        let Body::Mls(payload) = body else {
            return InboundOutcome::Complete(None);
        };
        let group_id = decode_group_id(&envelope.group_id)
            .or_else(|| mls::message_group_id(&payload.message).ok());
        let Some(group_id) = group_id else {
            return InboundOutcome::Complete(None);
        };
        if group_id == group::UNSET {
            return InboundOutcome::Complete(None);
        }
        let InboundProtocol::Mls(kind) = protocol else {
            return InboundOutcome::Complete(None);
        };
        match kind {
            MlsMessageKind::MlsCommit => {
                if self.hold_future_mls_history(payload, group_id, source) {
                    return InboundOutcome::Pending;
                }
                if self.discard_stale_mls_commit(payload, group_id, &envelope.transport_uid, source)
                {
                    return InboundOutcome::Complete(None);
                }
                self.persistence.mark_dirty();
                InboundOutcome::Complete(self.process_commit(
                    group_id,
                    payload,
                    &envelope.transport_uid,
                    source,
                ))
            }
            MlsMessageKind::MlsApplication => {
                if self.hold_future_mls_history(payload, group_id, source) {
                    return InboundOutcome::Pending;
                }
                self.persistence.mark_dirty();
                self.process_application(envelope, group_id, transport_size, source, metrics)
            }
            _ => InboundOutcome::Complete(None),
        }
    }
}

#[cfg(not(feature = "mls"))]
impl GroupMessageProcessor {
    fn process_commit(
        &mut self,
        _group_id: GroupId,
        _payload: &MlsPayload,
        transport_uid: &[u8],
        _source: NetworkIngressSource,
    ) -> Option<GroupMessageWorkerResult> {
        self.network
            .monitor()
            .mark_discarded(transport_uid, "mls-not-compiled");
        None
    }

    fn process_application(
        &mut self,
        envelope: Envelope,
        _group_id: GroupId,
        _transport_size: usize,
        _source: NetworkIngressSource,
        _metrics: &GroupWorkerMetrics,
    ) -> InboundOutcome {
        self.network
            .monitor()
            .mark_discarded(&envelope.transport_uid, "mls-not-compiled");
        InboundOutcome::Complete(None)
    }
}
