use anyhow::{Context, Result};
use std::{net::SocketAddr, path::PathBuf};

#[derive(Clone)]
pub struct ServerConfig {
    pub grpc_bind: SocketAddr,
    pub http_bind: SocketAddr,
    pub database: PathBuf,
    pub access_token: String,
    pub max_message_bytes: usize,
    pub subscriber_capacity: usize,
    pub max_connections: usize,
    pub max_messages_per_second: u32,
    pub max_messages_per_connection_per_second: u32,
    pub retention_days: u64,
    pub max_history_envelopes: u64,
    pub max_history_bytes: u64,
    pub require_subscriptions: bool,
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
            database: PathBuf::from(env("FELRAX_DATABASE", "felrax-server.sqlite3")),
            access_token: std::env::var("FELRAX_ACCESS_TOKEN").unwrap_or_default(),
            max_message_bytes: parse("FELRAX_MAX_MESSAGE_BYTES", 4 * 1024 * 1024)?,
            subscriber_capacity: parse("FELRAX_SUBSCRIBER_CAPACITY", 2048)?,
            max_connections: parse("FELRAX_MAX_CONNECTIONS", 256)?,
            max_messages_per_second: parse("FELRAX_MAX_MESSAGES_PER_SECOND", 5_000)?,
            max_messages_per_connection_per_second: parse(
                "FELRAX_MAX_MESSAGES_PER_CONNECTION_PER_SECOND",
                100,
            )?,
            retention_days: parse("FELRAX_RETENTION_DAYS", 30)?,
            max_history_envelopes: parse("FELRAX_MAX_HISTORY_ENVELOPES", 1_000_000)?,
            max_history_bytes: parse("FELRAX_MAX_HISTORY_BYTES", 1_073_741_824)?,
            require_subscriptions: parse_bool("FELRAX_REQUIRE_SUBSCRIPTIONS", false)?,
        })
    }
}

fn parse_bool(key: &str, default: bool) -> Result<bool> {
    match std::env::var(key) {
        Ok(value) => match value.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => Ok(true),
            "0" | "false" | "no" | "off" => Ok(false),
            _ => Err(anyhow::anyhow!("invalid {key}: expected true or false")),
        },
        Err(_) => Ok(default),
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
