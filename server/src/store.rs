//! SQLite storage for relay history, replay cursors, and retained state.

use crate::subscriptions::SubscriptionAccess;
use felrax_network_engine::proto::{
    discovery::{DiscoveryPacket, discovery_packet},
    message::{Envelope, FetchPage, FetchRequest, StoredEnvelope, envelope},
};
use prost::Message as _;
use rusqlite::{
    Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior, params,
    params_from_iter, types::Value,
};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const HISTORY_CURSOR_EPOCH: &str = "1";
const STATE_INDEX_VERSION: &str = "1";
const STATE_REBUILD_BATCH: i64 = 1_000;

pub struct MessageStore {
    connection: Connection,
    store_id: String,
}

struct StateMetadata {
    group_id: Vec<u8>,
    sender: Vec<u8>,
    key: Vec<u8>,
    authenticated: bool,
    version: u64,
    expires_at: u64,
    tombstone: bool,
    retain_history: bool,
}

impl MessageStore {
    #[cfg(test)]
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        Self::open_with_limit(path, 4 * 1024 * 1024 * 1024)
    }

    pub fn open_with_limit(path: &Path, max_database_bytes: u64) -> anyhow::Result<Self> {
        if path != Path::new(":memory:")
            && let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let mut connection = Connection::open(path)?;
        let page_size: i64 = connection.query_row("PRAGMA page_size", [], |row| row.get(0))?;
        let max_pages = if max_database_bytes == 0 {
            i64::from(u32::MAX)
        } else {
            max_database_bytes
                .div_ceil(page_size.max(1) as u64)
                .clamp(1, u32::MAX as u64) as i64
        };
        connection.pragma_update(None, "max_page_count", max_pages)?;
        let current_pages: i64 = connection.query_row("PRAGMA page_count", [], |row| row.get(0))?;
        if current_pages > max_pages {
            log::warn!(
                "Felrax relay database is already above configured size limit pages={} limit_pages={}",
                current_pages,
                max_pages,
            );
        }
        connection.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; CREATE TABLE IF NOT EXISTS metadata (key TEXT PRIMARY KEY, value TEXT NOT NULL); CREATE TABLE IF NOT EXISTS envelopes (cursor INTEGER PRIMARY KEY AUTOINCREMENT, uid BLOB NOT NULL UNIQUE, received_at INTEGER NOT NULL, group_id BLOB NOT NULL DEFAULT X'', data BLOB NOT NULL, retained_state_history INTEGER NOT NULL DEFAULT 0, state_metadata_trusted INTEGER NOT NULL DEFAULT 0); CREATE INDEX IF NOT EXISTS envelopes_received_at ON envelopes(received_at); CREATE INDEX IF NOT EXISTS envelopes_retained_state_history ON envelopes(retained_state_history); ")?;
        Self::prepare_state_slots(&connection)?;
        connection.execute_batch("CREATE TABLE IF NOT EXISTS group_access (group_id BLOB PRIMARY KEY, token BLOB NOT NULL);")?;
        connection.execute_batch("CREATE TABLE IF NOT EXISTS discovery_routes (cursor INTEGER NOT NULL, group_id BLOB NOT NULL, PRIMARY KEY(cursor,group_id)); CREATE INDEX IF NOT EXISTS discovery_routes_group_cursor ON discovery_routes(group_id,cursor); CREATE TABLE IF NOT EXISTS discovery_targets (cursor INTEGER NOT NULL, signing_public_key BLOB NOT NULL, PRIMARY KEY(cursor,signing_public_key)); CREATE INDEX IF NOT EXISTS discovery_targets_key_cursor ON discovery_targets(signing_public_key,cursor);")?;
        connection.execute_batch("CREATE TRIGGER IF NOT EXISTS cleanup_discovery_routes AFTER DELETE ON envelopes BEGIN DELETE FROM discovery_routes WHERE cursor=OLD.cursor; DELETE FROM discovery_targets WHERE cursor=OLD.cursor; END;")?;
        let has_trusted_state_metadata = connection.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('envelopes') WHERE name='state_metadata_trusted'",
            [],
            |row| row.get::<_, i64>(0),
        )? > 0;
        if !has_trusted_state_metadata {
            connection.execute(
                "ALTER TABLE envelopes ADD COLUMN state_metadata_trusted INTEGER NOT NULL DEFAULT 0",
                [],
            )?;
        }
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
        let has_state_bearing = connection.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('envelopes') WHERE name='state_bearing'",
            [],
            |row| row.get::<_, i64>(0),
        )? > 0;
        if !has_state_bearing {
            connection.execute(
                "ALTER TABLE envelopes ADD COLUMN state_bearing INTEGER NOT NULL DEFAULT 0",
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
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let previous_store_id = transaction
            .query_row(
                "SELECT value FROM metadata WHERE key='store_id'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        let previous_cursor_epoch = transaction
            .query_row(
                "SELECT value FROM metadata WHERE key='history_cursor_epoch'",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        // A new epoch changes the store ID once so clients discard old cursors and replay.
        let store_id = match (previous_store_id, previous_cursor_epoch.as_deref()) {
            (Some(store_id), Some(HISTORY_CURSOR_EPOCH)) => store_id,
            _ => uuid::Uuid::new_v4().to_string(),
        };
        transaction.execute(
            "INSERT OR REPLACE INTO metadata(key,value) VALUES('store_id',?1)",
            [&store_id],
        )?;
        transaction.execute(
            "INSERT OR REPLACE INTO metadata(key,value) VALUES('history_cursor_epoch',?1)",
            [HISTORY_CURSOR_EPOCH],
        )?;
        transaction.commit()?;
        let mut store = Self {
            connection,
            store_id,
        };
        store.rebuild_group_ids()?;
        store.rebuild_state_slots()?;
        store.rebuild_discovery_routes()?;
        Ok(store)
    }

    fn prepare_state_slots(connection: &Connection) -> anyhow::Result<()> {
        let has_sender = connection.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('state_slots') WHERE name='sender'",
            [],
            |row| row.get::<_, i64>(0),
        )? > 0;
        if !has_sender {
            connection.execute_batch(
                "DROP TABLE IF EXISTS state_slots; DELETE FROM metadata WHERE key='state_index_version';",
            )?;
        }
        connection.execute_batch("CREATE TABLE IF NOT EXISTS state_slots (group_id BLOB NOT NULL, sender BLOB NOT NULL, state_key BLOB NOT NULL, cursor INTEGER NOT NULL UNIQUE, version INTEGER NOT NULL, expires_at INTEGER NOT NULL, tombstone INTEGER NOT NULL, retain_history INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(group_id,sender,state_key)); CREATE INDEX IF NOT EXISTS state_slots_expires_at ON state_slots(expires_at); CREATE INDEX IF NOT EXISTS state_slots_cursor ON state_slots(cursor);")?;
        Ok(())
    }

    pub fn add(&mut self, envelope: &Envelope, received_at: u64) -> anyhow::Result<bool> {
        let metadata = state_metadata(envelope);
        let transaction = self.connection.transaction()?;
        let previous = match metadata.as_ref() {
            Some(metadata) => slot_position(&transaction, metadata)?,
            None => None,
        };
        let stale = matches!(
            (metadata.as_ref(), previous),
            (Some(metadata), Some((_, version))) if version >= metadata.version
        );
        if stale
            && metadata
                .as_ref()
                .is_some_and(|metadata| metadata.authenticated && !metadata.retain_history)
        {
            return Ok(false);
        }
        let inserted = transaction.execute(
            "INSERT OR IGNORE INTO envelopes(uid,received_at,group_id,data,retained_state_history,state_metadata_trusted,state_bearing) VALUES(?1,?2,?3,?4,?5,1,?6)",
            params![
                &envelope.transport_uid,
                received_at as i64,
                &envelope.group_id,
                envelope.encode_to_vec(),
                i64::from(metadata.as_ref().is_some_and(|metadata| metadata.retain_history)),
                i64::from(metadata.is_some()),
            ],
        )? == 1;
        if !inserted {
            return Ok(false);
        }
        let cursor = transaction.last_insert_rowid();
        index_discovery_routes(&transaction, cursor, envelope)?;
        if let Some(metadata) = metadata.as_ref()
            && !stale
        {
            replace_slot(&transaction, cursor, metadata, previous)?;
        }
        transaction.commit()?;
        Ok(true)
    }

    pub fn fetch(&self, request: FetchRequest) -> anyhow::Result<FetchPage> {
        self.reader().fetch(request)
    }

    pub fn fetch_authorized(
        &self,
        request: FetchRequest,
        access: &SubscriptionAccess,
    ) -> anyhow::Result<FetchPage> {
        self.reader().fetch_authorized(request, access)
    }

    pub fn group_access(&self) -> anyhow::Result<Vec<(Vec<u8>, Vec<u8>)>> {
        let mut statement = self
            .connection
            .prepare("SELECT group_id,token FROM group_access")?;
        Ok(statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?)
    }

    pub fn register_group_access(&self, group_id: &[u8], token: &[u8]) -> anyhow::Result<Vec<u8>> {
        self.connection.execute(
            "INSERT OR IGNORE INTO group_access(group_id,token) VALUES(?1,?2)",
            params![group_id, token],
        )?;
        Ok(self.connection.query_row(
            "SELECT token FROM group_access WHERE group_id=?1",
            [group_id],
            |row| row.get(0),
        )?)
    }

    fn reader(&self) -> Reader<'_> {
        Reader {
            connection: &self.connection,
            store_id: &self.store_id,
        }
    }

    pub fn open_reader(&self) -> anyhow::Result<Option<StoreReader>> {
        let Some(path) = self.connection.path().filter(|path| !path.is_empty()) else {
            return Ok(None);
        };
        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        connection.busy_timeout(Duration::from_secs(5))?;
        Ok(Some(StoreReader {
            connection,
            store_id: self.store_id.clone(),
        }))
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
        let version = self
            .connection
            .query_row(
                "SELECT value FROM metadata WHERE key='state_index_version'",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        if version.as_deref() == Some(STATE_INDEX_VERSION) {
            return Ok(());
        }
        let started = Instant::now();
        let transaction = self.connection.transaction()?;
        transaction.execute("DELETE FROM state_slots", [])?;
        let mut after = 0_i64;
        let mut scanned = 0_u64;
        let mut indexed = 0_u64;
        loop {
            let batch = {
                let mut statement = transaction.prepare(
                    "SELECT cursor,data FROM envelopes WHERE cursor>?1 ORDER BY cursor LIMIT ?2",
                )?;
                statement
                    .query_map(params![after, STATE_REBUILD_BATCH], |row| {
                        Ok((row.get::<_, i64>(0)?, row.get::<_, Vec<u8>>(1)?))
                    })?
                    .collect::<Result<Vec<_>, _>>()?
            };
            if batch.is_empty() {
                break;
            }
            for (cursor, data) in batch {
                after = cursor;
                scanned += 1;
                let metadata = Envelope::decode(data.as_slice())
                    .ok()
                    .as_ref()
                    .and_then(state_metadata);
                transaction.execute(
                    "UPDATE envelopes SET retained_state_history=?1,state_metadata_trusted=1,state_bearing=?2 WHERE cursor=?3",
                    params![
                        i64::from(metadata.as_ref().is_some_and(|metadata| metadata.retain_history)),
                        i64::from(metadata.is_some()),
                        cursor
                    ],
                )?;
                let Some(metadata) = metadata else {
                    continue;
                };
                let previous = slot_position(&transaction, &metadata)?;
                if previous.is_some_and(|(_, version)| version >= metadata.version) {
                    if metadata.authenticated && !metadata.retain_history {
                        transaction.execute("DELETE FROM envelopes WHERE cursor=?1", [cursor])?;
                    }
                    continue;
                }
                replace_slot(&transaction, cursor, &metadata, previous)?;
                indexed += 1;
            }
        }
        transaction.execute(
            "INSERT OR REPLACE INTO metadata(key,value) VALUES('state_index_version',?1)",
            [STATE_INDEX_VERSION],
        )?;
        transaction.commit()?;
        log::info!(
            "State index rebuilt envelopes={} slot_updates={} elapsed_ms={}",
            scanned,
            indexed,
            started.elapsed().as_millis()
        );
        Ok(())
    }

    fn rebuild_discovery_routes(&mut self) -> anyhow::Result<()> {
        let version = self
            .connection
            .query_row(
                "SELECT value FROM metadata WHERE key='discovery_routes_version'",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        if version.as_deref() == Some("1") {
            return Ok(());
        }
        let transaction = self.connection.transaction()?;
        transaction.execute("DELETE FROM discovery_routes", [])?;
        transaction.execute("DELETE FROM discovery_targets", [])?;
        let mut after = 0_i64;
        loop {
            let batch = {
                let mut statement = transaction.prepare(
                    "SELECT cursor,data FROM envelopes WHERE cursor>?1 AND group_id=X'' ORDER BY cursor LIMIT 512",
                )?;
                statement
                    .query_map([after], |row| {
                        Ok((row.get::<_, i64>(0)?, row.get::<_, Vec<u8>>(1)?))
                    })?
                    .collect::<Result<Vec<_>, _>>()?
            };
            if batch.is_empty() {
                break;
            }
            for (cursor, data) in batch {
                after = cursor;
                if let Ok(envelope) = Envelope::decode(data.as_slice()) {
                    index_discovery_routes(&transaction, cursor, &envelope)?;
                }
            }
        }
        transaction.execute(
            "INSERT OR REPLACE INTO metadata(key,value) VALUES('discovery_routes_version','1')",
            [],
        )?;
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

fn index_discovery_routes(
    transaction: &Transaction<'_>,
    cursor: i64,
    envelope: &Envelope,
) -> anyhow::Result<()> {
    if !envelope.group_id.is_empty() {
        return Ok(());
    }
    let Some(envelope::Body::Discovery(payload)) = envelope.body.as_ref() else {
        return Ok(());
    };
    let Ok(packet) = DiscoveryPacket::decode(payload.packet.as_slice()) else {
        return Ok(());
    };
    let Some(body) = packet.body else {
        return Ok(());
    };
    let (group_ids, target_key, allow_global_route) = match body {
        discovery_packet::Body::Announcement(_) => (vec![Vec::new()], None, true),
        discovery_packet::Body::Presence(value) => (value.group_ids, None, true),
        discovery_packet::Body::Invite(_) => (Vec::new(), None, false),
        discovery_packet::Body::InviteDecision(value) => (vec![value.group_id], None, false),
        discovery_packet::Body::GroupEvent(value) => (vec![value.group_id], None, false),
        discovery_packet::Body::Sealed(value) => (
            vec![value.group_id],
            Some(value.target_signing_public_key),
            false,
        ),
    };
    for group_id in group_ids {
        if (allow_global_route || !group_id.is_empty()) && group_id.len() == 16 {
            transaction.execute(
                "INSERT OR IGNORE INTO discovery_routes(cursor,group_id) VALUES(?1,?2)",
                params![cursor, group_id],
            )?;
        }
    }
    if let Some(target_key) = target_key.filter(|key| key.len() == 32) {
        transaction.execute(
            "INSERT OR IGNORE INTO discovery_targets(cursor,signing_public_key) VALUES(?1,?2)",
            params![cursor, target_key],
        )?;
    }
    Ok(())
}

pub struct StoreReader {
    connection: Connection,
    store_id: String,
}

impl StoreReader {
    pub fn fetch(&self, request: FetchRequest) -> anyhow::Result<FetchPage> {
        self.reader().fetch(request)
    }

    pub fn fetch_authorized(
        &self,
        request: FetchRequest,
        access: &SubscriptionAccess,
    ) -> anyhow::Result<FetchPage> {
        self.reader().fetch_authorized(request, access)
    }

    fn reader(&self) -> Reader<'_> {
        Reader {
            connection: &self.connection,
            store_id: &self.store_id,
        }
    }
}

struct Reader<'a> {
    connection: &'a Connection,
    store_id: &'a str,
}

impl Reader<'_> {
    fn fetch(&self, request: FetchRequest) -> anyhow::Result<FetchPage> {
        if request.current_state_only {
            return self.fetch_state(request, None);
        }
        let limit = request.limit.clamp(1, 5000) as usize;
        let max_bytes = request.max_bytes.clamp(1, 4 * 1024 * 1024) as usize;
        let high_watermark = self.connection.query_row(
            "SELECT COALESCE((SELECT seq FROM sqlite_sequence WHERE name='envelopes'),0)",
            [],
            |row| row.get::<_, i64>(0),
        )? as u64;
        let message_count = if request.skip_message_count {
            0
        } else {
            self.message_count(&request)?
        };
        let before = if request.before_cursor == 0 {
            high_watermark.saturating_add(1)
        } else {
            request.before_cursor.min(high_watermark.saturating_add(1))
        };
        let order = if request.newest_first { "DESC" } else { "ASC" };
        let history_filter = history_filter_sql("", &request);
        let live_filter = expired_state_filter_sql("", current_timestamp());
        let sql = format!(
            "SELECT cursor,data FROM envelopes WHERE cursor>?1 AND cursor<?2{history_filter}{live_filter} ORDER BY cursor {order} LIMIT ?3"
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
            store_id: self.store_id.to_owned(),
            high_watermark,
            message_count,
            items,
            has_more,
            current_state_only: false,
        })
    }

    fn fetch_authorized(
        &self,
        request: FetchRequest,
        access: &SubscriptionAccess,
    ) -> anyhow::Result<FetchPage> {
        if request.current_state_only {
            return self.fetch_state(request, Some(access));
        }
        let started = Instant::now();
        let limit = request.limit.clamp(1, 5000) as usize;
        let max_bytes = request.max_bytes.clamp(1, 4 * 1024 * 1024) as usize;
        let high_watermark = self.connection.query_row(
            "SELECT COALESCE((SELECT seq FROM sqlite_sequence WHERE name='envelopes'),0)",
            [],
            |row| row.get::<_, i64>(0),
        )? as u64;
        let message_count = if request.skip_message_count {
            0
        } else {
            self.authorized_message_count(access, &request)?
        };
        let before = if request.before_cursor == 0 {
            high_watermark.saturating_add(1)
        } else {
            request.before_cursor.min(high_watermark.saturating_add(1))
        };
        let mut values = vec![
            Value::Integer(request.after_cursor.min(i64::MAX as u64) as i64),
            Value::Integer(before.min(i64::MAX as u64) as i64),
        ];
        let mut group_placeholders = Vec::new();
        for group_id in access.groups.iter().filter(|id| !id.is_empty()) {
            values.push(Value::Blob(group_id.clone()));
            group_placeholders.push(format!("?{}", values.len()));
        }
        let group_clause = if group_placeholders.is_empty() {
            "0=1".to_owned()
        } else {
            format!("e.group_id IN ({})", group_placeholders.join(","))
        };
        let route_group_clause = if group_placeholders.is_empty() {
            "r.group_id=X''".to_owned()
        } else {
            format!(
                "r.group_id=X'' OR r.group_id IN ({})",
                group_placeholders.join(",")
            )
        };
        let target_clause = if access.device_signing_public_key.len() == 32 {
            values.push(Value::Blob(access.device_signing_public_key.clone()));
            format!(
                " OR EXISTS (SELECT 1 FROM discovery_targets t WHERE t.cursor=e.cursor AND t.signing_public_key=?{})",
                values.len()
            )
        } else {
            String::new()
        };
        let order = if request.newest_first { "DESC" } else { "ASC" };
        let history_filter = history_filter_sql("e.", &request);
        let live_filter = expired_state_filter_sql("e.", current_timestamp());
        let sql = format!(
            "SELECT e.cursor,e.data FROM envelopes e WHERE e.cursor>?1 AND e.cursor<?2{history_filter}{live_filter} AND ({group_clause} OR EXISTS (SELECT 1 FROM discovery_routes r WHERE r.cursor=e.cursor AND ({route_group_clause})){target_clause}) ORDER BY e.cursor {order}"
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
            let Some(envelope) = access.filter_envelope(envelope) else {
                continue;
            };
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
            store_id: self.store_id.to_owned(),
            high_watermark,
            message_count,
            items,
            has_more,
            current_state_only: false,
        })
    }

    fn fetch_state(
        &self,
        request: FetchRequest,
        access: Option<&SubscriptionAccess>,
    ) -> anyhow::Result<FetchPage> {
        let started = Instant::now();
        let high_watermark = self.connection.query_row(
            "SELECT COALESCE((SELECT seq FROM sqlite_sequence WHERE name='envelopes'),0)",
            [],
            |row| row.get::<_, i64>(0),
        )? as u64;
        if !request.sender_scoped_state {
            return Ok(FetchPage {
                store_id: self.store_id.to_owned(),
                high_watermark,
                message_count: 0,
                items: Vec::new(),
                has_more: false,
                current_state_only: false,
            });
        }
        let before = if request.before_cursor == 0 {
            high_watermark.saturating_add(1)
        } else {
            request.before_cursor.min(high_watermark.saturating_add(1))
        };
        let order = if request.newest_first { "DESC" } else { "ASC" };
        let mut values = vec![
            Value::Integer(request.after_cursor.min(i64::MAX as u64) as i64),
            Value::Integer(before.min(i64::MAX as u64) as i64),
        ];
        let group_filter = if let Some(access) = access {
            values.push(Value::Blob(Vec::new()));
            let mut placeholders = vec!["?3".to_owned()];
            for group_id in access.groups.iter().filter(|id| !id.is_empty()) {
                values.push(Value::Blob(group_id.clone()));
                placeholders.push(format!("?{}", values.len()));
            }
            format!(" AND s.group_id IN ({})", placeholders.join(","))
        } else {
            String::new()
        };
        let history_filter = slot_filter_sql(&request);
        let now = current_timestamp().min(i64::MAX as u64);
        let sql = format!(
            "SELECT s.cursor,e.data FROM state_slots s INDEXED BY state_slots_cursor CROSS JOIN envelopes e ON e.cursor=s.cursor WHERE s.cursor>?1 AND s.cursor<?2 AND (s.expires_at=0 OR s.expires_at>{now}){group_filter}{history_filter} ORDER BY s.cursor {order}"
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
            let envelope = match access {
                Some(access) => match access.filter_envelope(envelope) {
                    Some(envelope) => envelope,
                    None => continue,
                },
                None => envelope,
            };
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
        let message_count = 0;
        let current_state_only = true;
        log::debug!(
            "current state fetch after={} before={} returned={} bytes={} has_more={} complete={} elapsed_ms={}",
            request.after_cursor,
            before,
            items.len(),
            bytes,
            has_more,
            current_state_only,
            started.elapsed().as_millis()
        );
        Ok(FetchPage {
            store_id: self.store_id.to_owned(),
            high_watermark,
            message_count,
            items,
            has_more,
            current_state_only,
        })
    }

    fn message_count(&self, request: &FetchRequest) -> anyhow::Result<u64> {
        let filter = history_filter_sql("", request);
        let live_filter = expired_state_filter_sql("", current_timestamp());
        Ok(self.connection.query_row(
            &format!("SELECT COUNT(*) FROM envelopes WHERE 1=1{filter}{live_filter}"),
            [],
            |row| row.get::<_, i64>(0),
        )? as u64)
    }

    fn authorized_message_count(
        &self,
        access: &SubscriptionAccess,
        request: &FetchRequest,
    ) -> anyhow::Result<u64> {
        let mut values = Vec::new();
        let mut group_placeholders = Vec::new();
        for group_id in access.groups.iter().filter(|id| !id.is_empty()) {
            values.push(Value::Blob(group_id.clone()));
            group_placeholders.push(format!("?{}", values.len()));
        }
        let group_clause = if group_placeholders.is_empty() {
            "0=1".to_owned()
        } else {
            format!("e.group_id IN ({})", group_placeholders.join(","))
        };
        let route_group_clause = if group_placeholders.is_empty() {
            "r.group_id=X''".to_owned()
        } else {
            format!(
                "r.group_id=X'' OR r.group_id IN ({})",
                group_placeholders.join(",")
            )
        };
        let target_clause = if access.device_signing_public_key.len() == 32 {
            values.push(Value::Blob(access.device_signing_public_key.clone()));
            format!(
                " OR EXISTS (SELECT 1 FROM discovery_targets t WHERE t.cursor=e.cursor AND t.signing_public_key=?{})",
                values.len()
            )
        } else {
            String::new()
        };
        let filter = history_filter_sql("e.", request);
        let live_filter = expired_state_filter_sql("e.", current_timestamp());
        let sql = format!(
            "SELECT COUNT(*) FROM envelopes e WHERE 1=1{filter}{live_filter} AND ({group_clause} OR EXISTS (SELECT 1 FROM discovery_routes r WHERE r.cursor=e.cursor AND ({route_group_clause})){target_clause})"
        );
        Ok(self
            .connection
            .query_row(&sql, params_from_iter(values), |row| row.get::<_, i64>(0))?
            as u64)
    }
}

