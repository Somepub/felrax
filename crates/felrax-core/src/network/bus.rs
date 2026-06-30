use crate::{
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
    tx_inbound: Sender<Envelope>,
    rx_inbound: Receiver<Envelope>,
    tx_outbound: Sender<Vec<u8>>,
    rx_outbound: Receiver<Vec<u8>>,
    on_wake: RwLock<Option<Box<dyn Fn() + Send + Sync>>>,
}

impl NetworkBus {
    pub fn new() -> Self {
        let (tx_inbound, rx_inbound) = unbounded::<Envelope>();
        let (tx_outbound, rx_outbound) = bounded::<Vec<u8>>(64);

        Self {
            inner: Arc::new(Inner {
                tx_inbound,
                rx_inbound,
                tx_outbound,
                rx_outbound,
                on_wake: RwLock::new(None),
            }),
        }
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
        Envelope::decode(bytes).map_err(|e| EnvelopeError::Decode(e.to_string()).into())
    }

    fn encode_envelope(&self, env: &Envelope) -> Result<Vec<u8>, NetworkError> {
        let mut out = Vec::with_capacity(env.encoded_len());

        env.encode(&mut out)
            .map_err(|e| EnvelopeError::Encode(e.to_string()))?;

        Ok(out)
    }

    fn encode_ack(&self, uid: &str, ok: bool) -> Vec<u8> {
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

        self.encode_envelope(&env).unwrap_or_default()
    }
}

// Incoming
impl NetworkBus {
    pub fn receive_bytes(&self, bytes: &[u8]) -> Vec<u8> {
        let env = match self.decode_envelope(bytes) {
            Ok(env) => env,

            Err(err) => {
                error!("Failed to decode envelope: {}", err);

                return self.encode_ack("", false);
            }
        };

        debug!("Received envelope: {} {:?}", env.uid, env.body.as_ref());

        match env.body {
            Some(envelope::Body::Command(_)) => {}

            _ => {
                error!("Invalid envelope body: {:?}", env.body);

                return self.encode_ack(&env.uid, false);
            }
        }

        if self.inner.tx_inbound.send(env.clone()).is_err() {
            error!("Failed to queue inbound envelope");

            return self.encode_ack(&env.uid, false);
        }

        self.wake();

        self.encode_ack(&env.uid, true)
    }

    pub fn try_recv_inbound(&self) -> Option<Envelope> {
        self.inner.rx_inbound.try_recv().ok()
    }
}

// Outgoing
impl NetworkBus {
    pub fn send_envelope(&self, env: Envelope) {
        debug!("Sending envelope: {} {:?}", env.uid, env.body.as_ref());

        match self.encode_envelope(&env) {
            Ok(bytes) => {
                if let Err(err) = self.inner.tx_outbound.try_send(bytes) {
                    error!("Failed to queue outbound envelope {}: {}", env.uid, err);
                }
            }

            Err(err) => {
                error!("Failed to encode envelope {}: {}", env.uid, err);
            }
        }
    }

    pub fn try_recv_outbound_bytes(&self) -> Option<Vec<u8>> {
        self.inner.rx_outbound.try_recv().ok()
    }
}
