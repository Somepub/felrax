use felrax_core::network::{bus::NetworkBus, monitor::NetworkIngressSource};
use std::{
    ffi::c_void,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
};

static NEXT_TRANSPORT_ID: AtomicU64 = AtomicU64::new(10_000);

#[derive(Clone)]
pub struct DesktopTransportSession {
    network: Arc<NetworkBus>,
    connected: Arc<AtomicBool>,
    generation: Arc<AtomicU64>,
}

impl DesktopTransportSession {
    pub fn receive(&self, envelope: &[u8], source: NetworkIngressSource) {
        self.network.receive_bytes(envelope, source);
    }

    pub fn connected(&self) {
        if !self.connected.swap(true, Ordering::SeqCst) {
            let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
            log::info!("Host transport connected generation={generation}");
        }
    }

    pub fn disconnected(&self, detail: &str) {
        if self.connected.swap(false, Ordering::SeqCst) {
            log::warn!("Host transport disconnected: {detail}");
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DesktopTransportStatus {
    pub connected: bool,
    pub generation: u64,
}

pub trait DesktopTransport: Send + Sync + 'static {
    fn id(&self) -> &str;
    fn start(self: Arc<Self>, session: DesktopTransportSession) -> Result<(), String>;
    fn send(&self, envelope: &[u8]) -> Result<(), String>;
    fn stop(&self);
}

pub type DesktopTransportSendCallback =
    unsafe extern "C" fn(context: *mut c_void, data: *const u8, len: usize) -> bool;
pub type DesktopTransportStopCallback = unsafe extern "C" fn(context: *mut c_void);

pub struct CallbackDesktopTransport {
    id: String,
    context: usize,
    send: DesktopTransportSendCallback,
    stop: Option<DesktopTransportStopCallback>,
}

impl CallbackDesktopTransport {
    pub fn new(
        id: impl Into<String>,
        context: *mut c_void,
        send: DesktopTransportSendCallback,
        stop: Option<DesktopTransportStopCallback>,
    ) -> Self {
        Self {
            id: id.into(),
            context: context as usize,
            send,
            stop,
        }
    }
}

impl DesktopTransport for CallbackDesktopTransport {
    fn id(&self) -> &str {
        &self.id
    }

    fn start(self: Arc<Self>, session: DesktopTransportSession) -> Result<(), String> {
        session.connected();
        Ok(())
    }

    fn send(&self, envelope: &[u8]) -> Result<(), String> {
        let accepted = unsafe {
            (self.send)(
                self.context as *mut c_void,
                envelope.as_ptr(),
                envelope.len(),
            )
        };
        accepted
            .then_some(())
            .ok_or_else(|| format!("transport {} rejected the envelope", self.id))
    }

    fn stop(&self) {
        if let Some(stop) = self.stop {
            unsafe { stop(self.context as *mut c_void) };
        }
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
    use super::*;
    use felrax_core::{
        felrax_message::{Envelope, MlsMessageKind, MlsPayload, Version, envelope},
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
            body: Some(envelope::Body::Mls(MlsPayload {
                kind: MlsMessageKind::MlsApplication as i32,
                epoch: 1,
                message: vec![1, 2, 3],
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
        assert_eq!(network.try_recv_inbound(), Some(inbound));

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
