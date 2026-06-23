use crate::envelope::EnvelopeError;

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
