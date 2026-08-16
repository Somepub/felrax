use crate::{envelope::EnvelopeError, felrax_message::Envelope, platform::get_platform_context};

pub mod bus;

#[derive(Debug, thiserror::Error)]
pub enum NetworkError {
    #[error("Invalid network body")]
    InvalidNetworkBody,

    #[error("Invalid network command")]
    InvalidNetworkCommand,

    #[error(transparent)]
    Envelope(#[from] EnvelopeError),
}

pub fn publish(env: Envelope) {
    let ctx = get_platform_context();

    ctx.network.send_envelope(env);
}

pub fn publish_tracked(
    env: Envelope,
    observer: bus::PublishObserver,
    group_id: crate::group::GroupId,
) -> bus::PublishDisposition {
    let ctx = get_platform_context();
    ctx.network
        .send_envelope_tracked(env, Some((observer, group_id)))
}
