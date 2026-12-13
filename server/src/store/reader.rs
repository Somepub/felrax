use crate::subscriptions::SubscriptionAccess;
use felrax_network_engine::proto::message::{Envelope, FetchPage, FetchRequest, StoredEnvelope};
use prost::Message as _;
use rusqlite::{Connection, params, params_from_iter, types::Value};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub struct StoreReader {
    pub(super) connection: Connection,
    pub(super) store_id: String,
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

pub(super) struct Reader<'a> {
    pub(super) connection: &'a Connection,
    pub(super) store_id: &'a str,
}

impl Reader<'_> {
    pub(super) fn fetch(&self, request: FetchRequest) -> anyhow::Result<FetchPage> {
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

    pub(super) fn fetch_authorized(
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

pub(super) fn current_timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}
