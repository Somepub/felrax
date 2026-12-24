use super::super::import_tak_file;
use super::manager::QueuedCot;
use super::{CONNECT_TIMEOUT, MAX_COT_BUFFER, READ_TIMEOUT, TAK_EVENT_SUBSCRIPTION};
use crate::{
    dispatcher::{DispatcherEvent, DispatcherHandle},
    profile::{TakServer, TakServerConnectionState, TakServerStatus},
    time::now_ts,
};
use crossbeam_channel::{Receiver, Sender};
use parking_lot::RwLock;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, pem::PemObject};
use std::{
    collections::HashMap,
    io::{self, Read, Write},
    net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::io::AsyncWriteExt;

pub(super) fn note_connection_up(
    status: &Arc<RwLock<HashMap<String, TakServerStatus>>>,
    server_id: &str,
) {
    if let Some(current) = status.write().get_mut(server_id) {
        current.connection = TakServerConnectionState::Connected;
        current.connected_at = Some(now_ts().seconds.max(0) as u64);
        current.last_error = None;
    }
}

pub(super) fn connect_tcp(server: &TakServer) -> Result<TcpStream, String> {
    let addresses = resolve_addresses(server)?;
    let mut failures = Vec::with_capacity(addresses.len());
    let mut connected = None;
    for address in addresses {
        match TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
            Ok(stream) => match configure_stream(&stream) {
                Ok(()) => {
                    connected = Some((stream, address));
                    break;
                }
                Err(error) => failures.push(format!("{address}: {error}")),
            },
            Err(error) => failures.push(format!("{address}: {error}")),
        }
    }
    let Some((stream, address)) = connected else {
        return Err(format!(
            "TCP connect to {} failed for all resolved addresses: {}",
            server.address(),
            failures.join("; ")
        ));
    };
    log::info!(
        "TAK server connected id={} address={} resolved={} protocol=TCP",
        server.id,
        server.address(),
        address
    );
    Ok(stream)
}

pub(super) fn connect_tls(server: &TakServer) -> Result<TlsStream, String> {
    let tcp = connect_tcp(server)?;
    let config = tls_config(server)?;
    let verify_name = server
        .verify_name
        .as_deref()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(&server.host);
    let server_name = server_name(verify_name)?;
    let connection = rustls::ClientConnection::new(Arc::new(config), server_name)
        .map_err(|error| format!("TLS setup failed: {error}"))?;
    let stream = TlsStream {
        stream: rustls::StreamOwned::new(connection, tcp),
    };
    log::info!(
        "TAK server connected id={} address={} protocol=SSL/TLS",
        server.id,
        server.address()
    );
    Ok(stream)
}

pub(super) struct TlsStream {
    stream: rustls::StreamOwned<rustls::ClientConnection, TcpStream>,
}

impl Read for TlsStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.stream.read(buffer)
    }
}

impl Write for TlsStream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.stream.write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

pub(super) enum TakStream {
    Tcp(TcpStream),
    Tls(Box<TlsStream>),
}

impl Read for TakStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Tcp(stream) => stream.read(buffer),
            Self::Tls(stream) => stream.read(buffer),
        }
    }
}

impl Write for TakStream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        match self {
            Self::Tcp(stream) => stream.write(buffer),
            Self::Tls(stream) => stream.write(buffer),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Tcp(stream) => stream.flush(),
            Self::Tls(stream) => stream.flush(),
        }
    }
}

pub(super) struct CotReadContext<'a> {
    pub(super) server: &'a TakServer,
    pub(super) dispatcher: &'a DispatcherHandle,
    pub(super) stop: &'a Arc<AtomicBool>,
    pub(super) delivery_ack_tx: &'a Sender<(String, u64, bool)>,
    pub(super) outbound_rx: &'a Receiver<QueuedCot>,
    pub(super) status: &'a Arc<RwLock<HashMap<String, TakServerStatus>>>,
    pub(super) receive_from_tak: bool,
}

