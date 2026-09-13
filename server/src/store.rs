use felrax_network_engine::proto::message::{Envelope, FetchPage, FetchRequest, StoredEnvelope};
use prost::Message as _;
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;

pub struct MessageStore {
    connection: Connection,
    store_id: String,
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
        connection.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; CREATE TABLE IF NOT EXISTS metadata (key TEXT PRIMARY KEY, value TEXT NOT NULL); CREATE TABLE IF NOT EXISTS envelopes (cursor INTEGER PRIMARY KEY AUTOINCREMENT, uid BLOB NOT NULL UNIQUE, received_at INTEGER NOT NULL, data BLOB NOT NULL); CREATE INDEX IF NOT EXISTS envelopes_received_at ON envelopes(received_at);")?;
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
        Ok(Self {
            connection,
            store_id,
        })
    }

    pub fn add(&mut self, envelope: &Envelope, received_at: u64) -> anyhow::Result<bool> {
        Ok(self.connection.execute(
            "INSERT OR IGNORE INTO envelopes(uid,received_at,data) VALUES(?1,?2,?3)",
            params![
                &envelope.transport_uid,
                received_at as i64,
                envelope.encode_to_vec()
            ],
        )? == 1)
    }

    pub fn fetch(&self, request: FetchRequest) -> anyhow::Result<FetchPage> {
        let limit = request.limit.clamp(1, 5000) as usize;
        let max_bytes = request.max_bytes.clamp(1, 4 * 1024 * 1024) as usize;
        let high_watermark = self.connection.query_row(
            "SELECT COALESCE(MAX(cursor),0) FROM envelopes",
            [],
            |row| row.get::<_, i64>(0),
        )? as u64;
        let message_count = self.connection.query_row(
            "SELECT COUNT(*) FROM envelopes",
            [],
            |row| row.get::<_, i64>(0),
        )? as u64;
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

    pub fn compact(
        &mut self,
        retention_days: u64,
        max_history_envelopes: u64,
        max_history_bytes: u64,
        now: u64,
    ) -> anyhow::Result<usize> {
        let mut removed = 0;
        let cutoff = now.saturating_sub(retention_days.saturating_mul(86400));
        if retention_days > 0 {
            removed += self.connection.execute(
                "DELETE FROM envelopes WHERE received_at<?1",
                [cutoff as i64],
            )?;
        }
        if max_history_envelopes > 0 {
            removed += self.connection.execute(
                "DELETE FROM envelopes WHERE cursor IN (SELECT cursor FROM (SELECT cursor, ROW_NUMBER() OVER (ORDER BY cursor DESC) AS row_number FROM envelopes) WHERE row_number > ?1)",
                [max_history_envelopes.min(i64::MAX as u64) as i64],
            )?;
        }
        if max_history_bytes > 0 {
            removed += self.connection.execute(
                "DELETE FROM envelopes WHERE cursor IN (SELECT cursor FROM (SELECT cursor, SUM(length(data)) OVER (ORDER BY cursor DESC) AS retained_bytes FROM envelopes) WHERE retained_bytes > ?1)",
                [max_history_bytes.min(i64::MAX as u64) as i64],
            )?;
        }
        Ok(removed)
    }
}
