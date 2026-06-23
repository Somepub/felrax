use crate::{
    device::Device,
    envelope::EnvelopeError,
    felrax_message::{Ack, Envelope, Version, envelope},
    group::UNSET,
    network::NetworkError,
    util::time::now_ts,
};
use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use log::{debug, error};
use parking_lot::RwLock;
use prost::Message;
use std::sync::Arc;

#[derive(Clone)]
pub struct NetworkBus {
    inner: Arc<Inner>,
}

struct Inner {
    tx_command: Sender<Envelope>,
    rx_command: Receiver<Envelope>,
    tx_event: Sender<Vec<u8>>,
    rx_event: Receiver<Vec<u8>>,
    on_wake: RwLock<Option<Box<dyn Fn() + Send + Sync>>>,
    device: RwLock<Device>,
}

impl NetworkBus {
    pub fn new(device: &Device) -> Self {
        let (tx_command, rx_command) = unbounded::<Envelope>();
        let (tx_event, rx_event) = bounded::<Vec<u8>>(64);

        Self {
            inner: Arc::new(Inner {
                tx_command,
                rx_command,

                tx_event,
                rx_event,

                on_wake: RwLock::new(None),

                device: RwLock::new(device.clone()),
            }),
        }
    }

    pub fn update_device(&self, device: &Device) {
        *self.inner.device.write() = device.clone();
    }

    pub fn set_wake_hook(&self, f: impl Fn() + Send + Sync + 'static) {
        *self.inner.on_wake.write() = Some(Box::new(f));
    }

    fn wake(&self) {
        if let Some(cb) = self.inner.on_wake.read().as_ref() {
            cb();
        }
    }

    fn decode_envelope(&self, bytes: &[u8]) -> Result<Envelope, NetworkError> {
        Envelope::decode(bytes).map_err(|dec_err| EnvelopeError::Decode(dec_err.to_string()).into())
    }

    fn encode_envelope(&self, env: &Envelope) -> Result<Vec<u8>, NetworkError> {
        let mut out = Vec::with_capacity(env.encoded_len());

        env.encode(&mut out)
            .map_err(|enc_err| EnvelopeError::Encode(enc_err.to_string()).into())
            .and_then(|()| Ok(out))
    }

    pub fn submit_message(&self, bytes: &[u8]) -> Vec<u8> {
        let env = match self.decode_envelope(bytes) {
            Ok(env) => env,
            Err(error) => {
                error!("Failed to decode envelope: {}", error);

                return self.encode_ack_envelope("", false);
            }
        };

        debug!("submit_message: {:?}", env);

        match env.body {
            Some(envelope::Body::Command(_)) => {}
            _ => {
                error!("Invalid envelope body: {:?}", env.body);

                return self.encode_ack_envelope(&env.uid, false);
            }
        }

        if env.group != UNSET {
            let device = self.inner.device.read();

            let receives = device
                .groups
                .values()
                .any(|group| group.enabled && group.receive && group.id == env.group);

            if !receives {
                debug!(
                    "Dropping envelope {} — group {} not in receive list",
                    env.uid, env.group
                );

                return self.encode_ack_envelope(&env.uid, true);
            }
        }

        if self.inner.tx_command.send(env.clone()).is_err() {
            error!("Failed to send envelope");

            return self.encode_ack_envelope(&env.uid, false);
        }

        self.wake();

        self.encode_ack_envelope(&env.uid, true)
    }

    pub fn try_recv_command(&self) -> Option<Envelope> {
        self.inner.rx_command.try_recv().ok()
    }

    pub fn publish_event(&self, env: Envelope) {
        debug!(
            "Publishing event: {} {:?}",
            env.uid,
            env.body.as_ref().unwrap()
        );

        match self.encode_envelope(&env) {
            Ok(bytes) => {
                let _ = self.inner.tx_event.try_send(bytes);
            }
            Err(e) => {
                error!("Failed to encode envelope: {} {}", env.uid, e);
            }
        }
    }

    pub fn try_poll_event_bytes(&self) -> Option<Vec<u8>> {
        self.inner.rx_event.try_recv().ok()
    }

    fn encode_ack_envelope(&self, uid: &str, ok: bool) -> Vec<u8> {
        let env = Envelope {
            version: Version::Version1 as i32,
            uid: uid.to_string(),
            ts: Some(now_ts()),
            sender_uid: "host".to_string(),
            group: UNSET,
            body: Some(envelope::Body::Ack(Ack {
                uid: uid.to_string(),
                ok,
            })),
        };

        self.encode_envelope(&env).ok().unwrap_or_default()
    }

    pub fn device(&self) -> Device {
        self.inner.device.read().clone()
    }
}
