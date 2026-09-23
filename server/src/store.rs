use crate::subscriptions::SubscriptionAccess;
use felrax_network_engine::proto::{
    discovery::{DiscoveryPacket, discovery_packet},
    message::{Envelope, FetchPage, FetchRequest, StoredEnvelope, envelope},
};
use prost::Message as _;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use std::path::Path;

pub struct MessageStore {
    connection: Connection,
    store_id: String,
}

struct StateMetadata {
    group_id: Vec<u8>,
    key: Vec<u8>,
    version: u64,
    expires_at: u64,
    tombstone: bool,
}

impl MessageStore {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        if path != Path::new(":memory:")
            && let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let connection = Connection::open(path)?;
        connection.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; CREATE TABLE IF NOT EXISTS metadata (key TEXT PRIMARY KEY, value TEXT NOT NULL); CREATE TABLE IF NOT EXISTS envelopes (cursor INTEGER PRIMARY KEY AUTOINCREMENT, uid BLOB NOT NULL UNIQUE, received_at INTEGER NOT NULL, group_id BLOB NOT NULL DEFAULT X'', data BLOB NOT NULL); CREATE INDEX IF NOT EXISTS envelopes_received_at ON envelopes(received_at); CREATE TABLE IF NOT EXISTS state_slots (group_id BLOB NOT NULL, state_key BLOB NOT NULL, cursor INTEGER NOT NULL UNIQUE, version INTEGER NOT NULL, expires_at INTEGER NOT NULL, tombstone INTEGER NOT NULL, PRIMARY KEY(group_id,state_key)); CREATE INDEX IF NOT EXISTS state_slots_expires_at ON state_slots(expires_at);")?;
        let has_group_id = connection.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('envelopes') WHERE name='group_id'",
            [],
            |row| row.get::<_, i64>(0),
        )? > 0;
        if !has_group_id {
            connection.execute(
                "ALTER TABLE envelopes ADD COLUMN group_id BLOB NOT NULL DEFAULT X''",
                [],
            )?;
        }
        connection.execute(
            "CREATE INDEX IF NOT EXISTS envelopes_group_id ON envelopes(group_id)",
            [],
        )?;
        let store_id = connection
            .query_row(
                "SELECT value FROM metadata WHERE key='store_id'",
                [],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        connection.execute(
            "INSERT OR REPLACE INTO metadata(key,value) VALUES('store_id',?1)",
            [&store_id],
        )?;
        let mut store = Self {
            connection,
            store_id,
        };
        store.rebuild_group_ids()?;
        store.rebuild_state_slots()?;
        Ok(store)
    }

    pub fn add(&mut self, envelope: &Envelope, received_at: u64) -> anyhow::Result<bool> {
        let metadata = state_metadata(envelope);
        let transaction = self.connection.transaction()?;
        let previous = if let Some(metadata) = metadata.as_ref() {
            transaction
                .query_row(
                    "SELECT cursor,version FROM state_slots WHERE group_id=?1 AND state_key=?2",
                    params![&metadata.group_id, &metadata.key],
                    |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)? as u64)),
                )
                .optional()?
        } else {
            None
        };
        if let (Some(metadata), Some((_, previous_version))) = (metadata.as_ref(), previous)
            && previous_version >= metadata.version
        {
            return Ok(false);
        }
        let inserted = transaction.execute(
            "INSERT OR IGNORE INTO envelopes(uid,received_at,group_id,data) VALUES(?1,?2,?3,?4)",
            params![
                &envelope.transport_uid,
                received_at as i64,
                &envelope.group_id,
                envelope.encode_to_vec()
            ],
        )? == 1;
        if !inserted {
            return Ok(false);
        }
        if let Some(metadata) = metadata {
            let cursor = transaction.last_insert_rowid();
            transaction.execute(
                "INSERT INTO state_slots(group_id,state_key,cursor,version,expires_at,tombstone) VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(group_id,state_key) DO UPDATE SET cursor=excluded.cursor,version=excluded.version,expires_at=excluded.expires_at,tombstone=excluded.tombstone",
                params![
                    metadata.group_id,
                    metadata.key,
                    cursor,
                    metadata.version.min(i64::MAX as u64) as i64,
                    metadata.expires_at.min(i64::MAX as u64) as i64,
                    i64::from(metadata.tombstone),
                ],
            )?;
            if let Some((previous_cursor, _)) = previous {
                transaction.execute(
                    "DELETE FROM envelopes WHERE cursor=?1 AND cursor<>?2",
                    params![previous_cursor, cursor],
                )?;
            }
        }
        transaction.commit()?;
        Ok(true)
    }

    pub fn fetch(&mut self, request: FetchRequest) -> anyhow::Result<FetchPage> {
        self.purge_expired_state(current_timestamp())?;
        let limit = request.limit.clamp(1, 5000) as usize;
        let max_bytes = request.max_bytes.clamp(1, 4 * 1024 * 1024) as usize;
        let high_watermark = self.connection.query_row(
            "SELECT COALESCE(MAX(cursor),0) FROM envelopes",
            [],
            |row| row.get::<_, i64>(0),
        )? as u64;
        let message_count =
            self.connection
                .query_row("SELECT COUNT(*) FROM envelopes", [], |row| {
                    row.get::<_, i64>(0)
                })? as u64;
        let before = if request.before_cursor == 0 {
            high_watermark.saturating_add(1)
        } else {
            request.before_cursor.min(high_watermark.saturating_add(1))
        };
        let order = if request.newest_first { "DESC" } else { "ASC" };
        let sql = format!(
            "SELECT cursor,data FROM envelopes WHERE cursor>?1 AND cursor<?2 ORDER BY cursor {order} LIMIT ?3"
        );
        let mut statement = self.connection.prepare(&sql)?;
        let rows = statement.query_map(
            params![
                request.after_cursor as i64,
                before as i64,
                (limit + 1) as i64
            ],
            |row| Ok((row.get::<_, i64>(0)? as u64, row.get::<_, Vec<u8>>(1)?)),
        )?;
        let mut items = Vec::new();
        let mut bytes = 0usize;
        let mut has_more = false;
        for row in rows {
            let (cursor, data) = row?;
            if items.len() == limit
                || (!items.is_empty() && bytes.saturating_add(data.len()) > max_bytes)
            {
                has_more = true;
                break;
            }
            if let Ok(envelope) = Envelope::decode(data.as_slice()) {
                bytes = bytes.saturating_add(data.len());
                items.push(StoredEnvelope {
                    cursor,
                    envelope: Some(envelope),
                });
            }
        }
        log::debug!(
            "history fetch store={} after={} returned={} server_total={} high_watermark={} has_more={}",
            self.store_id,
            request.after_cursor,
            items.len(),
            message_count,
            high_watermark,
            has_more,
        );
        Ok(FetchPage {
            store_id: self.store_id.clone(),
            high_watermark,
            message_count,
            items,
            has_more,
        })
    }

    pub fn fetch_authorized(
        &mut self,
        request: FetchRequest,
        access: &SubscriptionAccess,
    ) -> anyhow::Result<FetchPage> {
        self.purge_expired_state(current_timestamp())?;
        let limit = request.limit.clamp(1, 5000) as usize;
        let max_bytes = request.max_bytes.clamp(1, 4 * 1024 * 1024) as usize;
        let high_watermark = self.connection.query_row(
            "SELECT COALESCE(MAX(cursor),0) FROM envelopes",
            [],
            |row| row.get::<_, i64>(0),
        )? as u64;
        let candidates = self.authorized_rows(access)?;
        let message_count = candidates
            .iter()
            .filter(|(_, envelope)| access.allows(envelope))
            .count() as u64;
        let before = if request.before_cursor == 0 {
            high_watermark.saturating_add(1)
        } else {
            request.before_cursor.min(high_watermark.saturating_add(1))
        };
        let mut rows = candidates
            .into_iter()
            .filter(|(cursor, envelope)| {
                *cursor > request.after_cursor && *cursor < before && access.allows(envelope)
            })
            .collect::<Vec<_>>();
        if request.newest_first {
            rows.reverse();
        }
        let mut items = Vec::new();
        let mut bytes = 0usize;
        let mut has_more = false;
        for (cursor, envelope) in rows {
            let encoded_len = envelope.encoded_len();
            if items.len() == limit
                || (!items.is_empty() && bytes.saturating_add(encoded_len) > max_bytes)
            {
                has_more = true;
                break;
            }
            bytes = bytes.saturating_add(encoded_len);
            items.push(StoredEnvelope {
                cursor,
                envelope: Some(envelope),
            });
        }
        Ok(FetchPage {
            store_id: self.store_id.clone(),
            high_watermark,
            message_count,
            items,
            has_more,
        })
    }

    fn authorized_rows(&self, access: &SubscriptionAccess) -> anyhow::Result<Vec<(u64, Envelope)>> {
        let mut clauses = vec!["(group_id = ?1 OR length(group_id)=0)".to_owned()];
        let mut values = vec![rusqlite::types::Value::Blob(Vec::new())];
        for (index, group_id) in access.groups.iter().enumerate() {
            clauses[0].push_str(&format!(" OR group_id = ?{}", index + 2));
            values.push(rusqlite::types::Value::Blob(group_id.clone()));
        }
        let sql = format!(
            "SELECT cursor,data FROM envelopes WHERE {} ORDER BY cursor ASC",
            clauses.join(" AND ")
        );
        let mut statement = self.connection.prepare(&sql)?;
        let rows = statement.query_map(params_from_iter(values), |row| {
            Ok((row.get::<_, i64>(0)? as u64, row.get::<_, Vec<u8>>(1)?))
        })?;
        let mut result = Vec::new();
        for row in rows {
            let (cursor, data) = row?;
            if let Ok(envelope) = Envelope::decode(data.as_slice()) {
                result.push((cursor, envelope));
            }
        }
        Ok(result)
    }

    pub fn compact(
        &mut self,
        retention_days: u64,
        max_history_envelopes: u64,
        max_history_bytes: u64,
        now: u64,
    ) -> anyhow::Result<usize> {
        let mut removed = self.purge_expired_state(now)?;
        let cutoff = now.saturating_sub(retention_days.saturating_mul(86400));
        if retention_days > 0 {
            removed += self.connection.execute(
                "DELETE FROM envelopes WHERE received_at<?1 AND cursor NOT IN (SELECT cursor FROM state_slots)",
                [cutoff as i64],
            )?;
        }
        if max_history_envelopes > 0 {
            removed += self.connection.execute(
                "DELETE FROM envelopes WHERE cursor IN (SELECT cursor FROM (SELECT cursor, ROW_NUMBER() OVER (ORDER BY cursor DESC) AS row_number FROM envelopes) WHERE row_number > ?1) AND cursor NOT IN (SELECT cursor FROM state_slots)",
                [max_history_envelopes.min(i64::MAX as u64) as i64],
            )?;
        }
        if max_history_bytes > 0 {
            removed += self.connection.execute(
                "DELETE FROM envelopes WHERE cursor IN (SELECT cursor FROM (SELECT cursor, SUM(length(data)) OVER (ORDER BY cursor DESC) AS retained_bytes FROM envelopes) WHERE retained_bytes > ?1) AND cursor NOT IN (SELECT cursor FROM state_slots)",
                [max_history_bytes.min(i64::MAX as u64) as i64],
            )?;
        }
        Ok(removed)
    }

    fn purge_expired_state(&mut self, now: u64) -> anyhow::Result<usize> {
        let transaction = self.connection.transaction()?;
        let removed = transaction.execute(
            "DELETE FROM envelopes WHERE cursor IN (SELECT cursor FROM state_slots WHERE expires_at>0 AND expires_at<=?1)",
            [now.min(i64::MAX as u64) as i64],
        )?;
        transaction.execute(
            "DELETE FROM state_slots WHERE expires_at>0 AND expires_at<=?1",
            [now.min(i64::MAX as u64) as i64],
        )?;
        transaction.commit()?;
        Ok(removed)
    }

    fn rebuild_state_slots(&mut self) -> anyhow::Result<()> {
        let transaction = self.connection.transaction()?;
        transaction.execute("DELETE FROM state_slots", [])?;
        let rows = {
            let mut statement =
                transaction.prepare("SELECT cursor,data FROM envelopes ORDER BY cursor ASC")?;
            statement
                .query_map([], |row| {
                    Ok((row.get::<_, i64>(0)?, row.get::<_, Vec<u8>>(1)?))
                })?
                .collect::<Result<Vec<_>, _>>()?
        };
        for (cursor, data) in rows {
            let Ok(envelope) = Envelope::decode(data.as_slice()) else {
                continue;
            };
            let Some(metadata) = state_metadata(&envelope) else {
                continue;
            };
            let previous = transaction
                .query_row(
                    "SELECT cursor,version FROM state_slots WHERE group_id=?1 AND state_key=?2",
                    params![&metadata.group_id, &metadata.key],
                    |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)? as u64)),
                )
                .optional()?;
            if previous.is_some_and(|(_, version)| version >= metadata.version) {
                continue;
            }
            transaction.execute(
                "INSERT INTO state_slots(group_id,state_key,cursor,version,expires_at,tombstone) VALUES(?1,?2,?3,?4,?5,?6)",
                params![
                    metadata.group_id,
                    metadata.key,
                    cursor,
                    metadata.version.min(i64::MAX as u64) as i64,
                    metadata.expires_at.min(i64::MAX as u64) as i64,
                    i64::from(metadata.tombstone),
                ],
            )?;
            if let Some((previous_cursor, _)) = previous {
                transaction.execute("DELETE FROM envelopes WHERE cursor=?1", [previous_cursor])?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    fn rebuild_group_ids(&mut self) -> anyhow::Result<()> {
        let transaction = self.connection.transaction()?;
        let rows = {
            let mut statement = transaction
                .prepare("SELECT cursor,data FROM envelopes WHERE length(group_id)=0")?;
            statement
                .query_map([], |row| {
                    Ok((row.get::<_, i64>(0)?, row.get::<_, Vec<u8>>(1)?))
                })?
                .collect::<Result<Vec<_>, _>>()?
        };
        for (cursor, data) in rows {
            let Ok(envelope) = Envelope::decode(data.as_slice()) else {
                continue;
            };
            if !envelope.group_id.is_empty() {
                transaction.execute(
                    "UPDATE envelopes SET group_id=?1 WHERE cursor=?2",
                    params![&envelope.group_id, cursor],
                )?;
            }
        }
        transaction.commit()?;
        Ok(())
    }
}

