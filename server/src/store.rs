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
    retain_history: bool,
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
        connection.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; CREATE TABLE IF NOT EXISTS metadata (key TEXT PRIMARY KEY, value TEXT NOT NULL); CREATE TABLE IF NOT EXISTS envelopes (cursor INTEGER PRIMARY KEY AUTOINCREMENT, uid BLOB NOT NULL UNIQUE, received_at INTEGER NOT NULL, group_id BLOB NOT NULL DEFAULT X'', data BLOB NOT NULL, retained_state_history INTEGER NOT NULL DEFAULT 0); CREATE INDEX IF NOT EXISTS envelopes_received_at ON envelopes(received_at); CREATE INDEX IF NOT EXISTS envelopes_retained_state_history ON envelopes(retained_state_history); CREATE TABLE IF NOT EXISTS state_slots (group_id BLOB NOT NULL, state_key BLOB NOT NULL, cursor INTEGER NOT NULL UNIQUE, version INTEGER NOT NULL, expires_at INTEGER NOT NULL, tombstone INTEGER NOT NULL, retain_history INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(group_id,state_key)); CREATE INDEX IF NOT EXISTS state_slots_expires_at ON state_slots(expires_at); CREATE INDEX IF NOT EXISTS state_slots_cursor ON state_slots(cursor);")?;
        let has_retained_state_history = connection.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('envelopes') WHERE name='retained_state_history'",
            [],
            |row| row.get::<_, i64>(0),
        )? > 0;
        if !has_retained_state_history {
            connection.execute(
                "ALTER TABLE envelopes ADD COLUMN retained_state_history INTEGER NOT NULL DEFAULT 0",
                [],
            )?;
        }
        let has_retain_history = connection.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('state_slots') WHERE name='retain_history'",
            [],
            |row| row.get::<_, i64>(0),
        )? > 0;
        if !has_retain_history {
            connection.execute(
                "ALTER TABLE state_slots ADD COLUMN retain_history INTEGER NOT NULL DEFAULT 0",
                [],
            )?;
        }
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
        let retained_state_history = metadata
            .as_ref()
            .is_some_and(|metadata| metadata.retain_history);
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
            "INSERT OR IGNORE INTO envelopes(uid,received_at,group_id,data,retained_state_history) VALUES(?1,?2,?3,?4,?5)",
            params![
                &envelope.transport_uid,
                received_at as i64,
                &envelope.group_id,
                envelope.encode_to_vec(),
                i64::from(retained_state_history),
            ],
        )? == 1;
        if !inserted {
            return Ok(false);
        }
        if let Some(metadata) = metadata {
            let cursor = transaction.last_insert_rowid();
            transaction.execute(
                "INSERT INTO state_slots(group_id,state_key,cursor,version,expires_at,tombstone,retain_history) VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(group_id,state_key) DO UPDATE SET cursor=excluded.cursor,version=excluded.version,expires_at=excluded.expires_at,tombstone=excluded.tombstone,retain_history=excluded.retain_history",
                params![
                    metadata.group_id,
                    metadata.key,
                    cursor,
                    metadata.version.min(i64::MAX as u64) as i64,
                    metadata.expires_at.min(i64::MAX as u64) as i64,
                    i64::from(metadata.tombstone),
                    i64::from(metadata.retain_history),
                ],
            )?;
            if let Some((previous_cursor, _)) = previous
                && !metadata.retain_history
            {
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
        if request.current_state_only {
            return self.fetch_state(request, None);
        }
        self.purge_expired_state(current_timestamp())?;
        let limit = request.limit.clamp(1, 5000) as usize;
        let max_bytes = request.max_bytes.clamp(1, 4 * 1024 * 1024) as usize;
        let high_watermark = self.connection.query_row(
            "SELECT COALESCE((SELECT seq FROM sqlite_sequence WHERE name='envelopes'),0)",
            [],
            |row| row.get::<_, i64>(0),
        )? as u64;
        let message_count = self.message_count(&request)?;
        let before = if request.before_cursor == 0 {
            high_watermark.saturating_add(1)
        } else {
            request.before_cursor.min(high_watermark.saturating_add(1))
        };
        let order = if request.newest_first { "DESC" } else { "ASC" };
        let history_filter = history_filter_sql("retained_state_history", &request);
        let sql = format!(
            "SELECT cursor,data FROM envelopes WHERE cursor>?1 AND cursor<?2{history_filter} ORDER BY cursor {order} LIMIT ?3"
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
            current_state_only: false,
        })
    }

    pub fn fetch_authorized(
        &mut self,
        request: FetchRequest,
        access: &SubscriptionAccess,
    ) -> anyhow::Result<FetchPage> {
        if request.current_state_only {
            return self.fetch_state(request, Some(access));
        }
        let started = std::time::Instant::now();
        self.purge_expired_state(current_timestamp())?;
        let limit = request.limit.clamp(1, 5000) as usize;
        let max_bytes = request.max_bytes.clamp(1, 4 * 1024 * 1024) as usize;
        let high_watermark = self.connection.query_row(
            "SELECT COALESCE((SELECT seq FROM sqlite_sequence WHERE name='envelopes'),0)",
            [],
            |row| row.get::<_, i64>(0),
        )? as u64;
        let message_count = self.authorized_message_count(access, &request)?;
        let before = if request.before_cursor == 0 {
            high_watermark.saturating_add(1)
        } else {
            request.before_cursor.min(high_watermark.saturating_add(1))
        };
        let mut values = vec![
            rusqlite::types::Value::Integer(request.after_cursor.min(i64::MAX as u64) as i64),
            rusqlite::types::Value::Integer(before.min(i64::MAX as u64) as i64),
            rusqlite::types::Value::Blob(Vec::new()),
        ];
        let mut placeholders = vec!["?3".to_owned()];
        for group_id in access.groups.iter().filter(|id| !id.is_empty()) {
            values.push(rusqlite::types::Value::Blob(group_id.clone()));
            placeholders.push(format!("?{}", values.len()));
        }
        let order = if request.newest_first { "DESC" } else { "ASC" };
        let history_filter = history_filter_sql("retained_state_history", &request);
        let sql = format!(
            "SELECT cursor,data FROM envelopes WHERE cursor>?1 AND cursor<?2{history_filter} AND group_id IN ({}) ORDER BY cursor {order}",
            placeholders.join(",")
        );
        let mut statement = self.connection.prepare(&sql)?;
        let mut rows = statement.query(params_from_iter(values))?;
        let mut items = Vec::new();
        let mut bytes = 0usize;
        let mut has_more = false;
        while let Some(row) = rows.next()? {
            let cursor = row.get::<_, i64>(0)? as u64;
            let data = row.get_ref(1)?.as_blob()?;
            let Ok(envelope) = Envelope::decode(data) else {
                continue;
            };
            if !access.allows(&envelope) {
                continue;
            }
            let encoded_len = data.len();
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
        log::debug!(
            "authorized history fetch after={} returned={} bytes={} server_total={} has_more={} elapsed_ms={}",
            request.after_cursor,
            items.len(),
            bytes,
            message_count,
            has_more,
            started.elapsed().as_millis(),
        );
        Ok(FetchPage {
            store_id: self.store_id.clone(),
            high_watermark,
            message_count,
            items,
            has_more,
            current_state_only: false,
        })
    }

    fn fetch_state(
        &mut self,
        request: FetchRequest,
        access: Option<&SubscriptionAccess>,
    ) -> anyhow::Result<FetchPage> {
        let started = std::time::Instant::now();
        self.purge_expired_state(current_timestamp())?;
        let high_watermark = self.connection.query_row(
            "SELECT COALESCE((SELECT seq FROM sqlite_sequence WHERE name='envelopes'),0)",
            [],
            |row| row.get::<_, i64>(0),
        )? as u64;
        let before = if request.before_cursor == 0 {
            high_watermark.saturating_add(1)
        } else {
            request.before_cursor.min(high_watermark.saturating_add(1))
        };
        let order = if request.newest_first { "DESC" } else { "ASC" };
        let mut values = vec![
            rusqlite::types::Value::Integer(request.after_cursor.min(i64::MAX as u64) as i64),
            rusqlite::types::Value::Integer(before.min(i64::MAX as u64) as i64),
        ];
        let group_filter = if let Some(access) = access {
            values.push(rusqlite::types::Value::Blob(Vec::new()));
            let mut placeholders = vec!["?3".to_owned()];
            for group_id in access.groups.iter().filter(|id| !id.is_empty()) {
                values.push(rusqlite::types::Value::Blob(group_id.clone()));
                placeholders.push(format!("?{}", values.len()));
            }
            format!(" AND s.group_id IN ({})", placeholders.join(","))
        } else {
            String::new()
        };
        let history_filter = history_filter_sql("s.retain_history", &request);
        let sql = format!(
            "SELECT s.cursor,e.data FROM state_slots s INDEXED BY state_slots_cursor CROSS JOIN envelopes e ON e.cursor=s.cursor WHERE s.cursor>?1 AND s.cursor<?2{group_filter}{history_filter} ORDER BY s.cursor {order}"
        );
        let mut statement = self.connection.prepare(&sql)?;
        let mut rows = statement.query(params_from_iter(values))?;
        let limit = request.limit.clamp(1, 5000) as usize;
        let max_bytes = request.max_bytes.clamp(1, 4 * 1024 * 1024) as usize;
        let mut items = Vec::new();
        let mut bytes = 0usize;
        let mut has_more = false;
        while let Some(row) = rows.next()? {
            let cursor = row.get::<_, i64>(0)? as u64;
            let data = row.get_ref(1)?.as_blob()?;
            let Ok(envelope) = Envelope::decode(data) else {
                continue;
            };
            if access.is_some_and(|access| !access.allows(&envelope)) {
                continue;
            }
            if items.len() == limit
                || (!items.is_empty() && bytes.saturating_add(data.len()) > max_bytes)
            {
                has_more = true;
                break;
            }
            bytes = bytes.saturating_add(data.len());
            items.push(StoredEnvelope {
                cursor,
                envelope: Some(envelope),
            });
        }
        let message_count = if request.before_cursor == 0 {
            match access {
                Some(access) => self.authorized_message_count(access, &request)?,
                None => self.connection.query_row(
                    &format!(
                        "SELECT COUNT(*) FROM envelopes WHERE 1=1{}",
                        history_filter_sql("retained_state_history", &request)
                    ),
                    [],
                    |row| row.get::<_, i64>(0),
                )? as u64,
            }
        } else {
            0
        };
        log::debug!(
            "current state fetch after={} before={} returned={} bytes={} has_more={} elapsed_ms={}",
            request.after_cursor,
            before,
            items.len(),
            bytes,
            has_more,
            started.elapsed().as_millis()
        );
        Ok(FetchPage {
            store_id: self.store_id.clone(),
            high_watermark,
            message_count,
            items,
            has_more,
            current_state_only: true,
        })
    }

    fn message_count(&self, request: &FetchRequest) -> anyhow::Result<u64> {
        let filter = history_filter_sql("retained_state_history", request);
        Ok(self.connection.query_row(
            &format!("SELECT COUNT(*) FROM envelopes WHERE 1=1{filter}"),
            [],
            |row| row.get::<_, i64>(0),
        )? as u64)
    }

    fn authorized_message_count(
        &self,
        access: &SubscriptionAccess,
        request: &FetchRequest,
    ) -> anyhow::Result<u64> {
        if access.expires_at <= current_timestamp() {
            return Ok(0);
        }
        let mut count = 0u64;
        let filter = history_filter_sql("retained_state_history", request);
        let mut statement = self.connection.prepare(&format!(
            "SELECT COUNT(*) FROM envelopes WHERE group_id=?1{filter}"
        ))?;
        for group_id in access.groups.iter().filter(|id| !id.is_empty()) {
            count += statement.query_row([group_id], |row| row.get::<_, i64>(0))? as u64;
        }
        let mut statement = self
            .connection
            .prepare_cached("SELECT data FROM envelopes WHERE group_id=X''")?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            if let Ok(envelope) = Envelope::decode(row.get_ref(0)?.as_blob()?) {
                let retained = retains_state_history(&envelope);
                if history_filter_allows(retained, request) {
                    count += u64::from(access.allows(&envelope));
                }
            }
        }
        Ok(count)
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
            "DELETE FROM envelopes WHERE cursor IN (SELECT cursor FROM state_slots WHERE expires_at>0 AND expires_at<=?1 AND retain_history=0)",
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
        transaction.execute("UPDATE envelopes SET retained_state_history=0", [])?;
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
            transaction.execute(
                "UPDATE envelopes SET retained_state_history=?1 WHERE cursor=?2",
                params![i64::from(metadata.retain_history), cursor],
            )?;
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
                "INSERT INTO state_slots(group_id,state_key,cursor,version,expires_at,tombstone,retain_history) VALUES(?1,?2,?3,?4,?5,?6,?7)",
                params![
                    metadata.group_id,
                    metadata.key,
                    cursor,
                    metadata.version.min(i64::MAX as u64) as i64,
                    metadata.expires_at.min(i64::MAX as u64) as i64,
                    i64::from(metadata.tombstone),
                    i64::from(metadata.retain_history),
                ],
            )?;
            if let Some((previous_cursor, _)) = previous
                && !metadata.retain_history
            {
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
                version: payload.sequence,
                expires_at: payload.expires_at,
                tombstone: payload.state_tombstone,
                retain_history: payload.retain_state_history,
            })
        }
        envelope::Body::Transport(payload) if !payload.state_key.is_empty() => {
            Some(StateMetadata {
                group_id: envelope.group_id.clone(),
                key: payload.state_key.clone(),
                version: payload.sequence,
                expires_at: payload.expires_at,
                tombstone: payload.state_tombstone,
                retain_history: payload.retain_state_history,
            })
        }
        envelope::Body::Discovery(payload) => {
            discovery_state_metadata(&DiscoveryPacket::decode(payload.packet.as_slice()).ok()?)
        }
        _ => return None,
    };
    metadata.and_then(|metadata| (metadata.version > 0).then_some(metadata))
}