pub(super) fn read_cot_stream<S: Into<TakStream>>(
    stream: S,
    context: CotReadContext<'_>,
) -> Result<(), String> {
    let CotReadContext {
        server,
        dispatcher,
        stop,
        delivery_ack_tx,
        outbound_rx,
        status,
        receive_from_tak,
    } = context;
    let mut stream = stream.into();
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    let mut logged_data = false;
    loop {
        if stop.load(Ordering::SeqCst) {
            return Ok(());
        }
        flush_outbound(&mut stream, server, outbound_rx, delivery_ack_tx, status)?;
        match stream.read(&mut chunk) {
            Ok(0) => return Ok(()),
            Ok(count) => {
                if let Some(current) = status.write().get_mut(&server.id) {
                    current.last_received_at = Some(now_ts().seconds.max(0) as u64);
                }
                if !logged_data && receive_from_tak {
                    log::debug!("TAK server data received id={} bytes={count}", server.id);
                    logged_data = true;
                }
                if receive_from_tak {
                    buffer.extend_from_slice(&chunk[..count]);
                    if buffer.len() > MAX_COT_BUFFER {
                        return Err("CoT receive buffer exceeded 8 MiB".to_owned());
                    }
                    dispatch_complete_events(&mut buffer, server, dispatcher, status)?;
                }
            }
            Err(error)
                if error.kind() == io::ErrorKind::TimedOut
                    || error.kind() == io::ErrorKind::WouldBlock => {}
            Err(error) => return Err(format!("CoT read failed: {error}")),
        }
    }
}

pub(super) fn send_event_subscription<S: Write>(
    stream: &mut S,
    server: &TakServer,
) -> Result<(), String> {
    stream
        .write_all(TAK_EVENT_SUBSCRIPTION)
        .map_err(|error| format!("TAK event subscription failed: {error}"))?;
    stream
        .flush()
        .map_err(|error| format!("TAK event subscription flush failed: {error}"))?;
    log::debug!(
        "TAK server event subscription sent id={} mode=event",
        server.id
    );
    Ok(())
}

fn flush_outbound(
    stream: &mut TakStream,
    server: &TakServer,
    outbound_rx: &Receiver<QueuedCot>,
    delivery_ack_tx: &Sender<(String, u64, bool)>,
    status: &Arc<RwLock<HashMap<String, TakServerStatus>>>,
) -> Result<(), String> {
    while let Ok(delivery) = outbound_rx.try_recv() {
        let cot = cot_for_server(server, &delivery.cot);
        if let Err(error) = stream.write_all(cot.as_bytes()) {
            let _ = delivery_ack_tx.send((server.id.clone(), delivery.id, false));
            return Err(format!("TAK CoT send failed: {error}"));
        }
        if let Err(error) = stream.flush() {
            let _ = delivery_ack_tx.send((server.id.clone(), delivery.id, false));
            return Err(format!("TAK CoT flush failed: {error}"));
        }
        let _ = delivery_ack_tx.send((server.id.clone(), delivery.id, true));
        if let Some(current) = status.write().get_mut(&server.id) {
            current.last_sent_at = Some(now_ts().seconds.max(0) as u64);
        }
        log::debug!("TAK outbound CoT sent id={} bytes={}", server.id, cot.len());
    }
    Ok(())
}