fn expired_state_filter_sql(prefix: &str, now: u64) -> String {
    format!(
        " AND {prefix}cursor NOT IN (SELECT cursor FROM state_slots WHERE expires_at>0 AND expires_at<={} AND retain_history=0)",
        now.min(i64::MAX as u64)
    )
}

fn slot_position(
    transaction: &Transaction<'_>,
    metadata: &StateMetadata,
) -> anyhow::Result<Option<(i64, u64)>> {
    Ok(transaction
        .query_row(
            "SELECT cursor,version FROM state_slots WHERE group_id=?1 AND sender=?2 AND state_key=?3",
            params![&metadata.group_id, &metadata.sender, &metadata.key],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)? as u64)),
        )
        .optional()?)
}

fn replace_slot(
    transaction: &Transaction<'_>,
    cursor: i64,
    metadata: &StateMetadata,
    previous: Option<(i64, u64)>,
) -> anyhow::Result<()> {
    transaction.execute(
        "INSERT INTO state_slots(group_id,sender,state_key,cursor,version,expires_at,tombstone,retain_history) VALUES(?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(group_id,sender,state_key) DO UPDATE SET cursor=excluded.cursor,version=excluded.version,expires_at=excluded.expires_at,tombstone=excluded.tombstone,retain_history=excluded.retain_history",
        params![
            &metadata.group_id,
            &metadata.sender,
            &metadata.key,
            cursor,
            metadata.version.min(i64::MAX as u64) as i64,
            metadata.expires_at.min(i64::MAX as u64) as i64,
            i64::from(metadata.tombstone),
            i64::from(metadata.retain_history),
        ],
    )?;
    if let Some((previous_cursor, _)) = previous
        && metadata.authenticated
        && !metadata.retain_history
    {
        transaction.execute(
            "DELETE FROM envelopes WHERE cursor=?1 AND cursor<>?2",
            params![previous_cursor, cursor],
        )?;
    }
    Ok(())
}

