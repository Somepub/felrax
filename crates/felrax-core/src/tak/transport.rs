use crate::{
    dispatcher::DispatcherHandle,
    profile::{ProfileHandle, TakServer, TakServerProtocol},
    time::now_ts,
};
use base64::Engine;
use crossbeam_channel::{Receiver, Sender};
use parking_lot::Mutex;
use rustls::pki_types::{
    CertificateDer, PrivateKeyDer, PrivatePkcs1KeyDer, PrivatePkcs8KeyDer, PrivateSec1KeyDer,
    ServerName,
};
use std::{
    collections::HashMap,
    io::{self, Read, Write},
    net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use tokio::io::AsyncWriteExt;

const MAX_COT_BUFFER: usize = 8 * 1024 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const READ_TIMEOUT: Duration = Duration::from_secs(1);
const TAK_EVENT_SUBSCRIPTION: &[u8] = b"<takserver><subscribe>event</subscribe></takserver>";

pub struct TakServerManager {
    stop: Arc<AtomicBool>,
    outbound_tx: Sender<String>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl TakServerManager {
    pub fn start(profile: ProfileHandle, dispatcher: DispatcherHandle) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let (outbound_tx, outbound_rx) = crossbeam_channel::unbounded();
        let thread_stop = stop.clone();
        let thread = thread::Builder::new()
            .name("felrax-tak-servers".to_owned())
            .spawn(move || run_manager(profile, dispatcher, thread_stop, outbound_rx))
            .expect("failed to start TAK server manager");
        Self {
            stop,
            outbound_tx,
            thread: Mutex::new(Some(thread)),
        }
    }

    pub fn outbound_sender(&self) -> Sender<String> {
        self.outbound_tx.clone()
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.lock().take() {
            let _ = thread.join();
        }
    }
}

impl Drop for TakServerManager {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_manager(
    profile: ProfileHandle,
    dispatcher: DispatcherHandle,
    stop: Arc<AtomicBool>,
    outbound_rx: Receiver<String>,
) {
    let mut active: HashMap<
        String,
        (
            TakServer,
            Arc<AtomicBool>,
            Arc<AtomicBool>,
            Sender<String>,
            JoinHandle<()>,
        ),
    > = HashMap::new();
    while !stop.load(Ordering::SeqCst) {
        let configured = profile.read().settings.tak_servers.clone();
        for server in configured.iter().filter(|server| server.enabled) {
            let restart = active
                .get(&server.id)
                .is_none_or(|(current, _, _, _, _)| current != server);
            if restart {
                if let Some((_, worker_stop, _, _, worker)) = active.remove(&server.id) {
                    worker_stop.store(true, Ordering::SeqCst);
                    let _ = worker.join();
                }
                let worker_stop = Arc::new(AtomicBool::new(false));
                let worker_connected = Arc::new(AtomicBool::new(false));
                let worker_server = server.clone();
                let worker_dispatcher = dispatcher.clone();
                let worker_stop_clone = worker_stop.clone();
                let worker_connected_clone = worker_connected.clone();
                let (worker_tx, worker_rx) = crossbeam_channel::unbounded();
                let id = server.id.clone();
                match thread::Builder::new()
                    .name(format!("felrax-tak-{id}"))
                    .spawn(move || {
                        run_server(
                            worker_server,
                            worker_dispatcher,
                            worker_stop_clone,
                            worker_connected_clone,
                            worker_rx,
                        )
                    }) {
                    Ok(worker) => {
                        active.insert(
                            server.id.clone(),
                            (
                                server.clone(),
                                worker_stop,
                                worker_connected,
                                worker_tx,
                                worker,
                            ),
                        );
                    }
                    Err(error) => {
                        log::error!(
                            "TAK server worker start failed id={} error={error}",
                            server.id
                        );
                    }
                }
            }
        }
        while let Ok(cot) = outbound_rx.try_recv() {
            let mut delivered = 0;
            for (server, _, connected, worker_tx, _) in active.values() {
                if server.send_to_tak
                    && connected.load(Ordering::SeqCst)
                    && worker_tx.send(cot.clone()).is_ok()
                {
                    delivered += 1;
                }
            }
            if delivered > 0 {
                log::debug!(
                    "TAK outbound CoT queued servers={} bytes={}",
                    delivered,
                    cot.len()
                );
            }
        }
        let configured_ids: std::collections::HashSet<&str> = configured
            .iter()
            .filter(|server| server.enabled)
            .map(|server| server.id.as_str())
            .collect();
        let stale_ids: Vec<String> = active
            .keys()
            .filter(|id| !configured_ids.contains(id.as_str()))
            .cloned()
            .collect();
        for id in stale_ids {
            if let Some((_, worker_stop, _, _, worker)) = active.remove(&id) {
                log::info!("TAK server stopping id={id}");
                worker_stop.store(true, Ordering::SeqCst);
                let _ = worker.join();
            }
        }
        sleep_or_stop(&stop, Duration::from_millis(500));
    }
    for (id, (_, worker_stop, _, _, worker)) in active {
        log::info!("TAK server stopping id={id}");
        worker_stop.store(true, Ordering::SeqCst);
        let _ = worker.join();
    }
}

fn run_server(
    server: TakServer,
    dispatcher: DispatcherHandle,
    stop: Arc<AtomicBool>,
    connected: Arc<AtomicBool>,
    outbound_rx: Receiver<String>,
) {
    let mut retry_delay = Duration::from_secs(1);
    while !stop.load(Ordering::SeqCst) {
        log::info!(
            "TAK server connecting id={} address={} protocol={}",
            server.id,
            server.address(),
            server.protocol.label()
        );
        let result = match server.protocol {
            TakServerProtocol::Tcp => connect_tcp(&server).and_then(|mut stream| {
                connected.store(true, Ordering::SeqCst);
                let result = (|| {
                    send_event_subscription(&mut stream, &server)?;
                    read_cot_stream(
                        stream,
                        &server,
                        &dispatcher,
                        &stop,
                        &outbound_rx,
                        server.receive_from_tak,
                    )
                })();
                connected.store(false, Ordering::SeqCst);
                result
            }),
            TakServerProtocol::Ssl => connect_tls(&server).and_then(|mut stream| {
                connected.store(true, Ordering::SeqCst);
                let result = (|| {
                    send_event_subscription(&mut stream, &server)?;
                    read_cot_stream(
                        stream,
                        &server,
                        &dispatcher,
                        &stop,
                        &outbound_rx,
                        server.receive_from_tak,
                    )
                })();
                connected.store(false, Ordering::SeqCst);
                result
            }),
            TakServerProtocol::Quic => run_quic(
                &server,
                &dispatcher,
                &stop,
                &connected,
                &outbound_rx,
            ),
        };
        if stop.load(Ordering::SeqCst) {
            break;
        }
        match result {
            Ok(()) => {
                log::warn!(
                    "TAK server disconnected id={} reason=connection closed",
                    server.id
                );
                retry_delay = Duration::from_secs(1);
            }
            Err(error) => {
                log::warn!(
                    "TAK server connection failed id={} error={error}",
                    server.id
                );
            }
        }
        log::info!(
            "TAK server reconnect scheduled id={} delay_ms={}",
            server.id,
            retry_delay.as_millis()
        );
        sleep_or_stop(&stop, retry_delay);
        retry_delay = (retry_delay * 2).min(Duration::from_secs(60));
    }
    connected.store(false, Ordering::SeqCst);
    log::info!("TAK server worker stopped id={}", server.id);
}

fn connect_tcp(server: &TakServer) -> Result<TcpStream, String> {
    let address = resolve_address(server)?;
    let stream = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT)
        .map_err(|error| format!("TCP connect to {address} failed: {error}"))?;
    configure_stream(&stream)?;
    log::info!(
        "TAK server connected id={} address={} protocol=TCP",
        server.id,
        server.address()
    );
    Ok(stream)
}

fn connect_tls(server: &TakServer) -> Result<TlsStream, String> {
    let tcp = connect_tcp(server)?;
    let config = tls_config(server)?;
    let server_name = server_name(&server.host)?;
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

struct TlsStream {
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

enum TakStream {
    Tcp(TcpStream),
    Tls(TlsStream),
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

fn read_cot_stream<S: Into<TakStream>>(
    stream: S,
    server: &TakServer,
    dispatcher: &DispatcherHandle,
    stop: &Arc<AtomicBool>,
    outbound_rx: &Receiver<String>,
    receive_from_tak: bool,
) -> Result<(), String> {
    let mut stream = stream.into();
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    let mut logged_data = false;
    loop {
        if stop.load(Ordering::SeqCst) {
            return Ok(());
        }
        flush_outbound(&mut stream, server, outbound_rx)?;
        match stream.read(&mut chunk) {
            Ok(0) => return Ok(()),
            Ok(count) => {
                if !logged_data && receive_from_tak {
                    log::debug!("TAK server data received id={} bytes={count}", server.id);
                    logged_data = true;
                }
                if receive_from_tak {
                    buffer.extend_from_slice(&chunk[..count]);
                    if buffer.len() > MAX_COT_BUFFER {
                        return Err("CoT receive buffer exceeded 8 MiB".to_owned());
                    }
                    dispatch_complete_events(&mut buffer, server, dispatcher)?;
                }
            }
            Err(error)
                if error.kind() == io::ErrorKind::TimedOut
                    || error.kind() == io::ErrorKind::WouldBlock => {}
            Err(error) => return Err(format!("CoT read failed: {error}")),
        }
    }
}

fn send_event_subscription<S: Write>(stream: &mut S, server: &TakServer) -> Result<(), String> {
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
    outbound_rx: &Receiver<String>,
) -> Result<(), String> {
    while let Ok(cot) = outbound_rx.try_recv() {
        stream
            .write_all(cot.as_bytes())
            .map_err(|error| format!("TAK CoT send failed: {error}"))?;
        stream
            .flush()
            .map_err(|error| format!("TAK CoT flush failed: {error}"))?;
        log::debug!("TAK outbound CoT sent id={} bytes={}", server.id, cot.len());
    }
    Ok(())
}

fn dispatch_complete_events(
    buffer: &mut Vec<u8>,
    server: &TakServer,
    dispatcher: &DispatcherHandle,
) -> Result<(), String> {
    while let Some(relative_end) = buffer
        .windows(b"</event>".len())
        .position(|window| window == b"</event>")
    {
        let end = relative_end + b"</event>".len();
        let event = String::from_utf8(buffer[..end].to_vec())
            .map_err(|error| format!("TAK server {} sent non-UTF-8 CoT: {error}", server.id))?;
        buffer.drain(..end);
        let count = dispatcher.dispatch_tak_cot(&event, now_ts().seconds.max(0) as u64)?;
        log::debug!("TAK server CoT dispatched id={} objects={count}", server.id);
    }
    Ok(())
}

impl From<TcpStream> for TakStream {
    fn from(stream: TcpStream) -> Self {
        Self::Tcp(stream)
    }
}

impl From<TlsStream> for TakStream {
    fn from(stream: TlsStream) -> Self {
        Self::Tls(stream)
    }
}

fn resolve_address(server: &TakServer) -> Result<SocketAddr, String> {
    server
        .address()
        .to_socket_addrs()
        .map_err(|error| format!("resolve {} failed: {error}", server.address()))?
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
    let pem = certificate_material(server);
    let mut client_certificates = Vec::new();
    let mut private_key = None;
    for (label, der) in pem_blocks(&pem) {
        match label.as_str() {
            "CERTIFICATE" => {
                let certificate = CertificateDer::from(der);
                let _ = roots.add(certificate.clone());
                client_certificates.push(certificate);
            }
            "PRIVATE KEY" => {
                private_key = Some(PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(der)))
            }
            "RSA PRIVATE KEY" => {
                private_key = Some(PrivateKeyDer::Pkcs1(PrivatePkcs1KeyDer::from(der)))
            }
            "EC PRIVATE KEY" => {
                private_key = Some(PrivateKeyDer::Sec1(PrivateSec1KeyDer::from(der)))
            }
            _ => {}
        }
    }
    let builder = rustls::ClientConfig::builder().with_root_certificates(roots);
    match (client_certificates.is_empty(), private_key) {
        (false, Some(key)) => builder
            .with_client_auth_cert(client_certificates, key)
            .map_err(|error| format!("invalid TAK client certificate: {error}")),
        (true, None) | (false, None) => Ok(builder.with_no_client_auth()),
        (true, Some(_)) => {
            Err("TAK package contains a private key but no client certificate".to_owned())
        }
    }
}

fn certificate_material(server: &TakServer) -> Vec<u8> {
    let Some(package) = &server.certificate_package else {
        return Vec::new();
    };
    if package
        .windows(b"-----BEGIN ".len())
        .any(|window| window == b"-----BEGIN ")
    {
        return package.clone();
    }
    let Ok(mut archive) = zip::ZipArchive::new(std::io::Cursor::new(package)) else {
        return Vec::new();
    };
    let mut material = Vec::new();
    for index in 0..archive.len() {
        let Ok(file) = archive.by_index(index) else {
            continue;
        };
        let name = file.name().to_ascii_lowercase();
        if !(name.ends_with(".pem") || name.ends_with(".crt") || name.ends_with(".cer")) {
            continue;
        }
        let mut contents = Vec::new();
        if file
            .take(8 * 1024 * 1024 + 1)
            .read_to_end(&mut contents)
            .is_ok()
            && contents.len() <= 8 * 1024 * 1024
        {
            material.extend_from_slice(&contents);
            material.push(b'\n');
        }
    }
    material
}

fn pem_blocks(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Vec::new();
    };
    let mut blocks = Vec::new();
    let mut remaining = text;
    while let Some(begin) = remaining.find("-----BEGIN ") {
        remaining = &remaining[begin + "-----BEGIN ".len()..];
        let Some(label_end) = remaining.find("-----") else {
            break;
        };
        let label = remaining[..label_end].to_owned();
        remaining = &remaining[label_end + "-----".len()..];
        let end_marker = format!("-----END {label}-----");
        let Some(end) = remaining.find(&end_marker) else {
            break;
        };
        let encoded: String = remaining[..end]
            .chars()
            .filter(|value| !value.is_ascii_whitespace())
            .collect();
        if let Ok(der) = base64::engine::general_purpose::STANDARD.decode(encoded) {
            blocks.push((label, der));
        }
        remaining = &remaining[end + end_marker.len()..];
    }
    blocks
}

fn run_quic(
    server: &TakServer,
    dispatcher: &DispatcherHandle,
    stop: &Arc<AtomicBool>,
    connected: &Arc<AtomicBool>,
    outbound_rx: &Receiver<String>,
) -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("create QUIC runtime failed: {error}"))?;
    let result = runtime.block_on(run_quic_async(
        server,
        dispatcher,
        stop,
        connected,
        outbound_rx,
    ));
    connected.store(false, Ordering::SeqCst);
    result
}

