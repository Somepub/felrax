//! SQLite storage for relay history, replay cursors, and retained state.

mod reader;
#[cfg(test)]
mod tests;

use reader::Reader;
pub use reader::StoreReader;

use crate::subscriptions::SubscriptionAccess;
use felrax_network_engine::proto::{
    discovery::{DiscoveryPacket, discovery_packet},
    message::{Envelope, FetchPage, FetchRequest, envelope},
};
use prost::Message as _;
use rusqlite::{
    Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior, params,
};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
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