pub(super) fn dispatch_complete_events(
    buffer: &mut Vec<u8>,
    server: &TakServer,
    dispatcher: &DispatcherHandle,
    status: &Arc<RwLock<HashMap<String, TakServerStatus>>>,
) -> Result<(), String> {
    while let Some(relative_end) = buffer
        .windows(b"</event>".len())
        .position(|window| window == b"</event>")
    {
        let end = relative_end + b"</event>".len();
        let event = String::from_utf8(buffer[..end].to_vec())
            .map_err(|error| format!("TAK server {} sent non-UTF-8 CoT: {error}", server.id))?;
        buffer.drain(..end);
        let contacts = status
            .read()
            .get(&server.id)
            .map(|current| current.contacts.clone())
            .unwrap_or_default();
        match dispatcher.dispatch_tak_cot_from_server(
            &server.id,
            &event,
            now_ts().seconds.max(0) as u64,
            &contacts,
        ) {
            Ok(count) => {
                log::debug!("TAK server CoT dispatched id={} objects={count}", server.id);
            }
            Err(error) => {
                log::warn!(
                    "TAK server sent unsupported or malformed CoT; keeping stream open id={} error={error}",
                    server.id
                );
            }
        }
    }
    Ok(())
}

fn cot_for_server<'a>(server: &TakServer, cot: &'a str) -> std::borrow::Cow<'a, str> {
    let Some(callsign) = server
        .tak_callsign
        .as_deref()
        .filter(|callsign| !callsign.trim().is_empty())
    else {
        return std::borrow::Cow::Borrowed(cot);
    };
    let has_pli_uid = cot.contains("<uid Droid='") || cot.contains("<uid Droid=\"");
    let has_sender_callsign = cot.contains("senderCallsign='") || cot.contains("senderCallsign=\"");
    let has_creator_callsign =
        cot.contains("<creator callsign='") || cot.contains("<creator callsign=\"");
    if !has_pli_uid && !has_sender_callsign && !has_creator_callsign {
        return std::borrow::Cow::Borrowed(cot);
    }
    let escaped = callsign
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;");
    let cot = if has_pli_uid {
        replace_xml_attribute(cot, "<contact callsign='", &escaped)
    } else {
        cot.to_owned()
    };
    let cot = replace_xml_attribute(&cot, "<uid Droid='", &escaped);
    let cot = replace_xml_attribute(&cot, "senderCallsign='", &escaped);
    let cot = replace_xml_attribute(&cot, "<creator callsign='", &escaped);
    std::borrow::Cow::Owned(cot)
}

fn replace_xml_attribute(xml: &str, marker: &str, replacement: &str) -> String {
    let Some(start) = xml.find(marker).map(|start| start + marker.len()) else {
        return xml.to_owned();
    };
    let Some(relative_end) = xml[start..].find('\'') else {
        return xml.to_owned();
    };
    let end = start + relative_end;
    format!("{}{}{}", &xml[..start], replacement, &xml[end..])
}

impl From<TcpStream> for TakStream {
    fn from(stream: TcpStream) -> Self {
        Self::Tcp(stream)
    }
}

impl From<TlsStream> for TakStream {
    fn from(stream: TlsStream) -> Self {
        Self::Tls(Box::new(stream))
    }
}

fn resolve_addresses(server: &TakServer) -> Result<Vec<SocketAddr>, String> {
    let addresses = server
        .address()
        .to_socket_addrs()
        .map_err(|error| format!("resolve {} failed: {error}", server.address()))?
        .collect::<Vec<_>>();
    if addresses.is_empty() {
        return Err(format!("no address resolved for {}", server.address()));
    }
    Ok(addresses)
}

fn resolve_address(server: &TakServer) -> Result<SocketAddr, String> {
    resolve_addresses(server)?
        .into_iter()
        .next()
        .ok_or_else(|| format!("no address resolved for {}", server.address()))
}

fn configure_stream(stream: &TcpStream) -> Result<(), String> {
    stream
        .set_read_timeout(Some(READ_TIMEOUT))
        .map_err(|error| format!("set TAK read timeout failed: {error}"))?;
    stream
        .set_write_timeout(Some(READ_TIMEOUT))
        .map_err(|error| format!("set TAK write timeout failed: {error}"))
}

fn server_name(host: &str) -> Result<ServerName<'static>, String> {
    if let Ok(address) = host.parse::<IpAddr>() {
        return Ok(ServerName::IpAddress(address.into()));
    }
    ServerName::try_from(host.to_owned())
        .map_err(|error| format!("invalid TLS server name: {error}"))
}

