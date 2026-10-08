use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use felrax_network_engine::proto::{
    discovery::{DiscoveryPacket, discovery_packet},
    message::{Envelope, GroupMembershipGrant, envelope},
};
use felrax_network_engine::subscriptions::grant_signing_bytes;
use prost::Message as _;
use rusqlite::{Connection, OptionalExtension, params};
use std::{collections::HashSet, path::Path, sync::Mutex};
use uuid::Uuid;

#[derive(Clone)]
pub struct SubscriptionAccess {
    pub groups: HashSet<Vec<u8>>,
    pub device_id: String,
    pub device_signing_public_key: Vec<u8>,
    pub expires_at: u64,
}

impl Default for SubscriptionAccess {
    fn default() -> Self {
        Self {
            groups: HashSet::new(),
            device_id: String::new(),
            device_signing_public_key: Vec::new(),
            expires_at: u64::MAX,
        }
    }
}

impl SubscriptionAccess {
    pub fn allows_outbound(&self, envelope: &Envelope) -> bool {
        !self.expired()
            && (envelope.group_id.is_empty() || self.groups.contains(&envelope.group_id))
    }

    pub fn allows(&self, envelope: &Envelope) -> bool {
        if self.expired() {
            return false;
        }
        if !envelope.group_id.is_empty() {
            return self.groups.contains(&envelope.group_id);
        }
        let Some(envelope::Body::Discovery(payload)) = envelope.body.as_ref() else {
            return false;
        };
        let Ok(packet) = DiscoveryPacket::decode(payload.packet.as_slice()) else {
            return false;
        };
        match packet.body {
            Some(discovery_packet::Body::Invite(invite)) => {
                invite.target_signing_public_key.is_empty()
                    || invite.target_signing_public_key == self.device_signing_public_key
            }
            Some(discovery_packet::Body::KeyPackageRequest(request)) => {
                request.target_discovery_id.is_empty()
                    || request.target_discovery_id == self.device_signing_public_key
                    || request.target_discovery_id == self.device_id.as_bytes()
                    || decode_hex(&self.device_id)
                        .is_some_and(|id| request.target_discovery_id == id)
            }
            Some(discovery_packet::Body::KeyPackageResponse(_))
            | Some(discovery_packet::Body::Announcement(_))
            | Some(discovery_packet::Body::Presence(_))
            | Some(discovery_packet::Body::InviteDecision(_))
            | None => true,
        }
    }

    fn expired(&self) -> bool {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |value| value.as_secs());
        self.expires_at <= now
    }
}

pub struct SubscriptionStore {
    connection: Mutex<Connection>,
}

