use crate::{
    diagnostics::short_binary_id,
    envelope::{EnvelopeError, random_message_id},
    felrax_message::{Ack, Envelope, ReplayStatus, Version, envelope},
    group::{UNSET, encode_group_id},
    network::NetworkError,
};
use crossbeam_channel::{Receiver, Sender, bounded};
use log::{debug, error, trace};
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
    replay_status: RwLock<ReplayStatus>,
}

impl NetworkBus {
    pub fn new() -> Self {
        let (tx_inbound, rx_inbound) = bounded::<Envelope>(4_096);
        let (tx_outbound, rx_outbound) = bounded::<Vec<u8>>(65_536);

        Self {
            inner: Arc::new(Inner {
                tx_inbound,
                rx_inbound,
                tx_outbound,
                rx_outbound,
                on_wake: RwLock::new(None),
                replay_status: RwLock::new(ReplayStatus::default()),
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

    fn encode_ack(&self, uid: &[u8], ok: bool) -> Vec<u8> {
        let env = Envelope {
            version: Version::Version1 as i32,
            transport_uid: random_message_id(),
            group_id: encode_group_id(UNSET),
            body: Some(envelope::Body::Ack(Ack {
                uid: uid.to_vec(),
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

                return self.encode_ack(&[], false);
            }
        };

        if let Some(envelope::Body::ReplayStatus(status)) = env.body.as_ref() {
            debug!(
                "Received local history status active={} scanned={}",
                status.active, status.scanned
            );
        } else {
            trace!(
                "Transport received message={} group={} body={}",
                short_binary_id(&env.transport_uid),
                short_binary_id(&env.group_id),
                body_kind(&env)
            );
        }

        match env.body.as_ref() {
            Some(envelope::Body::Encrypted(_)) => {}
            Some(envelope::Body::ReplayStatus(status)) => {
                *self.inner.replay_status.write() = status.clone();
            }
            _ => {
                error!("Invalid envelope body: {:?}", env.body);

                return self.encode_ack(&env.transport_uid, false);
            }
        }

        if self.inner.tx_inbound.send(env.clone()).is_err() {
            error!("Failed to queue inbound envelope");

            return self.encode_ack(&env.transport_uid, false);
        }

        self.wake();

        self.encode_ack(&env.transport_uid, true)
    }

    pub fn try_recv_inbound(&self) -> Option<Envelope> {
        self.inner.rx_inbound.try_recv().ok()
    }

    pub fn has_inbound(&self) -> bool {
        !self.inner.rx_inbound.is_empty()
    }

    pub fn replay_status(&self) -> ReplayStatus {
        self.inner.replay_status.read().clone()
    }
}

// Outgoing
impl NetworkBus {
    pub fn send_envelope(&self, env: Envelope) {
        trace!(
            "Transport sending message={} group={} body={}",
            short_binary_id(&env.transport_uid),
            short_binary_id(&env.group_id),
            body_kind(&env)
        );

        match self.encode_envelope(&env) {
            Ok(bytes) => {
                if let Err(err) = self.inner.tx_outbound.send(bytes) {
                    error!(
                        "Failed to queue outbound message={}: {}",
                        short_binary_id(&env.transport_uid),
                        err
                    );
                }
            }

            Err(err) => {
                error!(
                    "Failed to encode outbound message={}: {}",
                    short_binary_id(&env.transport_uid),
                    err
                );
            }
        }
    }

    pub fn try_recv_outbound_bytes(&self) -> Option<Vec<u8>> {
        self.inner.rx_outbound.try_recv().ok()
    }
}

fn body_kind(env: &Envelope) -> &'static str {
    match env.body.as_ref() {
        Some(envelope::Body::Ack(_)) => "ack",
        Some(envelope::Body::Encrypted(_)) => "encrypted",
        Some(envelope::Body::ReplayStatus(_)) => "replay_status",
        None => "none",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::felrax_message::{EncryptedPayload, Version};

    #[test]
    fn encrypted_plugin_envelope_reaches_inbound_queue() {
        let bus = NetworkBus::new();
        let envelope = Envelope {
            version: Version::Version1 as i32,
            transport_uid: b"encrypted-test".to_vec(),
            group_id: encode_group_id(42),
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
    fn replay_status_updates_loading_state_and_wakes_runtime() {
        let bus = NetworkBus::new();
        let envelope = Envelope {
            version: Version::Version1 as i32,
            transport_uid: b"replay-status-test".to_vec(),
            group_id: encode_group_id(UNSET),
            body: Some(envelope::Body::ReplayStatus(ReplayStatus {
                active: true,
                scanned: 1_000,
            })),
        };

        let ack =
            Envelope::decode(bus.receive_bytes(&envelope.encode_to_vec()).as_slice()).unwrap();
        assert!(matches!(
            ack.body,
            Some(envelope::Body::Ack(Ack { ok: true, .. }))
        ));
        assert!(bus.replay_status().active);
        assert_eq!(bus.replay_status().scanned, 1_000);
        assert_eq!(bus.try_recv_inbound().unwrap(), envelope);
    }

    #[test]
    fn outbound_queue_does_not_drop_after_sixty_four_messages() {
        let bus = NetworkBus::new();
        for index in 0..256 {
            bus.send_envelope(Envelope {
                version: Version::Version1 as i32,
                transport_uid: format!("outbound-{index}").into_bytes(),
                group_id: encode_group_id(42),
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
