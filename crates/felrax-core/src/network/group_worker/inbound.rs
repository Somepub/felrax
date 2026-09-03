use crate::felrax_message::{MlsMessageKind, envelope::Body};

pub(super) enum InboundProtocol {
    Mls(MlsMessageKind),
    Plain,
}

pub(super) fn classify(body: &Body) -> Option<InboundProtocol> {
    match body {
        Body::StaticGroup(_) | Body::Transport(_) => Some(InboundProtocol::Plain),
        Body::Mls(payload) => Some(InboundProtocol::Mls(
            MlsMessageKind::try_from(payload.kind).unwrap_or(MlsMessageKind::Unspecified),
        )),
        _ => None,
    }
}