fn tls_config(server: &TakServer) -> Result<rustls::ClientConfig, String> {
    let mut roots = rustls::RootCertStore::empty();
    let native = rustls_native_certs::load_native_certs();
    for certificate in native.certs {
        let _ = roots.add(certificate);
    }

    // Older profiles stored the whole imported package. Decode those on the
    // fly so profiles created before the PEM fields were added keep working.
    let imported = server
        .certificate_package
        .as_deref()
        .and_then(|package| {
            import_tak_file(
                package,
                server
                    .certificate_package_name
                    .as_deref()
                    .unwrap_or("certificate.zip"),
                "atakatak",
            )
            .ok()
        })
        .and_then(|imports| imports.into_iter().next());

    let ca_pem = server
        .ca_certificate_pem
        .as_deref()
        .or_else(|| imported.as_ref()?.ca_certificate_pem.as_deref());
    if let Some(ca_pem) = ca_pem {
        let certificates = CertificateDer::pem_slice_iter(ca_pem.as_bytes())
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("invalid TAK server CA certificate: {error}"))?;
        for certificate in certificates {
            roots
                .add(certificate)
                .map_err(|error| format!("invalid TAK server CA certificate: {error}"))?;
        }
    }

    let certificate_pem = server
        .client_certificate_pem
        .as_deref()
        .or_else(|| imported.as_ref()?.client_certificate_pem.as_deref());
    let private_key_pem = server
        .client_private_key_pem
        .as_deref()
        .or_else(|| imported.as_ref()?.client_private_key_pem.as_deref());
    let client_certificates = if let Some(pem) = certificate_pem {
        CertificateDer::pem_slice_iter(pem.as_bytes())
            .collect::<Result<Vec<CertificateDer<'static>>, _>>()
            .map_err(|error| format!("invalid TAK client certificate: {error}"))?
    } else {
        Vec::new()
    };
    let private_key = if let Some(pem) = private_key_pem {
        PrivateKeyDer::pem_slice_iter(pem.as_bytes())
            .next()
            .transpose()
            .map_err(|error| format!("invalid TAK client private key: {error}"))?
    } else {
        None
    };
    let builder = rustls::ClientConfig::builder().with_root_certificates(roots);
    match (client_certificates.is_empty(), private_key) {
        (false, Some(key)) => builder
            .with_client_auth_cert(client_certificates, key)
            .map_err(|error| format!("invalid TAK client certificate: {error}")),
        (true, None) => Ok(builder.with_no_client_auth()),
        (false, None) => {
            Err("TAK package contains a client certificate but no private key".to_owned())
        }
        (true, Some(_)) => {
            Err("TAK package contains a private key but no client certificate".to_owned())
        }
    }
}

pub(super) fn run_quic(
    server: &TakServer,
    dispatcher: &DispatcherHandle,
    stop: &Arc<AtomicBool>,
    connected: &Arc<AtomicBool>,
    status: &Arc<RwLock<HashMap<String, TakServerStatus>>>,
    delivery_ack_tx: &Sender<(String, u64, bool)>,
    outbound_rx: &Receiver<QueuedCot>,
) -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("create QUIC runtime failed: {error}"))?;

    runtime.block_on(run_quic_async(
        server,
        dispatcher,
        stop,
        connected,
        status,
        delivery_ack_tx,
        outbound_rx,
    ))
}

