use crossbeam_channel::{Receiver, Sender, unbounded};
use log::{error, info};
use prost::Message;
use prost_types::Timestamp;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::felrax_message::{Ack, Envelope, Version, envelope};

#[derive(Clone)]
pub struct PluginBus {
    tx_cmd: Sender<Envelope>,
    rx_cmd: Receiver<Envelope>,
    tx_evt: Sender<Vec<u8>>,
    rx_evt: Receiver<Vec<u8>>,
}

impl PluginBus {
    pub fn new() -> Self {
        let (tx_cmd, rx_cmd) = unbounded::<Envelope>();
        let (tx_evt, rx_evt) = unbounded::<Vec<u8>>();
        Self {
            tx_cmd,
            rx_cmd,
            tx_evt,
            rx_evt,
        }
    }

    pub fn submit_message(&self, bytes: &[u8]) -> Vec<u8> {
        info!("Submitting env message");
        let env = match Envelope::decode(bytes) {
            Ok(v) => v,
            Err(e) => {
                error!("Failed to decode envelope: {}", e);
                return self.encode_ack_envelope("", false);
            }
        };

        match env.body {
            Some(envelope::Body::Command(_)) => {
                info!("Received command");
            }
            _ => {
                error!("Invalid envelope body");
                return self.encode_ack_envelope(&env.uid, false);
            }
        }

        if self.tx_cmd.send(env.clone()).is_err() {
            error!("Failed to send envelope");
            return self.encode_ack_envelope(&env.uid, false);
        }

        info!("Submitted env message");
        self.encode_ack_envelope(&env.uid, true)
    }

    pub fn try_recv_command(&self) -> Option<Envelope> {
        self.rx_cmd.try_recv().ok()
    }

    pub fn publish_event(&self, env: Envelope) {
        info!("Publishing event");
        let mut out = Vec::with_capacity(env.encoded_len());
        if env.encode(&mut out).is_ok() {
            let _ = self.tx_evt.send(out);
            info!("Published event");
        }
    }

    pub fn try_poll_event_bytes(&self) -> Option<Vec<u8>> {
        self.rx_evt.try_recv().ok()
    }

    fn encode_ack_envelope(&self, uid: &str, ok: bool) -> Vec<u8> {
        let env = Envelope {
            version: Version::Version1 as i32,
            uid: uid.to_string(),
            ts: Some(now_ts()),
            sender_uid: "host".to_string(),
            body: Some(envelope::Body::Ack(Ack {
                uid: uid.to_string(),
                ok,
            })),
        };

        let mut out = Vec::with_capacity(env.encoded_len());
        let _ = env.encode(&mut out);
        out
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
