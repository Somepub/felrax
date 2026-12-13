mod cases;
mod config;

use anyhow::{Context, Result, anyhow, bail, ensure};
use cases::{api_base, api_client};
use clap::Parser;
use felrax_core::{
    dispatcher::Dispatcher,
    map::MapObjectPayload,
    network::protocol_worker::GroupMessageWorker,
    profile::{ProfileStoreHandle, TakServerConnectionState},
    tak::{TakOutboundMessage, TakServerManager},
};
use rustak::{create_cot_atom_message, create_cot_point, create_cot_root_fields, create_cot_track};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    net::{SocketAddr, ToSocketAddrs},
    path::{Path, PathBuf},
    process::ExitCode,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::time::sleep;
use xmltree::{EmitterConfig, XMLNode};

#[derive(Debug, Parser)]
#[command(about = "Exercise real Felrax TAK connectors against an mTLS TAK Server")]
struct Args {
    /// TOML scenario and certificate paths.
    #[arg(short, long)]
    config: PathBuf,

    /// Maximum time to wait for connections and expected CoT events.
    #[arg(long, default_value_t = 20)]
    timeout_seconds: u64,

    /// Keep generated Felrax profile data for debugging.
    #[arg(long)]
    keep_data: bool,
}

#[derive(Debug, Deserialize)]
struct Config {
    server: ServerConfig,
    devices: Vec<DeviceConfig>,
    sources: Vec<SourceConfig>,
    #[serde(default = "default_settle_seconds")]
    settle_seconds: u64,
}

#[derive(Debug, Deserialize)]
struct ServerConfig {
    host: String,
    cot_port: u16,
    api_port: u16,
    tls_server_name: String,
    ca_certificate_pem: PathBuf,
}

