//! Config handling in the Felrax server.

use anyhow::{Context, Result};
use std::{net::SocketAddr, path::PathBuf};

#[derive(Clone)]
pub struct ServerConfig {
    pub grpc_bind: SocketAddr,
    pub http_bind: SocketAddr,
    pub allowed_origins: Vec<String>,
    pub enforce_websocket_origin: bool,
    pub database: PathBuf,
    pub max_message_bytes: usize,
    pub subscriber_capacity: usize,
    pub max_subscriber_buffer_bytes: usize,
    pub max_total_subscriber_buffer_bytes: usize,
    pub max_connections: usize,
    pub max_messages_per_second: u32,
    pub max_ingress_bytes_per_second: u64,
    pub max_messages_per_connection_per_second: u32,
    pub max_bytes_per_connection_per_second: u64,
    pub max_database_bytes: u64,
    pub retention_days: u64,
    pub max_history_envelopes: u64,
    pub max_history_bytes: u64,
}

impl ServerConfig {
    pub fn from_env() -> Result<Self> {
        Ok(Self {
            grpc_bind: env("FELRAX_GRPC_BIND", "0.0.0.0:50051")
                .parse()
                .context("invalid FELRAX_GRPC_BIND")?,
            http_bind: env("FELRAX_HTTP_BIND", "0.0.0.0:8080")
                .parse()
                .context("invalid FELRAX_HTTP_BIND")?,
            allowed_origins: std::env::var("FELRAX_ALLOWED_ORIGINS")
                .unwrap_or_else(|_| "https://felrax.app".to_owned())
                .split(',')
                .map(str::trim)
                .filter(|origin| !origin.is_empty())
                .map(str::to_owned)
                .collect(),
            enforce_websocket_origin: parse("FELRAX_WS_ENFORCE_ORIGIN", true)?,
            database: PathBuf::from(env("FELRAX_DATABASE", "felrax-server.sqlite3")),
            max_message_bytes: parse("FELRAX_MAX_MESSAGE_BYTES", 4 * 1024 * 1024)?,
            subscriber_capacity: parse("FELRAX_SUBSCRIBER_CAPACITY", 256)?,
            max_subscriber_buffer_bytes: parse(
                "FELRAX_MAX_SUBSCRIBER_BUFFER_BYTES",
                8 * 1024 * 1024,
            )?,
            max_total_subscriber_buffer_bytes: parse(
                "FELRAX_MAX_TOTAL_SUBSCRIBER_BUFFER_BYTES",
                256 * 1024 * 1024,
            )?,
            max_connections: parse("FELRAX_MAX_CONNECTIONS", 256)?,
            max_messages_per_second: parse("FELRAX_MAX_MESSAGES_PER_SECOND", 5_000)?,
            max_ingress_bytes_per_second: parse(
                "FELRAX_MAX_INGRESS_BYTES_PER_SECOND",
                64 * 1024 * 1024,
            )?,
            max_messages_per_connection_per_second: parse(
                "FELRAX_MAX_MESSAGES_PER_CONNECTION_PER_SECOND",
                100,
            )?,
            max_bytes_per_connection_per_second: parse(
                "FELRAX_MAX_BYTES_PER_CONNECTION_PER_SECOND",
                16 * 1024 * 1024,
            )?,
            max_database_bytes: parse("FELRAX_MAX_DATABASE_BYTES", 4 * 1024 * 1024 * 1024)?,
            retention_days: parse("FELRAX_RETENTION_DAYS", 30)?,
            max_history_envelopes: parse("FELRAX_MAX_HISTORY_ENVELOPES", 1_000_000)?,
            max_history_bytes: parse("FELRAX_MAX_HISTORY_BYTES", 1_073_741_824)?,
        })
    }
}

fn env(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_owned())
}

fn parse<T>(key: &str, default: T) -> Result<T>
where
    T: std::str::FromStr + Copy,
    T::Err: std::fmt::Display,
{
    match std::env::var(key) {
        Ok(value) => value
            .parse()
            .map_err(|error| anyhow::anyhow!("invalid {key}: {error}")),
        Err(_) => Ok(default),
    }
}
