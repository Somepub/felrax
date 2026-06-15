use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use log::{debug, error};
use parking_lot::RwLock;
use prost::Message;
use prost_types::Timestamp;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::device::Device;
use crate::felrax_message::{Ack, Envelope, Version, envelope};
use crate::group::UNSET;

// In-process message bus between host and plugins: commands in and events out.
#[derive(Clone)]
pub struct PluginBus {
    inner: Arc<Inner>,
}

struct Inner {
    tx_cmd: Sender<Envelope>,
    rx_cmd: Receiver<Envelope>,
    tx_evt: Sender<Vec<u8>>,
    rx_evt: Receiver<Vec<u8>>,
    on_wake: RwLock<Option<Box<dyn Fn() + Send + Sync>>>,
    device: RwLock<Device>,
}

impl PluginBus {
    pub fn new(device: &Device) -> Self {
        let (tx_cmd, rx_cmd) = unbounded::<Envelope>();
        // Bounded event channel aEUR" prevents video frames from filling RAM when
        // the network plugin can't drain fast enough. Oldest events are dropped.
        let (tx_evt, rx_evt) = bounded::<Vec<u8>>(64);

        Self {
            inner: Arc::new(Inner {
                tx_cmd,
                rx_cmd,
                tx_evt,
                rx_evt,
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
            Ok(v) => v,
            Err(e) => {
                error!("Failed to decode envelope: {}", e);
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
                .any(|g| g.enabled && g.receive && g.id == env.group);
            if !receives {
                debug!(
                    "Dropping envelope {} — group {} not in receive list",
                    env.uid, env.group
                );
                return self.encode_ack_envelope(&env.uid, true);
            }
        }

        if self.inner.tx_cmd.send(env.clone()).is_err() {
            error!("Failed to send envelope");
            return self.encode_ack_envelope(&env.uid, false);
        }

        self.wake();

        self.encode_ack_envelope(&env.uid, true)
    }

    pub fn try_recv_command(&self) -> Option<Envelope> {
        self.inner.rx_cmd.try_recv().ok()
    }

    pub fn publish_event(&self, env: Envelope) {
        debug!(
            "Publishing event: {} {:?}",
            env.uid,
            env.body.as_ref().unwrap()
        );
        let mut out = Vec::with_capacity(env.encoded_len());
        if env.encode(&mut out).is_ok() {
            // try_send drops the frame if the channel is full (e.g. network plugin
            // is slow) rather than blocking the render thread or growing RAM.
            let _ = self.inner.tx_evt.try_send(out);
        }
    }

    pub fn try_poll_event_bytes(&self) -> Option<Vec<u8>> {
        self.inner.rx_evt.try_recv().ok()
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

fn now_ts() -> Timestamp {
    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();

    Timestamp {
        seconds: d.as_secs() as i64,
        nanos: 0,
    }
}
