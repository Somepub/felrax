use felrax_network_engine::proto::message::{Envelope, Version, envelope};
use std::time::{Duration, Instant};

const WIRE_DEVICE_ID_LEN: usize = 16;

pub struct RateWindow {
    started: Instant,
    count: u32,
    limit: u32,
}

impl RateWindow {
    pub fn new(limit: u32) -> Self {
        Self {
            started: Instant::now(),
            count: 0,
            limit,
        }
    }

    pub fn allow(&mut self) -> bool {
        if self.limit == 0 {
            return true;
        }
        if self.started.elapsed() >= Duration::from_secs(1) {
            self.started = Instant::now();
            self.count = 0;
        }
        if self.count >= self.limit {
            return false;
        }
        self.count += 1;
        true
    }
}

pub fn envelope(envelope: &Envelope, encoded_len: usize, max_bytes: usize) -> Result<(), String> {
    if encoded_len == 0 || encoded_len > max_bytes {
        return Err(format!(
            "envelope size {encoded_len} is outside 1..={max_bytes}"
        ));
    }
    if envelope.version != Version::Version1 as i32 {
        return Err("unsupported envelope version".to_owned());
    }
    if envelope.transport_uid.is_empty() || envelope.transport_uid.len() > 128 {
        return Err("invalid transport UID".to_owned());
    }
    match envelope.body.as_ref() {
        Some(envelope::Body::StaticGroup(_)) | Some(envelope::Body::Transport(_))
            if envelope.group_id.len() != 16 =>
        {
            return Err("invalid group ID".to_owned());
        }
        Some(envelope::Body::Discovery(_))
        | Some(envelope::Body::StaticGroup(_))
        | Some(envelope::Body::Transport(_)) => {}
        _ => return Err("envelope body cannot be relayed".to_owned()),
    }
    match envelope.body.as_ref() {
        Some(envelope::Body::StaticGroup(payload)) => {
            validate_sender_device_id(&payload.sender_device_id)?;
            validate_state_metadata(
                &payload.state_key,
                payload.sequence,
                payload.state_tombstone,
                payload.retain_state_history,
                payload.state_metadata_signed,
            )?;
        }
        Some(envelope::Body::Transport(payload)) => {
            validate_sender_device_id(&payload.sender_device_id)?;
            validate_state_metadata(
                &payload.state_key,
                payload.sequence,
                payload.state_tombstone,
                payload.retain_state_history,
                true,
            )?;
        }
        _ => {}
    }
    Ok(())
}

fn validate_sender_device_id(sender_device_id: &[u8]) -> Result<(), String> {
    if sender_device_id.len() != WIRE_DEVICE_ID_LEN {
        return Err("sender device ID must be 16 bytes".to_owned());
    }
    Ok(())
}

fn validate_state_metadata(
    state_key: &[u8],
    sequence: u64,
    state_tombstone: bool,
    retain_history: bool,
    metadata_signed: bool,
) -> Result<(), String> {
    if state_key.len() > 64 {
        return Err("state key is too large".to_owned());
    }
    if state_key.is_empty() && (state_tombstone || retain_history) {
        return Err("state metadata is incomplete".to_owned());
    }
    if !state_key.is_empty() && sequence == 0 {
        return Err("state sequence is missing".to_owned());
    }
    if retain_history && (state_key.is_empty() || !metadata_signed) {
        return Err("retained state requires signed metadata and a state key".to_owned());
    }
    Ok(())
}

pub fn authorized(token: &str, authorization: Option<&str>) -> bool {
    token.is_empty() || authorization == Some(&format!("Bearer {token}"))
}
