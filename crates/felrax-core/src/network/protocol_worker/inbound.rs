//! Inbound protocol classification and worker dispatch.
//!
//! The actual protocol handlers live in `inbound_mls` and `inbound_non_mls` so
//! this module makes the three protocol paths visible at the dispatch point.

use super::{GroupMessageProcessor, GroupMessageWorkerResult, GroupWorkerMetrics};
use crate::{
    diagnostics::short_binary_id,
    felrax_message::{Envelope, MlsMessageKind, envelope::Body},
    group::{self, decode_group_id, mls},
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
                self.persistence.mark_dirty();
                InboundOutcome::Complete(self.process_commit(
                    group_id,
                    payload,
                    &envelope.transport_uid,
                ))
            }
            MlsMessageKind::MlsApplication => {
                self.persistence.mark_dirty();
                self.process_application(envelope, group_id, transport_size, source, metrics)
            }
            _ => InboundOutcome::Complete(None),
        }
    }
}
