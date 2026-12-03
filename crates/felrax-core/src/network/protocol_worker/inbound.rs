//! Inbound message processing for the network protocol worker.

use super::{
    GroupMessageProcessor, GroupMessageWorkerResult, GroupWorkerMetrics,
    inbound_independent::Predecoded,
};
use crate::{
    diagnostics::short_binary_id,
    felrax_message::{Envelope, envelope::Body},
    group::{GroupProtocol, decode_group_id},
    network::monitor::NetworkIngressSource,
};
use std::sync::atomic::Ordering;

#[derive(Debug, Clone, Copy)]
pub(super) enum InboundProtocol {
    StaticGroupKey,
    TransportOnly,
}

impl InboundProtocol {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::StaticGroupKey => "static-group-key",
            Self::TransportOnly => "transport-only",
        }
    }
}

pub(super) enum InboundOutcome {
    Complete(Option<GroupMessageWorkerResult>),
}

pub(super) fn classify(body: &Body) -> Option<InboundProtocol> {
    match body {
        Body::StaticGroup(_) => Some(InboundProtocol::StaticGroupKey),
        Body::Transport(_) => Some(InboundProtocol::TransportOnly),
        _ => None,
    }
}

impl GroupMessageProcessor {
    pub(super) fn process_inbound(
        &mut self,
        envelope: Envelope,
        source: NetworkIngressSource,
        metrics: &GroupWorkerMetrics,
        predecoded: Option<Predecoded>,
    ) -> InboundOutcome {
        if !envelope.transport_uid.is_empty() && !self.accept_envelope_uid(&envelope.transport_uid)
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
        let Some(body) = envelope.body.as_ref() else {
            return InboundOutcome::Complete(None);
        };
        let Some(protocol) = classify(body) else {
            return InboundOutcome::Complete(None);
        };
        let configured_protocol = match protocol {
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
        self.persistence.mark_dirty();
        let Some(group_id) = decode_group_id(&envelope.group_id) else {
            return InboundOutcome::Complete(None);
        };
        self.process_independent_group_application(
            envelope, group_id, protocol, source, metrics, predecoded,
        )
    }
}
