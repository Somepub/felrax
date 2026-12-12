//! Transport integration for the desktop SDK.

use felrax_core::{
    felrax_message::{Envelope, envelope::Body},
    network::{bus::NetworkBus, monitor::NetworkIngressSource},
};
use parking_lot::Mutex;
use prost::Message as _;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
};

static NEXT_TRANSPORT_ID: AtomicU64 = AtomicU64::new(10_000);

#[derive(Clone)]
/// Callbacks and state shared with one running desktop transport.
pub struct DesktopTransportSession {
    network: Arc<NetworkBus>,
    connected: Arc<AtomicBool>,
    generation: Arc<AtomicU64>,
}

impl DesktopTransportSession {
    /// Deliver an encoded inbound envelope. Returns whether the runtime accepted it.
    pub fn receive(&self, envelope: &[u8], source: NetworkIngressSource) -> bool {
        let ack = self.network.receive_bytes(envelope, source);
        Envelope::decode(ack.as_slice())
            .ok()
            .and_then(|envelope| envelope.body)
            .is_some_and(|body| matches!(body, Body::Ack(ack) if ack.ok))
    }

    /// Report retained-history replay progress to the runtime.
    pub fn report_replay_status(&self, active: bool, scanned: u64, total: u64) {
        self.network.report_replay_status(active, scanned, total);
    }

    /// Report replay progress with the server's total history count.
    pub fn report_replay_status_with_server_total(
        &self,
        active: bool,
        scanned: u64,
        total: u64,
        server_total: u64,
    ) {
        self.network
            .report_replay_status_with_server_total(active, scanned, total, server_total);
    }

    /// Mark the transport connected and advance its connection generation when needed.
    pub fn connected(&self) {
        if !self.connected.swap(true, Ordering::SeqCst) {
            let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
            log::info!("Host transport connected generation={generation}");
        }
    }