fn state_metadata(envelope: &Envelope) -> Option<StateMetadata> {
    let metadata = match envelope.body.as_ref()? {
        envelope::Body::StaticGroup(payload) if !payload.state_key.is_empty() => {
            Some(StateMetadata {
                group_id: envelope.group_id.clone(),
                key: payload.state_key.clone(),
                version: payload.state_version,
                expires_at: payload.expires_at,
                tombstone: payload.state_tombstone,
            })
        }
        envelope::Body::Transport(payload) if !payload.state_key.is_empty() => {
            Some(StateMetadata {
                group_id: envelope.group_id.clone(),
                key: payload.state_key.clone(),
                version: payload.state_version,
                expires_at: payload.expires_at,
                tombstone: payload.state_tombstone,
            })
        }
        envelope::Body::Discovery(payload) => {
            discovery_state_metadata(&DiscoveryPacket::decode(payload.packet.as_slice()).ok()?)
        }
        _ => return None,
    };
    metadata.and_then(|metadata| (metadata.version > 0).then_some(metadata))
}

fn discovery_state_metadata(packet: &DiscoveryPacket) -> Option<StateMetadata> {
    let (kind, identity, version, expires_at) = match packet.body.as_ref()? {
        discovery_packet::Body::Announcement(value) => (
            b"announcement".as_slice(),
            value.signing_public_key.as_slice(),
            value.expires_at,
            value.expires_at,
        ),
        discovery_packet::Body::Presence(value) => (
            b"presence".as_slice(),
            value.member_id.as_slice(),
            value.observed_at,
            value.expires_at,
        ),
        discovery_packet::Body::KeyPackageRequest(value) => (
            b"key-package-request".as_slice(),
            value.request_id.as_slice(),
            value.expires_at,
            value.expires_at,
        ),
        discovery_packet::Body::KeyPackageResponse(value) => (
            b"key-package-response".as_slice(),
            value.request_id.as_slice(),
            value.expires_at,
            value.expires_at,
        ),
        discovery_packet::Body::Invite(value) => (
            b"invite".as_slice(),
            value.invite_id.as_slice(),
            value.expires_at,
            value.expires_at,
        ),
        discovery_packet::Body::InviteDecision(value) => (
            b"invite-decision".as_slice(),
            value.invite_id.as_slice(),
            value.decided_at,
            value.expires_at,
        ),
    };
    if identity.is_empty() || version == 0 {
        return None;
    }
    let mut key = Vec::with_capacity(kind.len() + 1 + identity.len());
    key.extend_from_slice(kind);
    key.push(0);
    key.extend_from_slice(identity);
    Some(StateMetadata {
        group_id: Vec::new(),
        key,
        version,
        expires_at,
        tombstone: false,
    })
}

