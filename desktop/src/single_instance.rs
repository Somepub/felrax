//! Single-instance application coordination in the Felrax desktop app.

use std::{
    io::{self, Read, Write},
    net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

const FIRST_EPHEMERAL_PORT: u16 = 49_152;
const EPHEMERAL_PORT_COUNT: usize = 16_384;
const PORTS_TO_PROBE: usize = 256;
const ACTIVATE_REQUEST: &[u8] = b"FELRAX_ACTIVATE_V1\n";
const ACTIVATE_RESPONSE: &[u8] = b"OK\n";
const SOCKET_TIMEOUT: Duration = Duration::from_secs(1);
const SERVER_POLL_INTERVAL: Duration = Duration::from_millis(50);

pub(crate) struct SingleInstance {
    stopping: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl SingleInstance {
    pub(crate) fn acquire(data_dir: &Path) -> io::Result<Option<Self>> {
        let first_port = preferred_port_index(data_dir);

        for offset in 0..PORTS_TO_PROBE {
            let port_index = (first_port + offset) % EPHEMERAL_PORT_COUNT;
            let address = SocketAddr::V4(SocketAddrV4::new(
                Ipv4Addr::LOCALHOST,
                FIRST_EPHEMERAL_PORT + port_index as u16,
            ));

            match TcpListener::bind(address) {
                Ok(listener) => return Self::start_server(listener).map(Some),
                Err(error) if error.kind() == io::ErrorKind::AddrInUse => {
                    if request_existing_instance(address)? {
                        return Ok(None);
                    }
                }
                Err(error) => return Err(error),
            }
        }

        Err(io::Error::new(
            io::ErrorKind::AddrNotAvailable,
            "could not find an available local port for the Felrax instance guard",
        ))
    }

    fn start_server(listener: TcpListener) -> io::Result<Self> {
        listener.set_nonblocking(true)?;
        let stopping = Arc::new(AtomicBool::new(false));
        let worker_stopping = stopping.clone();
        let worker = thread::Builder::new()
            .name("felrax-single-instance".to_owned())
            .spawn(move || {
                while !worker_stopping.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((stream, _)) => handle_activation(stream),
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                            thread::sleep(SERVER_POLL_INTERVAL);
                        }
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                        Err(error) => {
                            log::warn!("Felrax instance listener error: {error}");
                            thread::sleep(SERVER_POLL_INTERVAL);
                        }
                    }
                }
            })?;

        Ok(Self {
            stopping,
            worker: Some(worker),
        })
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn request_existing_instance(address: SocketAddr) -> io::Result<bool> {
    let Ok(mut stream) = TcpStream::connect_timeout(&address, SOCKET_TIMEOUT) else {
        return Ok(false);
    };
    stream.set_read_timeout(Some(SOCKET_TIMEOUT))?;
    stream.set_write_timeout(Some(SOCKET_TIMEOUT))?;

    if stream.write_all(ACTIVATE_REQUEST).is_err() {
        return Ok(false);
    }

    let mut response = [0; ACTIVATE_RESPONSE.len()];
    Ok(stream.read_exact(&mut response).is_ok() && response == ACTIVATE_RESPONSE)
}

fn handle_activation(mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(SOCKET_TIMEOUT));
    let _ = stream.set_write_timeout(Some(SOCKET_TIMEOUT));

    let mut request = [0; ACTIVATE_REQUEST.len()];
    if stream.read_exact(&mut request).is_ok() && request == ACTIVATE_REQUEST {
        felrax_egui::request_show_main_window();
        let _ = stream.write_all(ACTIVATE_RESPONSE);
    }
}

fn preferred_port_index(data_dir: &Path) -> usize {
    let mut hash = 0xcbf29ce484222325_u64;
    for byte in data_dir.to_string_lossy().bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    (hash as usize) % EPHEMERAL_PORT_COUNT
}