fn state_metadata(envelope: &Envelope) -> Option<StateMetadata> {
    let metadata = match envelope.body.as_ref()? {
        envelope::Body::StaticGroup(payload)
            if !payload.state_key.is_empty() && payload.state_metadata_signed =>
        {
            StateMetadata {
                group_id: envelope.group_id.clone(),
                sender: payload.sender_device_id.clone(),
                key: payload.state_key.clone(),
                authenticated: true,
                version: payload.sequence,
                expires_at: payload.expires_at,
                tombstone: payload.state_tombstone,
                retain_history: payload.retain_state_history,
            }
        }
        envelope::Body::Transport(payload) if !payload.state_key.is_empty() => StateMetadata {
            group_id: envelope.group_id.clone(),
            sender: payload.sender_device_id.clone(),
            key: payload.state_key.clone(),
            authenticated: false,
            version: payload.sequence,
            expires_at: payload.expires_at,
            tombstone: payload.state_tombstone,
            retain_history: payload.retain_state_history,
        },
        _ => return None,
    };
    (metadata.version > 0).then_some(metadata)
}

fn history_filter_sql(prefix: &str, request: &FetchRequest) -> String {
    let mut filter = String::new();
    match (
        request.exclude_retained_state_history,
        request.retained_state_only,
    ) {
        (true, true) => filter.push_str(" AND 1=0"),
        (true, false) => filter.push_str(&format!(" AND {prefix}retained_state_history=0")),
        (false, true) => filter.push_str(&format!(" AND {prefix}retained_state_history=1")),
        (false, false) => {}
    }
    if request.exclude_state {
        filter.push_str(&format!(" AND {prefix}state_bearing=0"));
    }
    filter
}

