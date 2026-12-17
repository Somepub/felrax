mod encoder;
mod sender;

use encoder::{EncoderConfig, FfmpegEncoder};
use sender::DesktopTransportSender;

use crate::{
    camera::{RgbaFrame, VideoCodec},
    felrax_message::StreamTransport,
    profile::Identity,
};
use crossbeam_channel::{Sender, bounded};
use std::sync::Arc;

const RTP_PORT: u16 = 5004;
const RTP_PAYLOAD_MAX: usize = 1200;
const CAMERA_UNIT_QUEUE: usize = 64;

pub(crate) type OfferPublisher = Arc<dyn Fn(String) + Send + Sync + 'static>;
pub(crate) type ViewerAuthorizer = Arc<dyn Fn() -> Vec<[u8; 32]> + Send + Sync + 'static>;
pub(crate) type StreamStartedPublisher = Arc<dyn Fn() + Send + Sync + 'static>;

pub(crate) struct DesktopStreamConfig {
    pub camera_index: usize,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate: u32,
    pub iframe_interval: u32,
    pub transport: StreamTransport,
    pub codec: VideoCodec,
    pub identity: Identity,
    pub viewer_authorizer: ViewerAuthorizer,
    pub publish_offer: OfferPublisher,
    pub publish_started: StreamStartedPublisher,
}

pub(crate) fn validate_iroh_identity(identity: &Identity) -> Result<(), String> {
    let secret_key = iroh::SecretKey::from_bytes(&identity.signing_secret);
    if secret_key.public().as_bytes() == &identity.signing_public_key() {
        Ok(())
    } else {
        Err("Iroh camera identity does not match the Felrax identity".to_owned())
    }
}

pub struct DesktopVideoStream {
    frame_tx: Sender<RgbaFrame>,
    encoder: Option<FfmpegEncoder>,
    transport: Option<DesktopTransportSender>,
}

impl DesktopVideoStream {
    pub fn start(
        input_width: u32,
        input_height: u32,
        config: DesktopStreamConfig,
    ) -> Result<Self, String> {
        if config.transport == StreamTransport::Iroh {
            validate_iroh_identity(&config.identity)?;
        }

        let (unit_tx, unit_rx) = bounded::<Vec<u8>>(CAMERA_UNIT_QUEUE);
        let encoder_config = EncoderConfig {
            input_width,
            input_height,
            output_width: config.width,
            output_height: config.height,
            fps: config.fps,
            bitrate: config.bitrate,
            iframe_interval: config.iframe_interval,
            codec: config.codec,
        };
        let encoder = FfmpegEncoder::start(encoder_config, unit_tx)?;
        let sender = DesktopTransportSender::start(
            config.transport,
            config.codec,
            config.fps,
            config.identity,
            config.viewer_authorizer,
            config.publish_offer,
            unit_rx,
        )?;
        Ok(Self {
            frame_tx: encoder.frame_tx.clone(),
            encoder: Some(encoder),
            transport: Some(sender),
        })
    }

    pub fn frame_sender(&self) -> Sender<RgbaFrame> {
        self.frame_tx.clone()
    }

    pub fn failure(&self) -> Option<String> {
        if let Some(sender) = self.transport.as_ref()
            && sender.has_stopped()
        {
            return Some("Desktop camera transport stopped unexpectedly.".to_owned());
        }
        self.encoder.as_ref().and_then(FfmpegEncoder::failure)
    }

    pub fn stop(&mut self) {
        if let Some(mut encoder) = self.encoder.take() {
            encoder.stop();
        }
        if let Some(mut transport) = self.transport.take() {
            transport.stop();
        }
    }
}

impl Drop for DesktopVideoStream {
    fn drop(&mut self) {
        self.stop();
    }
}