    /// Mark the transport disconnected and record the reason in the host log.
    pub fn disconnected(&self, detail: &str) {
        if self.connected.swap(false, Ordering::SeqCst) {
            log::warn!("Host transport disconnected: {detail}");
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Current connection state of a desktop transport.
pub struct DesktopTransportStatus {
    /// Whether the transport currently has a live connection.
    pub connected: bool,
    /// Increments each time the transport establishes a new connection.
    pub generation: u64,
}

/// Interface implemented by a transport supplied by the desktop host.
pub trait DesktopTransport: Send + Sync + 'static {
    /// Return a stable identifier used in logs and transport status.
    fn id(&self) -> &str;
    /// Start the transport and retain the session for inbound callbacks.
    fn start(self: Arc<Self>, session: DesktopTransportSession) -> Result<(), String>;
    /// Send one encoded outbound envelope.
    fn send(&self, envelope: &[u8]) -> Result<(), String>;
    /// Stop the transport and release its resources.
    fn stop(&self);
}

const HOST_OUTBOUND_CAPACITY: usize = 1_024;

/// A transport implementation that queues outbound messages for its host.
pub struct HostTransport {
    id: String,
    state: Arc<HostTransportState>,
}

struct HostTransportState {
    outbound_tx: crossbeam_channel::Sender<Vec<u8>>,
    outbound_rx: crossbeam_channel::Receiver<Vec<u8>>,
    session: Mutex<Option<DesktopTransportSession>>,
}

#[derive(Clone)]
/// Host-side receiver and connection status handle for [`HostTransport`].
pub struct HostTransportHandle {
    state: Arc<HostTransportState>,
}

impl HostTransport {
    /// Create a host transport and the handle used to receive its outbound messages.
    pub fn new(id: impl Into<String>) -> (Self, HostTransportHandle) {
        let (outbound_tx, outbound_rx) = crossbeam_channel::bounded(HOST_OUTBOUND_CAPACITY);
        let state = Arc::new(HostTransportState {
            outbound_tx,
            outbound_rx,
            session: Mutex::new(None),
        });
        (
            Self {
                id: id.into(),
                state: state.clone(),
            },
            HostTransportHandle { state },
        )
    }
}

impl HostTransportHandle {
    /// Wait for an outbound envelope until `timeout` expires.
    pub fn wait_outbound(&self, timeout: std::time::Duration) -> Option<Vec<u8>> {
        self.state.outbound_rx.recv_timeout(timeout).ok()
    }

    /// Report the connection state of the host-managed transport.
    pub fn set_connected(&self, connected: bool, detail: &str) {
        let Some(session) = self.state.session.lock().as_ref().cloned() else {
            return;
        };
        if connected {
            session.connected();
        } else {
            session.disconnected(detail);
        }
    }
}

impl DesktopTransport for HostTransport {
    fn id(&self) -> &str {
        &self.id
    }

    fn start(self: Arc<Self>, session: DesktopTransportSession) -> Result<(), String> {
        *self.state.session.lock() = Some(session);
        Ok(())
    }

    fn send(&self, envelope: &[u8]) -> Result<(), String> {
        self.state
            .outbound_tx
            .try_send(envelope.to_vec())
            .map_err(|error| format!("host transport {} outbound queue full: {error}", self.id))
    }

    fn stop(&self) {
        self.state.session.lock().take();
    }
}

pub(crate) struct DesktopTransportBinding {
    network: Arc<NetworkBus>,
    transport_id: u64,
    transport: Arc<dyn DesktopTransport>,
    connected: Arc<AtomicBool>,
    generation: Arc<AtomicU64>,
    stopped: Arc<AtomicBool>,
}

impl DesktopTransportBinding {
    pub(crate) fn start(
        network: Arc<NetworkBus>,
        transport: Box<dyn DesktopTransport>,
    ) -> Result<Self, String> {
        let transport: Arc<dyn DesktopTransport> = Arc::from(transport);
        let transport_id = NEXT_TRANSPORT_ID.fetch_add(1, Ordering::Relaxed);
        let outbound = network.register_transport(transport_id);
        let connected = Arc::new(AtomicBool::new(false));
        let generation = Arc::new(AtomicU64::new(0));
        let stopped = Arc::new(AtomicBool::new(false));
        let session = DesktopTransportSession {
            network: network.clone(),
            connected: connected.clone(),
            generation: generation.clone(),
        };
        if let Err(error) = transport.clone().start(session) {
            network.unregister_transport(transport_id);
            return Err(error);
        }

        let sender_transport = transport.clone();
        let sender_stopped = stopped.clone();
        let thread_name = format!("felrax-transport-tx-{}", transport.id());
        if let Err(error) = thread::Builder::new().name(thread_name).spawn(move || {
            while !sender_stopped.load(Ordering::SeqCst) {
                let bytes = match outbound.recv() {
                    Ok(bytes) => bytes,
                    Err(_) => return,
                };
                if let Err(error) = sender_transport.send(&bytes) {
                    log::warn!(
                        "Host transport send failed id={}: {error}",
                        sender_transport.id()
                    );
                }
            }
        }) {
            network.unregister_transport(transport_id);
            transport.stop();
            return Err(format!("failed to start host transport sender: {error}"));
        }

        log::info!("Host transport attached id={}", transport.id());
        Ok(Self {
            network,
            transport_id,
            transport,
            connected,
            generation,
            stopped,
        })
    }

    pub(crate) fn status(&self) -> DesktopTransportStatus {
        DesktopTransportStatus {
            connected: self.connected.load(Ordering::SeqCst),
            generation: self.generation.load(Ordering::SeqCst),
        }
    }

    pub(crate) fn stop(&self) {
        if self.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        self.network.unregister_transport(self.transport_id);
        self.transport.stop();
        self.connected.store(false, Ordering::SeqCst);
        log::info!("Host transport detached id={}", self.transport.id());
    }
}

impl Drop for DesktopTransportBinding {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Arc, AtomicBool, DesktopTransport, DesktopTransportBinding, DesktopTransportSession,
        DesktopTransportStatus, NetworkBus, NetworkIngressSource, Ordering, thread,
    };
    use felrax_core::{
        felrax_message::{Envelope, StaticGroupPayload, Version, envelope},
        group::encode_group_id,
    };
    use parking_lot::Mutex;
    use prost::Message as _;
    use std::time::{Duration, Instant};

    #[derive(Default)]
    struct TestTransport {
        sent: Mutex<Vec<Vec<u8>>>,
        session: Mutex<Option<DesktopTransportSession>>,
        stopped: AtomicBool,
    }

    impl DesktopTransport for TestTransport {
        fn id(&self) -> &str {
            "test"
        }

        fn start(self: Arc<Self>, session: DesktopTransportSession) -> Result<(), String> {
            session.connected();
            *self.session.lock() = Some(session);
            Ok(())
        }

        fn send(&self, envelope: &[u8]) -> Result<(), String> {
            self.sent.lock().push(envelope.to_vec());
            Ok(())
        }

        fn stop(&self) {
            self.stopped.store(true, Ordering::SeqCst);
        }
    }

    fn envelope(uid: &[u8]) -> Envelope {
        Envelope {
            version: Version::Version1 as i32,
            transport_uid: uid.to_vec(),
            group_id: encode_group_id(7),
            body: Some(envelope::Body::StaticGroup(StaticGroupPayload {
                ciphertext: vec![1, 2, 3],
                ..Default::default()
            })),
        }
    }

    #[test]
    fn host_transport_moves_exact_envelopes_in_both_directions() {
        let network = Arc::new(NetworkBus::new());
        let transport = Arc::new(TestTransport::default());
        let binding = DesktopTransportBinding::start(
            network.clone(),
            Box::new(TestTransportProxy(transport.clone())),
        )
        .unwrap();
        assert_eq!(
            binding.status(),
            DesktopTransportStatus {
                connected: true,
                generation: 1,
            }
        );

        let outbound = envelope(b"outbound");
        network.send_envelope(outbound.clone());
        let deadline = Instant::now() + Duration::from_secs(1);
        while transport.sent.lock().is_empty() && Instant::now() < deadline {
            thread::yield_now();
        }
        assert_eq!(transport.sent.lock()[0], outbound.encode_to_vec());

        let inbound = envelope(b"inbound");
        transport
            .session
            .lock()
            .as_ref()
            .unwrap()
            .receive(&inbound.encode_to_vec(), NetworkIngressSource::Stream);
        assert_eq!(
            network.try_recv_inbound().map(|queued| queued.envelope),
            Some(inbound)
        );

        binding.stop();
        assert!(transport.stopped.load(Ordering::SeqCst));
    }

    struct TestTransportProxy(Arc<TestTransport>);

    impl DesktopTransport for TestTransportProxy {
        fn id(&self) -> &str {
            self.0.id()
        }

        fn start(self: Arc<Self>, session: DesktopTransportSession) -> Result<(), String> {
            self.0.clone().start(session)
        }

        fn send(&self, envelope: &[u8]) -> Result<(), String> {
            self.0.send(envelope)
        }

        fn stop(&self) {
            self.0.stop()
        }
    }
}
