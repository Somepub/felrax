use crate::{
    envelope::EnvelopeError,
    felrax_message::{Ack, Envelope, Version, envelope},
    group::UNSET,
    network::NetworkError,
    time::now_ts,
};
use crossbeam_channel::{Receiver, Sender, unbounded};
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
        // IPC consumers may pause while Android is backgrounded or a desktop plugin
        // reconnects. Keep the outbound spool lossless so a temporary pause cannot
        // fill a small channel and silently stop PLI/location delivery.
        let (tx_outbound, rx_outbound) = unbounded::<Vec<u8>>();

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

        debug!(
            "Received envelope uid={} group={} body={}",
            env.uid,
            env.group,
            body_kind(&env)
        );

        match env.body.as_ref() {
            Some(envelope::Body::Command(_) | envelope::Body::Encrypted(_)) => {}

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
        debug!(
            "Sending envelope uid={} group={} body={}",
            env.uid,
            env.group,
            body_kind(&env)
        );

        match self.encode_envelope(&env) {
            Ok(bytes) => {
                if let Err(err) = self.inner.tx_outbound.send(bytes) {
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

fn body_kind(env: &Envelope) -> &'static str {
    match env.body.as_ref() {
        Some(envelope::Body::Command(_)) => "command",
        Some(envelope::Body::Event(_)) => "event",
        Some(envelope::Body::Ack(_)) => "ack",
        Some(envelope::Body::Encrypted(_)) => "encrypted",
        None => "none",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::felrax_message::{EncryptedPayload, Version};
    use prost_types::Timestamp;

    #[test]
    fn encrypted_plugin_envelope_reaches_inbound_queue() {
        let bus = NetworkBus::new();
        let envelope = Envelope {
            version: Version::Version1 as i32,
            uid: "encrypted-test".to_owned(),
            ts: Some(Timestamp {
                seconds: 1,
                nanos: 0,
            }),
            sender_uid: "peer".to_owned(),
            group: 42,
            body: Some(envelope::Body::Encrypted(EncryptedPayload {
                nonce: vec![1; 24],
                ciphertext: vec![2; 32],
                snapshot_key: vec![3; 32],
                snapshot_visible: true,
                expires_at: 0,
            })),
        };

        let ack =
            Envelope::decode(bus.receive_bytes(&envelope.encode_to_vec()).as_slice()).unwrap();
        assert!(matches!(
            ack.body,
            Some(envelope::Body::Ack(Ack { ok: true, .. }))
        ));
        assert_eq!(bus.try_recv_inbound().unwrap(), envelope);
    }

    #[test]
    fn outbound_queue_does_not_drop_after_sixty_four_messages() {
        let bus = NetworkBus::new();
        for index in 0..256 {
            bus.send_envelope(Envelope {
                version: Version::Version1 as i32,
                uid: format!("outbound-{index}"),
                ts: None,
                sender_uid: "self".to_owned(),
                group: 42,
                body: Some(envelope::Body::Encrypted(EncryptedPayload {
                    nonce: vec![1; 24],
                    ciphertext: vec![2; 32],
                    snapshot_key: vec![3; 32],
                    snapshot_visible: true,
                    expires_at: 0,
                })),
            });
        }

        assert_eq!(
            (0..256)
                .filter_map(|_| bus.try_recv_outbound_bytes())
                .count(),
            256
        );
    }
}
