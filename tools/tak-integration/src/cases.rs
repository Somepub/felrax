use super::config::{read_pem, resolve_file};
use super::{
    Config, FelraxDevice, ServerConfig, SourceConfig, build_group_marker, has_marker,
    resolve_address, unique_uid,
};
use anyhow::{Context as _, Result, bail, ensure};
use felrax_core::tak::TakOutboundMessage;
use reqwest::{Certificate, Client, Identity};
use rustak::tls_sender;
use std::{
    collections::BTreeSet,
    path::Path,
    time::{Duration, Instant},
};
use tokio::{sync::mpsc, task::JoinHandle, time::sleep};

pub(super) fn api_client(
    server: &ServerConfig,
    cert_path: &Path,
    key_path: &Path,
    config_dir: &Path,
) -> Result<Client> {
    let ca = Certificate::from_pem(read_pem(&server.ca_certificate_pem, config_dir)?.as_bytes())
        .context("parse TAK CA certificate")?;
    let identity_pem = format!(
        "{}\n{}",
        read_pem(cert_path, config_dir)?,
        read_pem(key_path, config_dir)?
    );
    let identity =
        Identity::from_pem(identity_pem.as_bytes()).context("parse client certificate/key")?;
    let address = resolve_address(&server.host, server.api_port)?;
    let mut builder = Client::builder()
        .tls_certs_only([ca])
        .identity(identity)
        .timeout(Duration::from_secs(10));
    if server.tls_server_name.parse::<std::net::IpAddr>().is_err() {
        builder = builder.resolve(&server.tls_server_name, address);
    }
    builder.build().context("build TAK Server mTLS API client")
}

pub(super) fn api_base(server: &ServerConfig) -> String {
    format!("https://{}:{}", server.tls_server_name, server.api_port)
}

pub(super) async fn run_rustak_ingress_case(
    source: &SourceConfig,
    expected: &BTreeSet<String>,
    devices: &mut [FelraxDevice],
    config: &Config,
    config_dir: &Path,
    timeout: Duration,
    settle: Duration,
) -> Result<BTreeSet<String>> {
    let uid = unique_uid(&source.group);
    let cot = build_group_marker(&uid, &source.name, &source.group)?;
    eprintln!("Sending RusTAK marker on {}", source.group);
    send_with_rustak(source, &config.server, &cot, config_dir).await?;
    assert_delivery(&uid, expected, expected, devices, timeout, settle).await
}

pub(super) async fn run_felrax_egress_case(
    devices: &mut [FelraxDevice],
    config: &Config,
    timeout: Duration,
    settle: Duration,
) -> Result<BTreeSet<String>> {
    let group = config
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
        .context("need a server group shared by two Felrax devices to verify egress")?;
    let sender_index = devices
        .iter()
        .position(|device| device.inbound_groups.contains(group))
        .context("no sender device for shared group")?;
    let receiver_index = devices
        .iter()
        .enumerate()
        .find(|(index, device)| *index != sender_index && device.inbound_groups.contains(group))
        .map(|(index, _)| index)
        .context("no second recipient for shared group")?;
    let uid = unique_uid("felrax-egress");
    let cot = build_group_marker(&uid, &devices[sender_index].name, group)?;
    let status_before = devices[sender_index]
        .manager
        .status(&devices[sender_index].server_id)
        .context("missing sender status")?;
    let before = status_before.last_sent_at.unwrap_or(0);
    devices[sender_index]
        .manager
        .outbound_sender()
        .send(TakOutboundMessage {
            cot,
            server_ids: Some(vec![devices[sender_index].server_id.clone()]),
            group_name: Some(group.to_owned()),
            all_active_groups: false,
        })
        .context("queue CoT from Felrax for TAK Server")?;
    let required = BTreeSet::from([devices[receiver_index].name.clone()]);
    let allowed = BTreeSet::from([
        devices[sender_index].name.clone(),
        devices[receiver_index].name.clone(),
    ]);
    let delivered = assert_delivery(&uid, &required, &allowed, devices, timeout, settle).await?;
    let sent_deadline = Instant::now() + timeout;
    loop {
        let sent = devices[sender_index]
            .manager
            .status(&devices[sender_index].server_id)
            .and_then(|status| status.last_sent_at);
        if sent.is_some_and(|timestamp| timestamp >= before) {
            break;
        }
        if Instant::now() >= sent_deadline {
            bail!("Felrax egress status did not record a successful write");
        }
        sleep(Duration::from_millis(20)).await;
    }
    Ok(delivered)
}

async fn send_with_rustak(
    source: &SourceConfig,
    server: &ServerConfig,
    cot: &str,
    config_dir: &Path,
) -> Result<()> {
    let address = resolve_address(&server.host, server.cot_port)?;
    let cert = resolve_file(&source.client_certificate_pem, config_dir)?;
    let key = resolve_file(&source.client_private_key_pem, config_dir)?;
    let ca = resolve_file(&server.ca_certificate_pem, config_dir)?;
    let server_name = server.tls_server_name.clone();
    let (tx, rx) = mpsc::channel(4);
    let task: JoinHandle<Result<(), rustak::RustakError>> = tokio::spawn(async move {
        tls_sender(address, &server_name, rx, Some(ca), Some(cert), Some(key)).await
    });
    tx.send(b"<takserver><subscribe>event</subscribe></takserver>".to_vec())
        .await
        .context("queue RusTAK event subscription")?;
    // Give the server time to associate the mTLS identity and apply the event
    // subscription before writing the first CoT record on this new connection.
    sleep(Duration::from_millis(750)).await;
    tx.send(cot.as_bytes().to_vec())
        .await
        .context("queue CoT event in RusTAK")?;
    sleep(Duration::from_secs(2)).await;
    drop(tx);
    tokio::time::timeout(Duration::from_secs(10), task)
        .await
        .context("RusTAK sender did not finish its CoT write")?
        .context("RusTAK sender task panicked")?
        .context("RusTAK mTLS CoT sender failed")?;
    Ok(())
}

async fn assert_delivery(
    uid: &str,
    expected: &BTreeSet<String>,
    allowed: &BTreeSet<String>,
    devices: &mut [FelraxDevice],
    timeout: Duration,
    settle: Duration,
) -> Result<BTreeSet<String>> {
    let deadline = Instant::now() + timeout;
    loop {
        for device in devices.iter_mut() {
            device.pump()?;
        }
        let delivered = devices
            .iter()
            .filter(|device| has_marker(device, uid))
            .map(|device| device.name.clone())
            .collect::<BTreeSet<_>>();
        if expected.is_subset(&delivered) {
            break;
        }
        if Instant::now() >= deadline {
            bail!(
                "CoT event {uid} reached {:?}; expected {:?}",
                delivered,
                expected
            );
        }
        sleep(Duration::from_millis(20)).await;
    }
    let settle_deadline = Instant::now() + settle;
    while Instant::now() < settle_deadline {
        for device in devices.iter_mut() {
            device.pump()?;
        }
        sleep(Duration::from_millis(20)).await;
    }
    let delivered = devices
        .iter()
        .filter(|device| has_marker(device, uid))
        .map(|device| device.name.clone())
        .collect::<BTreeSet<_>>();
    ensure!(
        expected.is_subset(&delivered) && delivered.is_subset(allowed),
        "CoT event {uid} reached {:?}; required {:?}, allowed {:?}",
        delivered,
        expected,
        allowed
    );
    Ok(delivered)
}