async fn run_quic_async(
    server: &TakServer,
    dispatcher: &DispatcherHandle,
    stop: &Arc<AtomicBool>,
    connected: &Arc<AtomicBool>,
    outbound_rx: &Receiver<String>,
) -> Result<(), String> {
    let address = resolve_address(server)?;
    let mut endpoint = quinn::Endpoint::client(
        "[::]:0"
            .parse()
            .map_err(|error| format!("QUIC bind address failed: {error}"))?,
    )
    .map_err(|error| format!("QUIC endpoint failed: {error}"))?;
    let config = tls_config(server)?;
    let quic_config = quinn::crypto::rustls::QuicClientConfig::try_from(Arc::new(config))
        .map_err(|error| format!("QUIC TLS setup failed: {error:?}"))?;
    endpoint.set_default_client_config(quinn::ClientConfig::new(Arc::new(quic_config)));
    let connection = endpoint
        .connect(address, &server.host)
        .map_err(|error| format!("QUIC connect setup failed: {error}"))?
        .await
        .map_err(|error| format!("QUIC connect failed: {error}"))?;
    connected.store(true, Ordering::SeqCst);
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
        while let Ok(cot) = outbound_rx.try_recv() {
            send.write_all(cot.as_bytes())
                .await
                .map_err(|error| format!("QUIC CoT send failed: {error}"))?;
            send.flush()
                .await
                .map_err(|error| format!("QUIC CoT flush failed: {error}"))?;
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
        dispatch_complete_events(&mut buffer, server, dispatcher)?;
    }
}

fn sleep_or_stop(stop: &Arc<AtomicBool>, duration: Duration) {
    let started = std::time::Instant::now();
    while started.elapsed() < duration && !stop.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(100));
    }
}
