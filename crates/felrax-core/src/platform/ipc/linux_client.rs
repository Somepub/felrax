//! Linux client handling for IPC transport.

use super::frame::{read_frame, write_frame};
use crate::platform::ipc::linux_socket::SocketStream;
use crossbeam_channel::{Receiver, Sender, unbounded};
use std::collections::VecDeque;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::{os::unix::net::UnixStream, thread};
use web_time::{Duration, Instant};

pub struct ClientImpl {
    write_tx: Sender<Vec<u8>>,
    queued_plugin_events: Arc<Mutex<VecDeque<Vec<u8>>>>,
    event_ready: Arc<Condvar>,
    plugin_response_rx: Receiver<Vec<u8>>,
    disconnected: Arc<AtomicBool>,
}

impl ClientImpl {
    pub fn connect(endpoint: &str) -> io::Result<Self> {
        let stream = Self::connect_with_retry(endpoint, Duration::from_secs(5))?;
        let reader = SocketStream::new(stream.try_clone()?);
        let writer = SocketStream::new(stream);

        let queued_plugin_events = Arc::new(Mutex::new(VecDeque::new()));
        let event_ready = Arc::new(Condvar::new());
        let disconnected = Arc::new(AtomicBool::new(false));
        let (plugin_response_tx, plugin_response_rx) = unbounded::<Vec<u8>>();
        let (write_tx, write_rx) = unbounded::<Vec<u8>>();

        {
            let queued_plugin_events = queued_plugin_events.clone();
            let event_ready = event_ready.clone();
            let disconnected = disconnected.clone();
            thread::Builder::new()
                .name("ipc-client-reader".into())
                .spawn(move || {
                    read_loop(
                        reader,
                        queued_plugin_events,
                        event_ready,
                        plugin_response_tx,
                        disconnected,
                    )
                })
                .map_err(|error| {
                    io::Error::other(format!("failed to spawn ipc-client-reader: {error}"))
                })?;
        }

        thread::Builder::new()
            .name("ipc-client-writer".into())
            .spawn(move || write_loop(writer, write_rx))
            .map_err(|error| {
                io::Error::other(format!("failed to spawn ipc-client-writer: {error}"))
            })?;

        Ok(Self {
            write_tx,
            queued_plugin_events,
            event_ready,
            plugin_response_rx,
            disconnected,
        })
    }

    fn connect_with_retry(socket_path: &str, timeout: Duration) -> io::Result<UnixStream> {
        let start = Instant::now();
        let mut last_error;

        loop {
            match UnixStream::connect(socket_path) {
                Ok(stream) => {
                    log::debug!("Connected to socket: {}", socket_path);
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
                format!("socket not found: {} - is the host running?", socket_path),
            ))
        } else if last_error.kind() == io::ErrorKind::ConnectionRefused {
            Err(io::Error::new(
                io::ErrorKind::ConnectionRefused,
                format!("connection refused: {} - is the host running?", socket_path),
            ))
        } else {
            Err(last_error)
        }
    }

    pub fn send_plugin_request(&mut self, bytes: &[u8]) -> io::Result<Vec<u8>> {
        let mut frame = Vec::with_capacity(1 + bytes.len());
        frame.push(0x10);
        frame.extend_from_slice(bytes);
        self.write_tx
            .send(frame)
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "writer thread dead"))?;
        self.plugin_response_rx
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| {
                io::Error::new(
                    io::ErrorKind::TimedOut,
                    "timeout waiting for plugin response",
                )
            })
    }

    pub fn poll_plugin_event(&mut self) -> io::Result<Option<Vec<u8>>> {
        if self.disconnected.load(Ordering::SeqCst) {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "disconnected"));
        }
        Ok(self
            .queued_plugin_events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .pop_front())
    }

    pub fn wait_plugin_event(&mut self, timeout: Duration) -> io::Result<Option<Vec<u8>>> {
        if self.disconnected.load(Ordering::SeqCst) {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "disconnected"));
        }
        let mut events = self
            .queued_plugin_events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if events.is_empty() {
            let (guard, _) = self
                .event_ready
                .wait_timeout(events, timeout)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            events = guard;
        }
        Ok(events.pop_front())
    }
}

fn read_loop(
    mut reader: SocketStream,
    queued_plugin_events: Arc<Mutex<VecDeque<Vec<u8>>>>,
    event_ready: Arc<Condvar>,
    plugin_response_tx: Sender<Vec<u8>>,
    disconnected: Arc<AtomicBool>,
) {
    log::debug!("client read_loop started");
    loop {
        match read_frame(&mut reader) {
            Ok(frame) if frame.is_empty() => continue,
            Ok(frame) => match frame[0] {
                0x11 => {
                    let _ = plugin_response_tx.send(frame[1..].to_vec());
                }
                0x12 => {
                    queued_plugin_events
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .push_back(frame[1..].to_vec());
                    event_ready.notify_one();
                }
                tag => log::warn!("read_loop: unknown tag 0x{:02x}", tag),
            },
            Err(e) => {
                log::warn!("client read_loop error: {}", e);
                break;
            }
        }
    }
    disconnected.store(true, Ordering::SeqCst);
    log::warn!("client read_loop exited");
}

fn write_loop(mut writer: SocketStream, write_rx: Receiver<Vec<u8>>) {
    log::debug!("client write_loop started");
    loop {
        match write_rx.recv() {
            Ok(frame) => {
                if let Err(e) = write_frame(&mut writer, &frame) {
                    log::warn!("client write_loop error: {}", e);
                    break;
                }
            }
            Err(_) => {
                log::debug!("client write_loop: channel closed");
                break;
            }
        }
    }
    log::warn!("client write_loop exited");
}
