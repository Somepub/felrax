use crate::{
    device::Device,
    felrax_message::{Ack, Envelope, Version, envelope},
    group::UNSET,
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

    pub fn submit_message(&self, bytes: &[u8]) -> Vec<u8> {
        let env = match Envelope::decode(bytes) {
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
                error!("Invalid envelope body");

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

        let mut out = Vec::with_capacity(env.encoded_len());

        if env.encode(&mut out).is_ok() {
            let _ = self.inner.tx_event.try_send(out);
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

        let mut out = Vec::with_capacity(env.encoded_len());

        let _ = env.encode(&mut out);

        out
    }

    pub fn device(&self) -> Device {
        self.inner.device.read().clone()
    }
}
