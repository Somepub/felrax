use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum TakServerProtocol {
    #[default]
    Tcp,
    Ssl,
    Quic,
}

impl TakServerProtocol {
    pub const ALL: &'static [Self] = &[Self::Tcp, Self::Ssl, Self::Quic];

    pub const fn default_port(self) -> u16 {
        match self {
            Self::Tcp => 8087,
            Self::Ssl => 8089,
            Self::Quic => 8090,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Tcp => "TCP",
            Self::Ssl => "SSL/TLS",
            Self::Quic => "QUIC",
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TakServer {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    #[serde(default = "default_tak_api_port")]
    pub api_port: u16,
    #[serde(default)]
    pub protocol: TakServerProtocol,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "super::default_true")]
    pub send_to_tak: bool,
    #[serde(default = "super::default_true")]
    pub receive_from_tak: bool,
    #[serde(default = "super::default_true")]
    pub send_location_to_tak: bool,
    #[serde(default = "super::default_true")]
    pub tak_broadcast_chat_enabled: bool,
    #[serde(default)]
    pub certificate_package: Option<Vec<u8>>,
    #[serde(default)]
    pub certificate_package_name: Option<String>,
    #[serde(default)]
    pub verify_name: Option<String>,
    #[serde(default)]
    pub client_certificate_pem: Option<String>,
    #[serde(default)]
    pub client_private_key_pem: Option<String>,
    #[serde(default)]
    pub ca_certificate_pem: Option<String>,
    #[serde(default)]
    pub tak_callsign: Option<String>,
}

impl std::fmt::Debug for TakServer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TakServer")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("api_port", &self.api_port)
            .field("protocol", &self.protocol)
            .field("enabled", &self.enabled)
            .field("send_to_tak", &self.send_to_tak)
            .field("receive_from_tak", &self.receive_from_tak)
            .field("send_location_to_tak", &self.send_location_to_tak)
            .field(
                "tak_broadcast_chat_enabled",
                &self.tak_broadcast_chat_enabled,
            )
            .field("certificate_package_name", &self.certificate_package_name)
            .field(
                "has_legacy_certificate_package",
                &self.certificate_package.is_some(),
            )
            .field("verify_name", &self.verify_name)
            .field(
                "has_client_certificate",
                &self.client_certificate_pem.is_some(),
            )
            .field(
                "has_client_private_key",
                &self.client_private_key_pem.is_some(),
            )
            .field("has_ca_certificate", &self.ca_certificate_pem.is_some())
            .field("tak_callsign", &self.tak_callsign)
            .finish()
    }
}

