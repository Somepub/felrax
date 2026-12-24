use super::{Config, DeviceConfig, FelraxDevice};
use anyhow::{Context as _, Result, anyhow, ensure};
use felrax_core::{
    dispatcher::Dispatcher,
    map::MapController,
    network::{bus::NetworkBus, protocol_worker::GroupMessageWorker},
    platform::location::LastKnownLocationStore,
    profile::{TakServer, TakServerProtocol, load_profile_store},
    tak::TakServerManager,
};
use galileo::MapBuilder;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

pub(super) fn validate_config(config: &Config, config_dir: &Path) -> Result<()> {
    ensure!(
        !config.devices.is_empty(),
        "at least one Felrax device is required"
    );
    ensure!(
        !config.sources.is_empty(),
        "at least one RusTAK source is required"
    );
    ensure!(
        config.settle_seconds > 0,
        "settle_seconds must be greater than zero"
    );
    let _ = resolve_file(&config.server.ca_certificate_pem, config_dir)?;
    let mut device_names = BTreeSet::new();
    for device in &config.devices {
        ensure!(
            device_names.insert(&device.name),
            "duplicate device name {:?}",
            device.name
        );
        ensure!(
            !device.inbound_groups.is_empty(),
            "device {:?} must have at least one inbound group",
            device.name
        );
        let _ = resolve_file(&device.client_certificate_pem, config_dir)?;
        let _ = resolve_file(&device.client_private_key_pem, config_dir)?;
    }
    let mut groups = BTreeSet::new();
    for source in &config.sources {
        ensure!(
            groups.insert(&source.group),
            "duplicate Rustak source group {:?}",
            source.group
        );
        let _ = resolve_file(&source.client_certificate_pem, config_dir)?;
        let _ = resolve_file(&source.client_private_key_pem, config_dir)?;
    }
    let member_counts = config
        .sources
        .iter()
        .map(|source| {
            let count = config
                .devices
                .iter()
                .filter(|device| device.inbound_groups.contains(&source.group))
                .count();
            (source.group.as_str(), count)
        })
        .collect::<Vec<_>>();
    ensure!(
        member_counts.iter().any(|(_, count)| *count >= 2),
        "scenario needs a group active on two Felrax devices"
    );
    ensure!(
        member_counts.iter().any(|(_, count)| *count == 1),
        "scenario needs a group assigned to exactly one Felrax device"
    );
    ensure!(
        member_counts.iter().any(|(_, count)| *count == 0),
        "scenario needs a TAK group assigned to no Felrax device"
    );
    Ok(())
}

pub(super) fn resolve_file(path: &Path, config_dir: &Path) -> Result<PathBuf> {
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        config_dir.join(path)
    };
    let path = fs::canonicalize(&path)
        .with_context(|| format!("certificate file {} not found", path.display()))?;
    ensure!(path.is_file(), "{} is not a file", path.display());
    Ok(path)
}

pub(super) fn read_pem(path: &Path, config_dir: &Path) -> Result<String> {
    let path = resolve_file(path, config_dir)?;
    fs::read_to_string(&path).with_context(|| format!("read PEM file {}", path.display()))
}

pub(super) fn create_device(
    spec: &DeviceConfig,
    index: usize,
    config: &Config,
    config_dir: &Path,
    scratch: &Path,
) -> Result<FelraxDevice> {
    let profile_dir = scratch.join(format!("device-{index}"));
    fs::create_dir_all(&profile_dir)?;
    let profile_store = load_profile_store(&profile_dir);
    let profile = profile_store.profile();
    let server_id = "tak-integration".to_owned();
    profile.write().settings.tak_servers = vec![TakServer {
        id: server_id.clone(),
        name: "Felrax TAK integration test".to_owned(),
        host: config.server.host.clone(),
        port: config.server.cot_port,
        api_port: config.server.api_port,
        protocol: TakServerProtocol::Ssl,
        enabled: true,
        send_to_tak: true,
        receive_from_tak: true,
        send_location_to_tak: true,
        tak_broadcast_chat_enabled: true,
        certificate_package: None,
        certificate_package_name: None,
        verify_name: Some(config.server.tls_server_name.clone()),
        client_certificate_pem: Some(read_pem(&spec.client_certificate_pem, config_dir)?),
        client_private_key_pem: Some(read_pem(&spec.client_private_key_pem, config_dir)?),
        ca_certificate_pem: Some(read_pem(&config.server.ca_certificate_pem, config_dir)?),
        tak_callsign: Some(spec.name.clone()),
    }];
    profile_store.save();

    let network = Arc::new(NetworkBus::new());
    let worker = GroupMessageWorker::start(profile_store.clone(), network)
        .map_err(|error| anyhow!("start group worker for {}: {error}", spec.name))?;
    let location =
        LastKnownLocationStore::open(profile_store.data_dir(), profile_store.is_persistent());
    let controller = MapController::new_with_last_known_location(
        profile_store.clone(),
        worker.handle(),
        location,
    );
    let mut dispatcher = Dispatcher::new(controller);
    let mut map = MapBuilder::default()
        .with_latlon(59.437, 24.753)
        .with_resolution(20_000.0)
        .build();
    dispatcher
        .initialize(&mut map)
        .map_err(|error| anyhow!("initialize Felrax map for {}: {error}", spec.name))?;
    let manager = TakServerManager::start(profile, dispatcher.handle(), profile_store.data_dir());
    let inbound_groups = spec.inbound_groups.iter().cloned().collect::<BTreeSet<_>>();
    Ok(FelraxDevice {
        name: spec.name.clone(),
        inbound_groups: inbound_groups.clone(),
        profile_store,
        _group_worker: worker,
        dispatcher,
        map,
        manager,
        server_id,
    })
}
