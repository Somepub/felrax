pub mod bus;

#[derive(Debug, thiserror::Error)]
pub enum NetworkError {
    #[error("Layer operation failed: {0}")]
    LayerOp(String),

    #[error("Invalid network body")]
    InvalidNetworkBody,

    #[error("Invalid network command")]
    InvalidNetworkCommand,

    #[error("Missing feature in network command")]
    MissingFeature,

    #[error("Missing geometry in feature")]
    MissingGeom,

    #[error("Missing position in feature")]
    MissingPos,

    #[error("Missing symbol in feature")]
    MissingSymbol,

    #[error("Invalid symbol in feature")]
    InvalidSymbol,
}