#[derive(Debug, Deserialize)]
struct DeviceConfig {
    name: String,
    client_certificate_pem: PathBuf,
    client_private_key_pem: PathBuf,
    inbound_groups: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct SourceConfig {
    name: String,
    group: String,
    client_certificate_pem: PathBuf,
    client_private_key_pem: PathBuf,
}

struct FelraxDevice {
    name: String,
    inbound_groups: BTreeSet<String>,
    profile_store: ProfileStoreHandle,
    _group_worker: GroupMessageWorker,
    dispatcher: Dispatcher,
    map: galileo::Map,
    manager: TakServerManager,
    server_id: String,
}

#[tokio::main]
async fn main() -> ExitCode {
    match run(Args::parse()).await {
        Ok(check_count) => {
            eprintln!("\nRESULT: PASS ({check_count}/{check_count} checks)");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("\nRESULT: FAIL\n{error:#}");
            ExitCode::FAILURE
        }
    }
}

async fn run(args: Args) -> Result<usize> {
    ensure!(
        args.timeout_seconds > 0,
        "timeout must be greater than zero"
    );
    let config_path = fs::canonicalize(&args.config)
        .with_context(|| format!("open config {}", args.config.display()))?;
    let config_dir = config_path
        .parent()
        .context("config has no parent directory")?;
    let config: Config = toml::from_str(
        &fs::read_to_string(&config_path)
            .with_context(|| format!("read config {}", config_path.display()))?,
    )
    .with_context(|| format!("parse config {}", config_path.display()))?;
    config::validate_config(&config, config_dir)?;

    let check_count = config.sources.len() + 2;
    eprintln!("TAK Server integration test");
    eprintln!(
        "  Server: {}:{} (TLS name {})",
        config.server.host, config.server.cot_port, config.server.tls_server_name
    );
    eprintln!(
        "  Clients: {} Felrax device(s), {} RusTAK source(s)",
        config.devices.len(),
        config.sources.len()
    );

    let scratch = tempfile::Builder::new()
        .prefix("felrax-tak-it-")
        .tempdir()
        .context("create temporary Felrax profiles")?;
    let mut devices = config
        .devices
        .iter()
        .enumerate()
        .map(|(index, device)| {
            config::create_device(device, index, &config, config_dir, scratch.path())
        })
        .collect::<Result<Vec<_>>>()?;

    wait_for_devices(&mut devices, Duration::from_secs(args.timeout_seconds)).await?;
    announce_felrax_devices(
        &mut devices,
        &config,
        Duration::from_secs(args.timeout_seconds),
    )
    .await?;
    activate_device_groups(&mut devices).await?;
    eprintln!(
        "[1/{check_count}] PASS: {} Felrax clients connected; group API ready",
        devices.len()
    );
    for source in &config.sources {
        activate_source_group(source, &config.server, config_dir).await?;
    }

    for (index, source) in config.sources.iter().enumerate() {
        let expected = devices
            .iter()
            .filter(|device| device.inbound_groups.contains(&source.group))
            .map(|device| device.name.clone())
            .collect::<BTreeSet<_>>();
        let delivered = cases::run_rustak_ingress_case(
            source,
            &expected,
            &mut devices,
            &config,
            config_dir,
            Duration::from_secs(args.timeout_seconds),
            Duration::from_secs(config.settle_seconds),
        )
        .await?;
        eprintln!(
            "[{}/{}] PASS: RusTAK -> Felrax | group={} | expected={} | received={}",
            index + 2,
            check_count,
            source.group,
            format_names(&expected),
            format_names(&delivered)
        );
    }

    let delivered = cases::run_felrax_egress_case(
        &mut devices,
        &config,
        Duration::from_secs(args.timeout_seconds),
        Duration::from_secs(config.settle_seconds),
    )
    .await?;
    let shared_group = config
        .sources
        .iter()
        .find(|source| {
            devices
                .iter()
                .filter(|device| device.inbound_groups.contains(&source.group))
                .count()
                >= 2
        })
        .map(|source| source.group.as_str())
        .context("shared group disappeared after egress check")?;
    eprintln!(
        "[{check_count}/{check_count}] PASS: Felrax -> TAK Server -> Felrax | group={shared_group} | received={}",
        format_names(&delivered)
    );

    for device in &mut devices {
        device.manager.stop();
    }
    if args.keep_data {
        let keep_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("private")
            .join("last-run");
        if keep_path.exists() {
            fs::remove_dir_all(&keep_path)
                .with_context(|| format!("clear old profile data {}", keep_path.display()))?;
        }
        fs::create_dir_all(&keep_path)?;
        // ProfileStore owns its data directory under scratch; retain a copy only on request.
        for (index, device) in devices.iter().enumerate() {
            if let Some(source) = device.profile_store.data_dir() {
                let destination = keep_path.join(format!("{}-{index}", slug(&device.name)));
                copy_tree(&source, &destination)?;
            }
        }
        eprintln!("Kept temporary profile data under {}", keep_path.display());
    }
    Ok(check_count)
}

fn format_names(names: &BTreeSet<String>) -> String {
    if names.is_empty() {
        "none".to_owned()
    } else {
        names.iter().cloned().collect::<Vec<_>>().join(", ")
    }
}

fn default_settle_seconds() -> u64 {
    3
}

async fn wait_for_devices(devices: &mut [FelraxDevice], timeout: Duration) -> Result<()> {
    let deadline = Instant::now() + timeout;
    loop {
        let mut all_ready = true;
        for device in devices.iter_mut() {
            device.pump()?;
            let status = device.manager.status(&device.server_id);
            match status {
                Some(status)
                    if status.connection == TakServerConnectionState::Connected
                        && status.groups.checked =>
                {
                    if let Some(error) = &status.groups.error {
                        bail!("TAK Server groups API failed for {}: {error}", device.name);
                    }
                }
                Some(status) if Instant::now() >= deadline => {
                    bail!(
                        "Felrax device {} did not connect; state={:?}, error={:?}, group_error={:?}",
                        device.name,
                        status.connection,
                        status.last_error,
                        status.groups.error
                    );
                }
                _ => all_ready = false,
            }
        }
        if all_ready {
            return Ok(());
        }
        if Instant::now() >= deadline {
            bail!("timed out waiting for all Felrax devices to connect to TAK Server");
        }
        sleep(Duration::from_millis(25)).await;
    }
}

async fn activate_device_groups(devices: &mut [FelraxDevice]) -> Result<()> {
    for device in devices.iter_mut() {
        let status = device
            .manager
            .status(&device.server_id)
            .context("missing TAK Server status")?;
        let mut groups = status.groups.groups;
        for desired in &device.inbound_groups {
            let group_index = groups.iter().position(|group| group.name == *desired);
            ensure!(
                group_index.is_some(),
                "Felrax device {} certificate is not assigned server group {:?}; visible groups: {:?}",
                device.name,
                desired,
                groups
                    .iter()
                    .map(|group| (&group.name, group.inbound, group.outbound))
                    .collect::<Vec<_>>()
            );
            // TAK's groups/all reports this certificate's ACL memberships as
            // OUT entries. IN is a per-connection subscription that the client
            // must request for each assigned group.
            groups[group_index.expect("checked above")].inbound = true;
        }
        for group in &mut groups {
            group.active_inbound = group.inbound && device.inbound_groups.contains(&group.name);
            group.active_outbound = group.outbound && device.inbound_groups.contains(&group.name);
            group.active = group.active_inbound || group.active_outbound;
        }
        ensure!(
            device.manager.set_groups(&device.server_id, groups),
            "could not queue group subscription update for {}",
            device.name
        );
    }
    // `/groups/all` reports the certificate ACL as OUT. Request IN for every
    // assigned group, then allow the manager's API worker to apply it.
    sleep(Duration::from_secs(1)).await;
    for device in devices.iter() {
        if let Some(error) = device
            .manager
            .status(&device.server_id)
            .and_then(|status| status.groups.error)
        {
            bail!(
                "TAK Server group update failed for {}: {error}",
                device.name
            );
        }
    }
    Ok(())
}

async fn announce_felrax_devices(
    devices: &mut [FelraxDevice],
    config: &Config,
    timeout: Duration,
) -> Result<()> {
    let shared_group = config
        .sources
        .iter()
        .map(|source| source.group.as_str())
        .find(|group| {
            devices
                .iter()
                .filter(|device| device.inbound_groups.contains(*group))
                .count()
                >= 2
        })
        .context("no common TAK Server group for Felrax presence announcements")?;
    for device in devices.iter() {
        let group = if device.inbound_groups.contains(shared_group) {
            shared_group
        } else {
            device
                .inbound_groups
                .iter()
                .next()
                .map(String::as_str)
                .context("Felrax device has no group for its presence marker")?
        };
        let uid = format!("felrax-presence-{}", slug(&device.name));
        let cot = build_group_marker(&uid, &device.name, group)?;
        device
            .manager
            .outbound_sender()
            .send(TakOutboundMessage {
                cot,
                server_ids: Some(vec![device.server_id.clone()]),
                group_name: Some(group.to_owned()),
                all_active_groups: false,
            })
            .with_context(|| format!("send presence marker for {}", device.name))?;
    }
    let deadline = Instant::now() + timeout;
    loop {
        let mut all_sent = true;
        for device in devices.iter() {
            let sent = device
                .manager
                .status(&device.server_id)
                .and_then(|status| status.last_sent_at)
                .is_some();
            all_sent &= sent;
        }
        if all_sent {
            eprintln!("Felrax test devices sent their initial presence markers");
            return Ok(());
        }
        if Instant::now() >= deadline {
            bail!("timed out waiting for Felrax presence markers to reach TAK Server");
        }
        sleep(Duration::from_millis(25)).await;
    }
}

async fn activate_source_group(
    source: &SourceConfig,
    server: &ServerConfig,
    config_dir: &Path,
) -> Result<()> {
    let client = api_client(
        server,
        &source.client_certificate_pem,
        &source.client_private_key_pem,
        config_dir,
    )?;
    let base = api_base(server);
    let response = client
        .get(format!("{base}/Marti/api/groups/all"))
        .send()
        .await
        .context("query groups for RusTAK source")?;
    ensure!(
        response.status().is_success(),
        "TAK Server groups API returned {} for source {}",
        response.status(),
        source.name
    );
    let body: Value = response
        .json()
        .await
        .context("parse RusTAK source groups response")?;
    let entries = body
        .get("data")
        .and_then(Value::as_array)
        .context("TAK Server groups response has no data array")?;
    ensure!(
        entries
            .iter()
            .any(|entry| entry.get("name").and_then(Value::as_str) == Some(&source.group)),
        "RusTAK source {} certificate is not assigned server group {:?}",
        source.name,
        source.group
    );
    let updates = [serde_json::json!({
        "name": source.group,
        "direction": "OUT",
        "active": true,
    })];
    let response = client
        .put(format!("{base}/Marti/api/groups/active"))
        .json(&updates)
        .send()
        .await
        .context("activate RusTAK source output group")?;
    ensure!(
        response.status().is_success(),
        "TAK Server refused OUT group for source {}: {}",
        source.name,
        response.status()
    );
    Ok(())
}

impl FelraxDevice {
    fn pump(&mut self) -> Result<()> {
        self.dispatcher
            .process_queued(&mut self.map, 256, Duration::from_millis(4))
            .map_err(|error| anyhow!("process incoming CoT in {}: {error}", self.name))?;
        Ok(())
    }
}

impl Drop for FelraxDevice {
    fn drop(&mut self) {
        self.manager.stop();
    }
}

fn has_marker(device: &FelraxDevice, uid: &str) -> bool {
    let object_id = format!("tak:{uid}");
    let state = device.dispatcher.map_state();
    let state = state.read();
    let info = state.object_info.read();
    info.get(&object_id)
        .is_some_and(|info| matches!(&info.payload, MapObjectPayload::Pli(_)))
}

fn build_group_marker(uid: &str, callsign: &str, group: &str) -> Result<String> {
    let now = rustak::cot_time(None);
    let root = create_cot_root_fields(uid, &now, &now, Some(120), "a-f-G-U-C");
    let point = create_cot_point(59.437, 24.753, 0.0, 10.0, 10.0);
    let track = create_cot_track(0.0, 0.0);
    let mut marker = create_cot_atom_message(callsign, root, point, track, HashMap::new());
    let mut group_element = xmltree::Element::new("__group");
    group_element
        .attributes
        .insert("name".to_owned(), group.to_owned());
    group_element
        .attributes
        .insert("role".to_owned(), "Team Member".to_owned());
    let detail = marker
        .children
        .iter_mut()
        .find_map(|child| match child {
            XMLNode::Element(element) if element.name == "detail" => Some(element),
            _ => None,
        })
        .context("RusTAK atom builder returned no detail element")?;
    detail.children.push(XMLNode::Element(group_element));
    let mut bytes = Vec::new();
    marker
        .write_with_config(&mut bytes, EmitterConfig::new().perform_indent(false))
        .context("serialize RusTAK CoT marker")?;
    String::from_utf8(bytes).context("RusTAK CoT is not UTF-8")
}

fn unique_uid(group: &str) -> String {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    format!("felrax-it-{}-{timestamp}", slug(group))
}

fn slug(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect()
}

fn resolve_address(host: &str, port: u16) -> Result<SocketAddr> {
    (host, port)
        .to_socket_addrs()
        .context("resolve TAK Server host")?
        .next()
        .ok_or_else(|| anyhow!("TAK Server host resolved to no addresses"))
}

fn copy_tree(source: &Path, destination: &Path) -> Result<()> {
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let path = entry.path();
        let target = destination.join(entry.file_name());
        if path.is_dir() {
            copy_tree(&path, &target)?;
        } else {
            fs::copy(&path, &target)?;
        }
    }
    Ok(())
}