fn slot_filter_sql(request: &FetchRequest) -> &'static str {
    match (
        request.exclude_retained_state_history,
        request.retained_state_only,
    ) {
        (true, true) => " AND 1=0",
        (true, false) => " AND s.retain_history=0",
        (false, true) => " AND s.retain_history=1",
        (false, false) => "",
    }
}

fn current_timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

#[cfg(test)]
mod tests {
    use super::{
        Connection, DiscoveryPacket, Envelope, FetchPage, FetchRequest, Instant, MessageStore,
        Path, current_timestamp, discovery_packet, envelope, fs,
    };
    use crate::subscriptions::SubscriptionAccess;
    use felrax_network_engine::proto::message::{StaticGroupPayload, Version};
    use prost::Message as _;
    use std::collections::HashSet;

    fn state_envelope(uid: u8, key: &[u8], version: u64, expires_at: u64) -> Envelope {
        Envelope {
            version: Version::Version1.into(),
            transport_uid: vec![uid],
            group_id: vec![7; 16],
            body: Some(envelope::Body::StaticGroup(StaticGroupPayload {
                sender_device_id: vec![1; 16],
                state_key: key.to_vec(),
                sequence: version,
                expires_at,
                state_metadata_signed: !key.is_empty(),
                ..StaticGroupPayload::default()
            })),
        }
    }