fn current_timestamp() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::subscriptions::SubscriptionAccess;
    use felrax_network_engine::proto::message::{StaticGroupPayload, Version};
    use std::collections::HashSet;

    fn state_envelope(uid: u8, key: &[u8], version: u64, expires_at: u64) -> Envelope {
        Envelope {
            version: Version::Version1.into(),
            transport_uid: vec![uid],
            group_id: vec![7; 16],
            body: Some(envelope::Body::StaticGroup(StaticGroupPayload {
                state_key: key.to_vec(),
                state_version: version,
                expires_at,
                ..StaticGroupPayload::default()
            })),
        }
    }

    fn all(store: &mut MessageStore) -> FetchPage {
        store
            .fetch(FetchRequest {
                limit: 100,
                max_bytes: 1024 * 1024,
                ..FetchRequest::default()
            })
            .unwrap()
    }

    #[test]
    fn state_slot_keeps_only_the_latest_version() {
        let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
        assert!(store.add(&state_envelope(1, b"feature", 1, 0), 1).unwrap());
        assert!(store.add(&state_envelope(2, b"feature", 2, 0), 2).unwrap());
        assert!(!store.add(&state_envelope(3, b"feature", 1, 0), 3).unwrap());
        let page = all(&mut store);
        assert_eq!(page.message_count, 1);
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].envelope.as_ref().unwrap().transport_uid, [2]);
    }

    #[test]
    fn expired_state_is_not_returned() {
        let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
        assert!(store.add(&state_envelope(1, b"pli", 1, 1), 1).unwrap());
        let page = all(&mut store);
        assert_eq!(page.message_count, 0);
        assert!(page.items.is_empty());
    }

    #[test]
    fn retention_preserves_current_state() {
        let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
        assert!(store.add(&state_envelope(1, b"feature", 1, 0), 1).unwrap());
        let removed = store.compact(1, 0, 0, 200_000).unwrap();
        assert_eq!(removed, 0);
        assert_eq!(all(&mut store).message_count, 1);
    }

    #[test]
    fn authorized_fetch_excludes_unsubscribed_groups() {
        let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
        let mut first = state_envelope(1, b"first", 1, 0);
        first.group_id = vec![1; 16];
        let mut second = state_envelope(2, b"second", 1, 0);
        second.group_id = vec![2; 16];
        assert!(store.add(&first, 1).unwrap());
        assert!(store.add(&second, 1).unwrap());
        let access = SubscriptionAccess {
            groups: HashSet::from([vec![1; 16]]),
            ..SubscriptionAccess::default()
        };
        let page = store
            .fetch_authorized(FetchRequest::default(), &access)
            .unwrap();
        assert_eq!(page.message_count, 1);
        assert_eq!(page.items.len(), 1);
        assert_eq!(
            page.items[0].envelope.as_ref().unwrap().group_id,
            vec![1; 16]
        );
    }

    #[test]
    fn authorized_group_ids_are_bound_values() {
        let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
        let malicious_group = b"' OR 1=1; DROP TABLE envelopes;--".to_vec();
        let mut envelope = state_envelope(1, b"bound", 1, 0);
        envelope.group_id = malicious_group.clone();
        assert!(store.add(&envelope, 1).unwrap());
        let access = SubscriptionAccess {
            groups: HashSet::from([malicious_group]),
            ..SubscriptionAccess::default()
        };
        let page = store
            .fetch_authorized(FetchRequest::default(), &access)
            .unwrap();
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.message_count, 1);
        assert_eq!(
            store.fetch(FetchRequest::default()).unwrap().message_count,
            1
        );
    }

    #[test]
    fn unregistered_access_does_not_receive_groupless_application_data() {
        let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
        let mut envelope = state_envelope(1, b"groupless", 0, 0);
        envelope.group_id.clear();
        assert!(store.add(&envelope, 1).unwrap());
        let page = store
            .fetch_authorized(FetchRequest::default(), &SubscriptionAccess::default())
            .unwrap();
        assert_eq!(page.message_count, 0);
        assert!(page.items.is_empty());
    }
}