fn history_filter_sql(column: &str, request: &FetchRequest) -> &'static str {
    match (
        request.exclude_retained_state_history,
        request.retained_state_only,
    ) {
        (true, true) => " AND 1=0",
        (true, false) => match column {
            "s.retain_history" => " AND s.retain_history=0",
            _ => " AND retained_state_history=0",
        },
        (false, true) => match column {
            "s.retain_history" => " AND s.retain_history=1",
            _ => " AND retained_state_history=1",
        },
        (false, false) => "",
    }
}

fn retains_state_history(envelope: &Envelope) -> bool {
    match envelope.body.as_ref() {
        Some(envelope::Body::StaticGroup(payload)) => payload.retain_state_history,
        Some(envelope::Body::Transport(payload)) => payload.retain_state_history,
        _ => false,
    }
}

fn history_filter_allows(retained: bool, request: &FetchRequest) -> bool {
    match (
        request.exclude_retained_state_history,
        request.retained_state_only,
    ) {
        (true, true) => false,
        (true, false) => !retained,
        (false, true) => retained,
        (false, false) => true,
    }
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
        discovery_packet::Body::GroupEvent(_) => return None,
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
        retain_history: false,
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
                sequence: version,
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

    #[test]
    fn authorized_history_pages_respect_cursor_bytes_and_order() {
        let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
        for index in 1u64..=20_000 {
            let mut envelope = state_envelope(0, b"", 0, 0);
            envelope.transport_uid = index.to_be_bytes().to_vec();
            envelope.group_id = vec![if index % 2 == 0 { 1 } else { 2 }; 16];
            store.add(&envelope, index).unwrap();
        }
        let access = SubscriptionAccess {
            groups: HashSet::from([vec![1; 16]]),
            ..SubscriptionAccess::default()
        };
        let started = std::time::Instant::now();
        let mut after = 0;
        let mut received = Vec::new();
        loop {
            let page = store
                .fetch_authorized(
                    FetchRequest {
                        after_cursor: after,
                        before_cursor: 20_001,
                        limit: 127,
                        max_bytes: 4096,
                        newest_first: false,
                        current_state_only: false,
                        ..FetchRequest::default()
                    },
                    &access,
                )
                .unwrap();
            assert_eq!(page.message_count, 10_000);
            assert!(page.items.len() <= 127);
            assert!(
                page.items
                    .iter()
                    .map(|item| item.envelope.as_ref().unwrap().encoded_len())
                    .sum::<usize>()
                    <= 4096
            );
            for item in &page.items {
                assert!(item.cursor > after);
                assert_eq!(item.envelope.as_ref().unwrap().group_id, vec![1; 16]);
                after = item.cursor;
                received.push(item.cursor);
            }
            if !page.has_more {
                break;
            }
            assert!(!page.items.is_empty());
        }
        assert_eq!(received, (2..=20_000).step_by(2).collect::<Vec<_>>());
        eprintln!("Authorized 10,000-envelope replay: {:?}", started.elapsed());
        let page = store
            .fetch_authorized(
                FetchRequest {
                    after_cursor: 10,
                    before_cursor: 20,
                    limit: 2,
                    max_bytes: 4096,
                    newest_first: true,
                    current_state_only: false,
                    ..FetchRequest::default()
                },
                &access,
            )
            .unwrap();
        assert_eq!(
            page.items
                .iter()
                .map(|item| item.cursor)
                .collect::<Vec<_>>(),
            vec![18, 16]
        );
        assert!(page.has_more);
        let page = store
            .fetch_authorized(
                FetchRequest {
                    after_cursor: 10,
                    before_cursor: 16,
                    limit: 2,
                    max_bytes: 1,
                    newest_first: true,
                    current_state_only: false,
                    ..FetchRequest::default()
                },
                &access,
            )
            .unwrap();
        assert_eq!(page.items[0].cursor, 14);
        assert_eq!(page.items.len(), 1);
        assert!(page.has_more);
    }

    #[test]
    fn authorized_history_keeps_targeted_discovery_private() {
        use felrax_network_engine::proto::discovery::GroupInvite;
        use felrax_network_engine::proto::message::DiscoveryPayload;
        let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
        for target in [1u8, 2, 3] {
            let packet = DiscoveryPacket {
                body: Some(discovery_packet::Body::Invite(GroupInvite {
                    target_signing_public_key: vec![target; 32],
                    ..Default::default()
                })),
                ..Default::default()
            };
            store
                .add(
                    &Envelope {
                        transport_uid: vec![target],
                        body: Some(envelope::Body::Discovery(DiscoveryPayload {
                            packet: packet.encode_to_vec(),
                        })),
                        ..Default::default()
                    },
                    1,
                )
                .unwrap();
        }
        let access = SubscriptionAccess {
            device_signing_public_key: vec![2; 32],
            ..Default::default()
        };
        let page = store
            .fetch_authorized(
                FetchRequest {
                    limit: 1,
                    max_bytes: 4096,
                    ..Default::default()
                },
                &access,
            )
            .unwrap();
        assert_eq!(page.message_count, 1);
        assert_eq!(page.items.len(), 1);
        assert_eq!(
            page.items[0].envelope.as_ref().unwrap().transport_uid,
            vec![2]
        );
        assert!(!page.has_more);
        let expired = SubscriptionAccess {
            expires_at: 1,
            ..access
        };
        let page = store
            .fetch_authorized(FetchRequest::default(), &expired)
            .unwrap();
        assert_eq!(page.message_count, 0);
        assert!(page.items.is_empty());
    }

    #[test]
    fn current_state_fetch_keeps_latest_pli_without_erasing_its_archive() {
        let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
        for version in 1..=3u8 {
            let mut envelope = state_envelope(version, b"sender-pli", version as u64, 0);
            if let Some(envelope::Body::StaticGroup(payload)) = envelope.body.as_mut() {
                payload.retain_state_history = true;
            }
            store.add(&envelope, version as u64).unwrap();
        }
        assert_eq!(all(&mut store).items.len(), 3);
        let snapshot = store
            .fetch(FetchRequest {
                current_state_only: true,
                newest_first: true,
                limit: 100,
                max_bytes: 4096,
                ..Default::default()
            })
            .unwrap();
        assert!(snapshot.current_state_only);
        assert_eq!(snapshot.items.len(), 1);
        assert_eq!(
            snapshot.items[0].envelope.as_ref().unwrap().transport_uid,
            vec![3]
        );
        assert_eq!(snapshot.high_watermark, 3);
        assert_eq!(snapshot.message_count, 3);
    }

    #[test]
    fn history_filters_separate_retained_pli_from_normal_replay() {
        let mut store = MessageStore::open(Path::new(":memory:")).unwrap();

        for version in 1..=2u8 {
            let mut pli = state_envelope(version, b"pli", version as u64, 0);
            if let Some(envelope::Body::StaticGroup(payload)) = pli.body.as_mut() {
                payload.retain_state_history = true;
            }
            store.add(&pli, version as u64).unwrap();
        }
        store.add(&state_envelope(3, b"feature", 1, 0), 3).unwrap();
        store.add(&state_envelope(4, b"", 0, 0), 4).unwrap();

        let normal = store
            .fetch(FetchRequest {
                exclude_retained_state_history: true,
                limit: 100,
                max_bytes: 4096,
                ..FetchRequest::default()
            })
            .unwrap();
        assert_eq!(normal.items.len(), 2);
        assert_eq!(normal.message_count, 2);

        let route = store
            .fetch(FetchRequest {
                retained_state_only: true,
                limit: 100,
                max_bytes: 4096,
                ..FetchRequest::default()
            })
            .unwrap();
        assert_eq!(route.items.len(), 2);
        assert_eq!(route.message_count, 2);
    }

    #[test]
    fn current_state_fetch_respects_group_access_and_tombstones() {
        let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
        let feature = state_envelope(1, b"feature", 1, 0);
        store.add(&feature, 1).unwrap();
        let mut removed = state_envelope(2, b"feature", 2, 0);
        if let Some(envelope::Body::StaticGroup(payload)) = removed.body.as_mut() {
            payload.state_tombstone = true;
        }
        store.add(&removed, 2).unwrap();
        let mut other = state_envelope(3, b"other-group", 1, 0);
        other.group_id = vec![8; 16];
        store.add(&other, 3).unwrap();
        let access = SubscriptionAccess {
            groups: HashSet::from([vec![7; 16]]),
            ..Default::default()
        };
        let snapshot = store
            .fetch_authorized(
                FetchRequest {
                    current_state_only: true,
                    limit: 100,
                    max_bytes: 4096,
                    ..Default::default()
                },
                &access,
            )
            .unwrap();
        assert_eq!(snapshot.items.len(), 1);
        assert_eq!(
            snapshot.items[0].envelope.as_ref().unwrap().transport_uid,
            vec![2]
        );
    }

    #[test]
    fn snapshot_watermark_and_delta_cover_updates_during_paging() {
        let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
        for uid in 1..=3u8 {
            store
                .add(&state_envelope(uid, &[uid], 1, 0), uid as u64)
                .unwrap();
        }
        let first = store
            .fetch(FetchRequest {
                current_state_only: true,
                newest_first: true,
                limit: 1,
                max_bytes: 4096,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(first.high_watermark, 3);
        assert_eq!(first.items[0].cursor, 3);
        store.add(&state_envelope(4, &[2], 2, 0), 4).unwrap();
        let second = store
            .fetch(FetchRequest {
                current_state_only: true,
                newest_first: true,
                before_cursor: first.items[0].cursor,
                limit: 10,
                max_bytes: 4096,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(
            second
                .items
                .iter()
                .map(|item| item.cursor)
                .collect::<Vec<_>>(),
            vec![1]
        );
        let delta = store
            .fetch(FetchRequest {
                after_cursor: first.high_watermark,
                limit: 10,
                max_bytes: 4096,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(
            delta
                .items
                .iter()
                .map(|item| item.cursor)
                .collect::<Vec<_>>(),
            vec![4]
        );
    }

    #[test]
    fn expired_latest_pli_leaves_route_archive_intact() {
        let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
        let mut envelope = state_envelope(1, b"pli", 1, current_timestamp().saturating_sub(1));
        if let Some(envelope::Body::StaticGroup(payload)) = envelope.body.as_mut() {
            payload.retain_state_history = true;
        }
        store.add(&envelope, current_timestamp()).unwrap();
        let snapshot = store
            .fetch(FetchRequest {
                current_state_only: true,
                limit: 100,
                max_bytes: 4096,
                ..Default::default()
            })
            .unwrap();
        assert!(snapshot.items.is_empty());
        assert_eq!(all(&mut store).items.len(), 1);
    }
}