    fn state_envelope_from(
        sender: u8,
        uid: u8,
        key: &[u8],
        version: u64,
        tombstone: bool,
    ) -> Envelope {
        let mut envelope = state_envelope(uid, key, version, 0);
        if let Some(envelope::Body::StaticGroup(payload)) = envelope.body.as_mut() {
            payload.sender_device_id = vec![sender; 16];
            payload.state_tombstone = tombstone;
        }
        envelope
    }

    fn snapshot(store: &mut MessageStore) -> FetchPage {
        store
            .fetch(FetchRequest {
                current_state_only: true,
                sender_scoped_state: true,
                limit: 100,
                max_bytes: 1024 * 1024,
                ..FetchRequest::default()
            })
            .unwrap()
    }

    fn uids(page: &FetchPage) -> Vec<Vec<u8>> {
        page.items
            .iter()
            .map(|item| item.envelope.as_ref().unwrap().transport_uid.clone())
            .collect()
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
    fn cursor_identity_resets_existing_client_once_and_survives_restart() {
        let path = std::env::temp_dir().join(format!(
            "felrax-cursor-epoch-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let mut old_store = MessageStore::open(&path).unwrap();
        assert!(
            old_store
                .add(&state_envelope(1, b"feature", 1, 0), 1)
                .unwrap()
        );
        drop(old_store);

        let connection = Connection::open(&path).unwrap();
        connection
            .execute(
                "UPDATE metadata SET value='existing-store' WHERE key='store_id'",
                [],
            )
            .unwrap();
        connection
            .execute("DELETE FROM metadata WHERE key='history_cursor_epoch'", [])
            .unwrap();
        drop(connection);

        let upgraded_store = MessageStore::open(&path).unwrap();
        let upgraded_page = upgraded_store.fetch(FetchRequest::default()).unwrap();
        let first_id = upgraded_page.store_id;
        assert_eq!(upgraded_page.items.len(), 1);
        drop(upgraded_store);

        let reopened_id = MessageStore::open(&path)
            .unwrap()
            .fetch(FetchRequest::default())
            .unwrap()
            .store_id;

        assert_ne!(first_id, "existing-store");
        assert_eq!(reopened_id, first_id);
        let _ = fs::remove_file(path);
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
    fn a_page_can_skip_the_history_count() {
        let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
        store.add(&state_envelope(1, b"", 0, 0), 1).unwrap();

        let page = store
            .fetch(FetchRequest {
                skip_message_count: true,
                limit: 100,
                max_bytes: 4096,
                ..FetchRequest::default()
            })
            .unwrap();
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.message_count, 0);
    }

    #[test]
    fn a_read_connection_sees_what_the_writer_stored() {
        let directory =
            std::env::temp_dir().join(format!("felrax-reader-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&directory).unwrap();
        let mut store = MessageStore::open(&directory.join("messages.sqlite3")).unwrap();
        let reader = store.open_reader().unwrap().unwrap();
        store.add(&state_envelope(1, b"", 0, 0), 1).unwrap();
        store.add(&state_envelope(2, b"feature", 1, 0), 2).unwrap();

        let page = reader
            .fetch(FetchRequest {
                limit: 100,
                max_bytes: 4096,
                ..FetchRequest::default()
            })
            .unwrap();
        assert_eq!(uids(&page), vec![vec![1], vec![2]]);
        drop(reader);
        drop(store);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn an_in_memory_store_has_no_separate_read_connection() {
        let store = MessageStore::open(Path::new(":memory:")).unwrap();
        assert!(store.open_reader().unwrap().is_none());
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
        let started = Instant::now();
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
        use felrax_network_engine::proto::discovery::SealedDiscovery;
        use felrax_network_engine::proto::message::DiscoveryPayload;
        let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
        for target in [1u8, 2, 3] {
            let packet = DiscoveryPacket {
                body: Some(discovery_packet::Body::Sealed(SealedDiscovery {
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
    }

    #[test]
    fn a_readable_invite_is_never_served() {
        use felrax_network_engine::proto::discovery::GroupInvite;
        use felrax_network_engine::proto::message::DiscoveryPayload;
        let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
        let packet = DiscoveryPacket {
            body: Some(discovery_packet::Body::Invite(GroupInvite {
                group_id: vec![7; 16],
                target_signing_public_key: vec![2; 32],
                ..Default::default()
            })),
            ..Default::default()
        };
        store
            .add(
                &Envelope {
                    transport_uid: vec![1],
                    body: Some(envelope::Body::Discovery(DiscoveryPayload {
                        packet: packet.encode_to_vec(),
                    })),
                    ..Default::default()
                },
                1,
            )
            .unwrap();
        let access = SubscriptionAccess {
            groups: HashSet::from([vec![7; 16]]),
            device_signing_public_key: vec![2; 32],
        };
        let page = store
            .fetch_authorized(
                FetchRequest {
                    limit: 10,
                    max_bytes: 4096,
                    ..Default::default()
                },
                &access,
            )
            .unwrap();
        assert!(page.items.is_empty());
    }

    #[test]
    fn a_group_sealed_packet_reaches_only_that_groups_subscribers() {
        use felrax_network_engine::proto::discovery::SealedDiscovery;
        use felrax_network_engine::proto::message::DiscoveryPayload;
        let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
        let packet = DiscoveryPacket {
            version: 1,
            body: Some(discovery_packet::Body::Sealed(SealedDiscovery {
                group_id: vec![7; 16],
                nonce: vec![1; 12],
                ciphertext: vec![1; 32],
                packet_id: vec![3; 16],
                ..Default::default()
            })),
        };
        store
            .add(
                &Envelope {
                    transport_uid: vec![1],
                    body: Some(envelope::Body::Discovery(DiscoveryPayload {
                        packet: packet.encode_to_vec(),
                    })),
                    ..Default::default()
                },
                1,
            )
            .unwrap();
        let fetch = |store: &MessageStore, group: u8| {
            store
                .fetch_authorized(
                    FetchRequest {
                        limit: 10,
                        max_bytes: 4096,
                        ..Default::default()
                    },
                    &SubscriptionAccess {
                        groups: HashSet::from([vec![group; 16]]),
                        device_signing_public_key: vec![2; 32],
                    },
                )
                .unwrap()
                .items
                .len()
        };
        assert_eq!(fetch(&store, 7), 1);
        assert_eq!(fetch(&store, 8), 0);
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
                sender_scoped_state: true,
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
        assert_eq!(snapshot.message_count, 0);
    }

    #[test]
    fn a_sender_cannot_replace_another_senders_state() {
        let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
        store
            .add(&state_envelope_from(1, 1, b"feature", 5, false), 1)
            .unwrap();
        store
            .add(&state_envelope_from(2, 2, b"feature", u64::MAX, false), 2)
            .unwrap();
        store
            .add(&state_envelope_from(1, 3, b"feature", 6, false), 3)
            .unwrap();

        assert_eq!(uids(&snapshot(&mut store)), vec![vec![2], vec![3]]);
        assert_eq!(uids(&all(&mut store)), vec![vec![2], vec![3]]);
    }

    #[test]
    fn another_senders_tombstone_is_kept_beside_the_state_it_removes() {
        let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
        store
            .add(&state_envelope_from(1, 1, b"feature", 5, false), 1)
            .unwrap();
        store
            .add(&state_envelope_from(2, 2, b"feature", 1, true), 2)
            .unwrap();

        assert_eq!(uids(&snapshot(&mut store)), vec![vec![1], vec![2]]);
    }

    #[test]
    fn a_stale_update_from_the_same_sender_is_not_stored() {
        let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
        assert!(
            store
                .add(&state_envelope_from(1, 1, b"feature", 5, false), 1)
                .unwrap()
        );
        assert!(
            !store
                .add(&state_envelope_from(1, 2, b"feature", 4, false), 2)
                .unwrap()
        );
        assert_eq!(uids(&snapshot(&mut store)), vec![vec![1]]);
    }

    #[test]
    fn unsigned_state_metadata_is_stored_as_plain_history() {
        let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
        let mut envelope = state_envelope(1, b"feature", 1, 0);
        if let Some(envelope::Body::StaticGroup(payload)) = envelope.body.as_mut() {
            payload.state_metadata_signed = false;
        }
        store.add(&envelope, 1).unwrap();

        assert!(snapshot(&mut store).items.is_empty());
        assert_eq!(all(&mut store).items.len(), 1);
    }

    #[test]
    fn a_client_that_does_not_ask_for_sender_scoped_state_gets_no_snapshot() {
        let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
        store.add(&state_envelope(1, b"feature", 1, 0), 1).unwrap();

        let page = store
            .fetch(FetchRequest {
                current_state_only: true,
                limit: 100,
                max_bytes: 4096,
                ..FetchRequest::default()
            })
            .unwrap();
        assert!(!page.current_state_only);
        assert!(page.items.is_empty());
    }

    #[test]
    fn a_snapshot_is_complete_when_a_group_only_has_plain_history() {
        let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
        store.add(&state_envelope(1, b"", 0, 0), 1).unwrap();

        let page = snapshot(&mut store);
        assert!(page.current_state_only);
        assert!(page.items.is_empty());
    }

    #[test]
    fn excluding_state_leaves_only_plain_history() {
        let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
        let mut pli = state_envelope(1, b"pli", 1, 0);
        if let Some(envelope::Body::StaticGroup(payload)) = pli.body.as_mut() {
            payload.retain_state_history = true;
        }
        store.add(&pli, 1).unwrap();
        store.add(&state_envelope(2, b"feature", 1, 0), 2).unwrap();
        store.add(&state_envelope(3, b"", 0, 0), 3).unwrap();

        let plain = store
            .fetch(FetchRequest {
                exclude_state: true,
                limit: 100,
                max_bytes: 4096,
                ..FetchRequest::default()
            })
            .unwrap();
        assert_eq!(uids(&plain), vec![vec![3]]);
        assert_eq!(plain.message_count, 1);
    }

    #[test]
    fn envelopes_stored_before_the_state_index_are_indexed_on_open() {
        let directory =
            std::env::temp_dir().join(format!("felrax-state-index-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("messages.sqlite3");
        {
            let mut store = MessageStore::open(&path).unwrap();
            store
                .add(&state_envelope_from(1, 1, b"feature", 1, false), 1)
                .unwrap();
            store
                .add(&state_envelope_from(1, 2, b"feature", 2, false), 2)
                .unwrap();
            store.add(&state_envelope(3, b"", 0, 0), 3).unwrap();
            store
                .connection
                .execute_batch(
                    "DELETE FROM state_slots; UPDATE envelopes SET state_metadata_trusted=0,state_bearing=0; DELETE FROM metadata WHERE key='state_index_version';",
                )
                .unwrap();
        }
        let mut store = MessageStore::open(&path).unwrap();

        assert_eq!(uids(&snapshot(&mut store)), vec![vec![2]]);
        let plain = store
            .fetch(FetchRequest {
                exclude_state: true,
                limit: 100,
                max_bytes: 4096,
                ..FetchRequest::default()
            })
            .unwrap();
        assert_eq!(uids(&plain), vec![vec![3]]);
        drop(store);
        fs::remove_dir_all(directory).unwrap();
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
                    sender_scoped_state: true,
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
                sender_scoped_state: true,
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
                sender_scoped_state: true,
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
                sender_scoped_state: true,
                limit: 100,
                max_bytes: 4096,
                ..Default::default()
            })
            .unwrap();
        assert!(snapshot.items.is_empty());
        assert_eq!(all(&mut store).items.len(), 1);
    }
}
