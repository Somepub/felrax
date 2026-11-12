//! Validation handling in the Felrax server.

use felrax_network_engine::proto::{
    discovery::{DiscoveryPacket, discovery_packet},
    message::{Envelope, Version, envelope},
};
use prost::Message as _;
use std::time::{Duration, Instant};

const WIRE_DEVICE_ID_LEN: usize = 16;

pub struct RateWindow {
    started: Instant,
    count: u32,
    limit: u32,
}

pub struct ByteRateWindow {
    started: Instant,
    bytes: u64,
    limit: u64,
}

impl ByteRateWindow {
    pub fn new(limit: u64) -> Self {
        Self {
            started: Instant::now(),
            bytes: 0,
            limit,
        }
    }

    pub fn allow(&mut self, bytes: u64) -> bool {
        if self.limit == 0 {
            return true;
        }
        if self.started.elapsed() >= Duration::from_secs(1) {
            self.started = Instant::now();
            self.bytes = 0;
        }
        if bytes > self.limit.saturating_sub(self.bytes) {
            return false;
        }
        self.bytes += bytes;
        true
    }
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
        Some(envelope::Body::Discovery(payload)) => validate_discovery(payload.packet.as_slice())?,
        _ => {}
    }
    Ok(())
}

fn validate_discovery(bytes: &[u8]) -> Result<(), String> {
    const MAX_DISCOVERY_BYTES: usize = 1024 * 1024;
    const MAX_GROUPS_PER_PRESENCE: usize = 16;
    const MAX_INVITE_MEMBERS: usize = 256;
    const MAX_INVITE_PACKAGES: usize = 256;
    const MAX_AUDIT_ENTRIES: usize = 512;
    if bytes.is_empty() || bytes.len() > MAX_DISCOVERY_BYTES {
        return Err("discovery packet size is invalid".to_owned());
    }
    let packet =
        DiscoveryPacket::decode(bytes).map_err(|_| "malformed discovery packet".to_owned())?;
    if packet.version != 1 {
        return Err("unsupported discovery packet version".to_owned());
    }
    match packet.body {
        Some(discovery_packet::Body::Announcement(value))
            if value.discovery_id.len() == 16
                && value.signing_public_key.len() == 32
                && value.encryption_public_key.len() == 32
                && value.signature.len() == 64
                && value.display_name.len() <= 128 => {}
        Some(discovery_packet::Body::Presence(value))
            if !value.group_ids.is_empty()
                && value.group_ids.len() <= MAX_GROUPS_PER_PRESENCE
                && value.group_ids.iter().all(|group| group.len() == 16)
                && value.member_id.len() == 8
                && value.signature.len() == 64
                && value.display_name.len() <= 128 => {}
        Some(discovery_packet::Body::Invite(value))
            if value.group_id.len() == 16
                && value.welcome.len() <= MAX_DISCOVERY_BYTES
                && value.group_name.len() <= 128
                && value.members.len() <= MAX_INVITE_MEMBERS
                && value.static_key_packages.len() <= MAX_INVITE_PACKAGES
                && value.audit_log.len() <= MAX_AUDIT_ENTRIES
                && value.sender_signing_public_key.len() == 32
                && value.signature.len() == 64
                && value.invite_id.len() == 16
                && (value.target_signing_public_key.is_empty()
                    || value.target_signing_public_key.len() == 32) => {}
        Some(discovery_packet::Body::InviteDecision(value))
            if value.invite_id.len() == 16
                && value.group_id.len() == 16
                && value.signing_public_key.len() == 32
                && value.signature.len() == 64 => {}
        Some(discovery_packet::Body::GroupEvent(value))
            if value.group_id.len() == 16
                && value.sender_signing_public_key.len() == 32
                && value.signature.len() == 64
                && (value.invite_id.is_empty() || value.invite_id.len() == 16)
                && (value.target_signing_public_key.is_empty()
                    || value.target_signing_public_key.len() == 32) => {}
        _ => return Err("invalid discovery packet fields".to_owned()),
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