async fn run_quic_async(
    server: &TakServer,
    dispatcher: &DispatcherHandle,
    stop: &Arc<AtomicBool>,
    connected: &Arc<AtomicBool>,
    status: &Arc<RwLock<HashMap<String, TakServerStatus>>>,
    delivery_ack_tx: &Sender<(String, u64, bool)>,
    outbound_rx: &Receiver<QueuedCot>,
) -> Result<(), String> {
    let address = resolve_address(server)?;
    let bind_address = if address.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    };
    let mut endpoint = quinn::Endpoint::client(
        bind_address
            .parse()
            .map_err(|error| format!("QUIC bind address failed: {error}"))?,
    )
    .map_err(|error| format!("QUIC endpoint failed: {error}"))?;
    let mut config = tls_config(server)?;
    config.alpn_protocols = vec![b"takstream".to_vec()];
    let quic_config = quinn::crypto::rustls::QuicClientConfig::try_from(Arc::new(config))
        .map_err(|error| format!("QUIC TLS setup failed: {error:?}"))?;
    endpoint.set_default_client_config(quinn::ClientConfig::new(Arc::new(quic_config)));
    let verify_name = server
        .verify_name
        .as_deref()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(&server.host);
    let connection = endpoint
        .connect(address, verify_name)
        .map_err(|error| format!("QUIC connect setup failed: {error}"))?
        .await
        .map_err(|error| format!("QUIC connect failed: {error}"))?;
    log::info!(
        "TAK server connected id={} address={} protocol=QUIC",
        server.id,
        server.address()
    );
    let (mut send, mut receive) = connection
        .open_bi()
        .await
        .map_err(|error| format!("QUIC stream open failed: {error}"))?;
    send.write_all(TAK_EVENT_SUBSCRIPTION)
        .await
        .map_err(|error| format!("QUIC event subscription failed: {error}"))?;
    send.flush()
        .await
        .map_err(|error| format!("QUIC event subscription flush failed: {error}"))?;
    note_connection_up(status, &server.id);
    connected.store(true, Ordering::SeqCst);
    dispatcher.dispatch(DispatcherEvent::TakConnected {
        server_id: server.id.clone(),
    });
    log::debug!(
        "TAK server event subscription sent id={} mode=event",
        server.id
    );
    let mut buffer = Vec::new();
    let mut logged_data = false;
    loop {
        if stop.load(Ordering::SeqCst) {
            return Ok(());
        }
        while let Ok(delivery) = outbound_rx.try_recv() {
            let cot = cot_for_server(server, &delivery.cot);
            if let Err(error) = send.write_all(cot.as_bytes()).await {
                let _ = delivery_ack_tx.send((server.id.clone(), delivery.id, false));
                return Err(format!("QUIC CoT send failed: {error}"));
            }
            if let Err(error) = send.flush().await {
                let _ = delivery_ack_tx.send((server.id.clone(), delivery.id, false));
                return Err(format!("QUIC CoT flush failed: {error}"));
            }
            let _ = delivery_ack_tx.send((server.id.clone(), delivery.id, true));
            if let Some(current) = status.write().get_mut(&server.id) {
                current.last_sent_at = Some(now_ts().seconds.max(0) as u64);
            }
            log::debug!("TAK outbound CoT sent id={} bytes={}", server.id, cot.len());
        }
        let chunk = match tokio::time::timeout(
            Duration::from_millis(500),
            receive.read_chunk(16 * 1024, true),
        )
        .await
        {
            Ok(chunk) => chunk.map_err(|error| format!("QUIC CoT read failed: {error}"))?,
            Err(_) => continue,
        };
        let Some(chunk) = chunk else {
            return Ok(());
        };
        if let Some(current) = status.write().get_mut(&server.id) {
            current.last_received_at = Some(now_ts().seconds.max(0) as u64);
        }
        if !logged_data {
            log::debug!(
                "TAK server data received id={} bytes={}",
                server.id,
                chunk.bytes.len()
            );
            logged_data = true;
        }
        buffer.extend_from_slice(&chunk.bytes);
        if buffer.len() > MAX_COT_BUFFER {
            return Err("CoT receive buffer exceeded 8 MiB".to_owned());
        }
        dispatch_complete_events(&mut buffer, server, dispatcher, status)?;
    }
}
