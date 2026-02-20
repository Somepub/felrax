use std::collections::VecDeque;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{os::unix::net::UnixStream, thread};

use crossbeam_channel::{Receiver, Sender, unbounded};
use log::{debug, warn};

use crate::plugin::ipc::linux_socket::SocketStream;

use super::frame::{read_frame, write_frame};

const DEFAULT_SOCKET_PATH: &str = "/tmp/felrax_bus.sock";

pub struct ClientImpl {
    write_tx: Sender<Vec<u8>>,
    queued_events: Arc<Mutex<VecDeque<Vec<u8>>>>,
    ack_rx: Receiver<Vec<u8>>,
    disconnected: Arc<AtomicBool>,
}

impl ClientImpl {
    pub fn connect(endpoint: Option<&str>) -> io::Result<Self> {
        let socket_path = endpoint.unwrap_or(DEFAULT_SOCKET_PATH);

        let stream = Self::connect_with_retry(socket_path, Duration::from_secs(5))?;
        let reader = SocketStream::new(stream.try_clone()?);
        let writer = SocketStream::new(stream);

        let queued_events = Arc::new(Mutex::new(VecDeque::new()));
        let disconnected = Arc::new(AtomicBool::new(false));
        let (ack_tx, ack_rx) = unbounded::<Vec<u8>>();
        let (write_tx, write_rx) = unbounded::<Vec<u8>>();

        {
            let queued_events = queued_events.clone();
            let disconnected = disconnected.clone();
            thread::Builder::new()
                .name("ipc-client-reader".into())
                .spawn(move || read_loop(reader, queued_events, ack_tx, disconnected))
                .expect("failed to spawn ipc-client-reader");
        }

        thread::Builder::new()
            .name("ipc-client-writer".into())
            .spawn(move || write_loop(writer, write_rx))
            .expect("failed to spawn ipc-client-writer");

        Ok(Self {
            write_tx,
            queued_events,
            ack_rx,
            disconnected,
        })
    }

    fn connect_with_retry(socket_path: &str, timeout: Duration) -> io::Result<UnixStream> {
        let start = Instant::now();
        let mut last_error;

        loop {
            match UnixStream::connect(socket_path) {
                Ok(stream) => {
                    debug!("Connected to socket: {}", socket_path);
                    return Ok(stream);
                }
                Err(e) => {
                    last_error = e;
                    if start.elapsed() >= timeout {
                        break;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            }
        }

        if last_error.kind() == io::ErrorKind::NotFound {
            Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("socket not found: {} - is the host running?", socket_path)
            ))
        } else if last_error.kind() == io::ErrorKind::ConnectionRefused {
            Err(io::Error::new(
                io::ErrorKind::ConnectionRefused,
                format!("connection refused: {} - is the host running?", socket_path)
            ))
        } else {
            Err(last_error)
        }
    }

    pub fn send_command(&mut self, bytes: &[u8]) -> io::Result<()> {
        debug!("send_command ({} bytes)", bytes.len());
        let mut frame = Vec::with_capacity(1 + bytes.len());
        frame.push(0x00);
        frame.extend_from_slice(bytes);
        self.write_tx
            .send(frame)
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "writer thread dead"))
    }

    pub fn wait_for_ack(&mut self) -> io::Result<Vec<u8>> {
        if self.disconnected.load(Ordering::SeqCst) {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "disconnected"));
        }

        self.ack_rx
            .recv_timeout(Duration::from_secs(2))
            .map_err(|_| {
                if self.disconnected.load(Ordering::SeqCst) {
                    io::Error::new(io::ErrorKind::BrokenPipe, "disconnected")
                } else {
                    io::Error::new(io::ErrorKind::TimedOut, "timeout waiting for ack")
                }
            })
    }

    pub fn poll_event(&mut self) -> io::Result<Option<Vec<u8>>> {
        if self.disconnected.load(Ordering::SeqCst) {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "disconnected"));
        }
        Ok(self.queued_events.lock().unwrap().pop_front())
    }
}

fn read_loop(
    mut reader: SocketStream,
    queued_events: Arc<Mutex<VecDeque<Vec<u8>>>>,
    ack_tx: Sender<Vec<u8>>,
    disconnected: Arc<AtomicBool>,
) {
    debug!("client read_loop started");
    loop {
        match read_frame(&mut reader) {
            Ok(frame) if frame.is_empty() => continue,
            Ok(frame) => match frame[0] {
                0x01 => {
                    debug!("read_loop: ACK ({} bytes)", frame.len() - 1);
                    let _ = ack_tx.send(frame[1..].to_vec());
                }
                0x02 => {
                    debug!("read_loop: EVENT ({} bytes)", frame.len() - 1);
                    queued_events.lock().unwrap().push_back(frame[1..].to_vec());
                }
                tag => warn!("read_loop: unknown tag 0x{:02x}", tag),
            },
            Err(e) => {
                warn!("client read_loop error: {}", e);
                break;
            }
        }
    }
    disconnected.store(true, Ordering::SeqCst);
    warn!("client read_loop exited");
}

fn write_loop(mut writer: SocketStream, write_rx: Receiver<Vec<u8>>) {
    debug!("client write_loop started");
    loop {
        match write_rx.recv() {
            Ok(frame) => {
                if let Err(e) = write_frame(&mut writer, &frame) {
                    warn!("client write_loop error: {}", e);
                    break;
                }
            }
            Err(_) => {
                debug!("client write_loop: channel closed");
                break;
            }
        }
    }
    warn!("client write_loop exited");
}
