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
    let ctx = get_platform_context().expect("platform context not initialized");

    ctx.network.publish_event(env);
}