fn default_tak_api_port() -> u16 {
    0
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TakServerGroup {
    pub name: String,
    pub inbound: bool,
    pub outbound: bool,
    pub active_inbound: bool,
    pub active_outbound: bool,
    pub active: bool,
    pub distinguished_name: Option<String>,
    pub created: Option<String>,
    pub group_type: Option<String>,
    pub bitpos: Option<i32>,
    pub description: Option<String>,
    pub members: Vec<TakServerContact>,
    pub members_checked: bool,
    pub members_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TakServerGroupStatus {
    pub checked: bool,
    pub groups: Vec<TakServerGroup>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TakServerConnectionState {
    #[default]
    Disabled,
    Connecting,
    Connected,
    Reconnecting,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct TakServerContact {
    pub uid: String,
    pub callsign: String,
    pub last_status: Option<String>,
    pub last_event_time: Option<String>,
    pub platform: Option<String>,
    pub version: Option<String>,
    pub device_type: Option<String>,
    pub groups: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TakServerMission {
    pub name: String,
    pub description: Option<String>,
    pub guid: Option<String>,
    pub last_edited: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TakServerMissionContent {
    pub name: String,
    pub hash: String,
    pub size: Option<u64>,
    pub mime_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TakServerStatus {
    pub connection: TakServerConnectionState,
    pub last_error: Option<String>,
    pub connected_at: Option<u64>,
    pub last_received_at: Option<u64>,
    pub last_sent_at: Option<u64>,
    pub pending_outbound: usize,
    pub dropped_outbound: u64,
    pub groups: TakServerGroupStatus,
    pub contacts_checked: bool,
    pub contacts: Vec<TakServerContact>,
    pub contacts_error: Option<String>,
    pub missions_checked: bool,
    pub missions: Vec<TakServerMission>,
    pub missions_error: Option<String>,
    pub mission_contents: std::collections::BTreeMap<String, Vec<TakServerMissionContent>>,
    pub package_directory: Option<String>,
}

impl TakServer {
    pub fn address(&self) -> String {
        if self.host.contains(':') && !self.host.starts_with('[') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FelraxServer {
    pub id: String,
    pub name: String,
    pub endpoint: String,
    #[serde(default)]
    pub enabled: bool,
}

impl std::fmt::Debug for FelraxServer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FelraxServer")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("endpoint", &self.endpoint)
            .field("enabled", &self.enabled)
            .finish()
    }
}

impl FelraxServer {
    pub fn connection_scope(&self, device_signing_public_key: &[u8]) -> String {
        let mut hasher = Sha256::new();
        hasher.update((self.id.len() as u64).to_be_bytes());
        hasher.update(self.id.as_bytes());
        let endpoint = self.normalized_endpoint();
        hasher.update((endpoint.len() as u64).to_be_bytes());
        hasher.update(endpoint.as_bytes());
        hasher.update((device_signing_public_key.len() as u64).to_be_bytes());
        hasher.update(device_signing_public_key);
        let digest = hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        format!("{}::connection-{digest}", self.id)
    }

    pub fn subscription_scope(&self, group_claims: &[String]) -> String {
        let mut hasher = Sha256::new();
        hasher.update((self.id.len() as u64).to_be_bytes());
        hasher.update(self.id.as_bytes());
        hasher.update((group_claims.len() as u64).to_be_bytes());
        for claim in group_claims {
            hasher.update((claim.len() as u64).to_be_bytes());
            hasher.update(claim.as_bytes());
        }
        let digest = hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        format!("{}::subscription-{digest}", self.id)
    }

    /// Scope the cursor to the relay, device and visible group state so newly visible history
    /// can be fetched even when it predates the old cursor.
    pub fn replay_checkpoint_scope(
        &self,
        group_ids: &[Vec<u8>],
        replay_group_state: &[u8],
        device_signing_public_key: &[u8],
    ) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.normalized_endpoint().as_bytes());
        hasher.update((group_ids.len() as u64).to_be_bytes());
        for group_id in group_ids {
            hasher.update((group_id.len() as u64).to_be_bytes());
            hasher.update(group_id);
        }
        hasher.update((replay_group_state.len() as u64).to_be_bytes());
        hasher.update(replay_group_state);
        hasher.update((device_signing_public_key.len() as u64).to_be_bytes());
        hasher.update(device_signing_public_key);
        let digest = hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        format!("{}::filter-{digest}", self.id)
    }

    pub const PUBLIC_ID: &'static str = "public-felrax";
    pub const PUBLIC_ENDPOINT: &'static str = "https://public.felrax.app";

    pub fn public_default() -> Self {
        Self {
            id: Self::PUBLIC_ID.to_owned(),
            name: "Public Felrax Server".to_owned(),
            endpoint: Self::PUBLIC_ENDPOINT.to_owned(),
            enabled: false,
        }
    }

    pub fn is_public_server(&self) -> bool {
        self.id == Self::PUBLIC_ID
            || self
                .normalized_endpoint()
                .eq_ignore_ascii_case(Self::PUBLIC_ENDPOINT)
    }

    pub fn normalized_endpoint(&self) -> String {
        let endpoint = self.endpoint.trim().trim_end_matches('/');
        if endpoint.starts_with("http://") || endpoint.starts_with("https://") {
            endpoint.to_owned()
        } else {
            format!("http://{endpoint}")
        }
    }

    pub fn websocket_endpoint(endpoint: &str) -> Option<String> {
        let endpoint = endpoint.trim();
        let mut url = if endpoint.contains("://") {
            url::Url::parse(endpoint).ok()?
        } else {
            url::Url::parse(&format!("http://{endpoint}")).ok()?
        };
        if url.host().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return None;
        }
        let scheme = match url.scheme() {
            "http" | "ws" => "ws",
            "https" | "wss" => "wss",
            _ => return None,
        };
        url.set_scheme(scheme).ok()?;
        let path = url.path().trim_end_matches('/');
        if !path.ends_with("/v1/ws") {
            let path = format!("{path}/v1/ws");
            url.set_path(&path);
        } else if path.len() != url.path().len() {
            let path = path.to_owned();
            url.set_path(&path);
        }
        Some(url.into())
    }
}