impl SubscriptionStore {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        let connection = Connection::open(path)?;
        connection.execute_batch(
            "CREATE TABLE IF NOT EXISTS group_subscriptions (
                group_id BLOB NOT NULL,
                device_id TEXT NOT NULL,
                device_signing_public_key BLOB NOT NULL,
                owner_signing_public_key BLOB NOT NULL,
                token TEXT PRIMARY KEY,
                expires_at INTEGER NOT NULL,
                UNIQUE(group_id, device_id)
            );
            CREATE INDEX IF NOT EXISTS group_subscriptions_token ON group_subscriptions(token);
            CREATE INDEX IF NOT EXISTS group_subscriptions_group ON group_subscriptions(group_id);",
        )?;
        Ok(Self {
            connection: Mutex::new(connection),
        })
    }

    pub fn issue(&self, grant: &GroupMembershipGrant, now: u64) -> anyhow::Result<(String, u64)> {
        let device_key: [u8; 32] = grant
            .device_signing_public_key
            .as_slice()
            .try_into()
            .map_err(|_| anyhow::anyhow!("invalid device signing key"))?;
        verify_grant(grant, &device_key, now)?;
        let token = Uuid::new_v4().to_string();
        let connection = self
            .connection
            .lock()
            .map_err(|_| anyhow::anyhow!("subscription store unavailable"))?;
        let known_owner = connection
            .query_row(
                "SELECT owner_signing_public_key FROM group_subscriptions WHERE group_id=?1 LIMIT 1",
                [&grant.group_id],
                |row| row.get::<_, Vec<u8>>(0),
            )
            .optional()?;
        if let Some(known_owner) = known_owner {
            anyhow::ensure!(
                known_owner == grant.owner_signing_public_key,
                "group owner signing key changed"
            );
        }
        connection.execute(
            "DELETE FROM group_subscriptions WHERE group_id=?1 AND device_id=?2",
            params![&grant.group_id, &grant.device_id],
        )?;
        connection.execute(
            "INSERT INTO group_subscriptions(group_id,device_id,device_signing_public_key,owner_signing_public_key,token,expires_at) VALUES(?1,?2,?3,?4,?5,?6)",
            params![
                &grant.group_id,
                &grant.device_id,
                &grant.device_signing_public_key,
                &grant.owner_signing_public_key,
                &token,
                grant.expires_at as i64,
            ],
        )?;
        Ok((token, grant.expires_at))
    }

    pub fn access(&self, token: &str, now: u64) -> anyhow::Result<Option<SubscriptionAccess>> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| anyhow::anyhow!("subscription store unavailable"))?;
        connection.execute(
            "DELETE FROM group_subscriptions WHERE expires_at<?1",
            [now as i64],
        )?;
        let mut statement = connection.prepare(
            "SELECT device_id,device_signing_public_key,expires_at FROM group_subscriptions WHERE token=?1",
        )?;
        let identity = statement
            .query_row([token], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Vec<u8>>(1)?,
                    row.get::<_, i64>(2)?.max(0) as u64,
                ))
            })
            .optional()?;
        let Some((device_id, device_signing_public_key, expires_at)) = identity else {
            return Ok(None);
        };
        let mut groups = HashSet::new();
        let mut groups_statement = connection
            .prepare("SELECT group_id FROM group_subscriptions WHERE token=?1 OR device_id=?2")?;
        let rows = groups_statement.query_map(params![token, &device_id], |row| row.get(0))?;
        for row in rows {
            groups.insert(row?);
        }
        Ok(Some(SubscriptionAccess {
            groups,
            device_id,
            device_signing_public_key,
            expires_at,
        }))
    }
}

pub fn verify_grant(
    grant: &GroupMembershipGrant,
    device_key: &[u8; 32],
    now: u64,
) -> anyhow::Result<()> {
    anyhow::ensure!(!grant.group_id.is_empty(), "group id is required");
    anyhow::ensure!(!grant.device_id.is_empty(), "device id is required");
    anyhow::ensure!(
        grant.owner_signing_public_key.len() == 32,
        "invalid owner signing key"
    );
    anyhow::ensure!(grant.signature.len() == 64, "invalid grant signature");
    anyhow::ensure!(
        grant.device_signature.len() == 64,
        "invalid device signature"
    );
    anyhow::ensure!(
        grant.device_signing_public_key.as_slice() == device_key,
        "device key mismatch"
    );
    if let Some(encoded_device_id) = decode_hex(&grant.device_id) {
        anyhow::ensure!(
            encoded_device_id == device_key,
            "device id does not match signing key"
        );
    }
    anyhow::ensure!(
        grant.issued_at <= now.saturating_add(300),
        "grant is not yet valid"
    );
    anyhow::ensure!(grant.expires_at > now, "grant has expired");
    anyhow::ensure!(
        grant.expires_at.saturating_sub(grant.issued_at) <= 90 * 86400,
        "grant lifetime is too long"
    );
    let owner = VerifyingKey::from_bytes(
        grant
            .owner_signing_public_key
            .as_slice()
            .try_into()
            .map_err(|_| anyhow::anyhow!("invalid owner signing key"))?,
    )?;
    let signature = Signature::from_bytes(
        grant
            .signature
            .as_slice()
            .try_into()
            .map_err(|_| anyhow::anyhow!("invalid grant signature"))?,
    );
    let signing_bytes = grant_signing_bytes(grant);
    owner
        .verify(&signing_bytes, &signature)
        .map_err(|_| anyhow::anyhow!("grant owner signature is invalid"))?;
    let device = VerifyingKey::from_bytes(device_key)?;
    let device_signature = Signature::from_bytes(
        grant
            .device_signature
            .as_slice()
            .try_into()
            .map_err(|_| anyhow::anyhow!("invalid device signature"))?,
    );
    device
        .verify(&signing_bytes, &device_signature)
        .map_err(|_| anyhow::anyhow!("device signature is invalid"))?;
    Ok(())
}

fn decode_hex(value: &str) -> Option<Vec<u8>> {
    if value.len() % 2 != 0 {
        return None;
    }
    (0..value.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&value[index..index + 2], 16).ok())
        .collect()
}
