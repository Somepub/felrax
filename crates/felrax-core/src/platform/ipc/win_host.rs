use crate::platform::ipc::{PIPE_PATH, win_pipe};
use crate::plugin::{PluginHost, PluginResponseEnvelope};

use super::frame::{read_frame, write_frame};
use crossbeam_channel::{Sender, unbounded};
use std::io;
use std::sync::{Arc, Mutex};
use std::thread;
use web_time::Duration;

type ClientId = u64;

#[derive(Clone)]
struct ClientHandle {
    id: ClientId,
    tx: Sender<Vec<u8>>,
    plugin_sessions: Arc<Mutex<Vec<u64>>>,
}

// Windows host-side IPC server for plugins via \\.\pipe\felrax_bus.
// Accepts clients, runs per-client read/write loops, and returns ACKs for commands.
// Broadcasts host events to all connected clients via a shared client list.
pub fn run_host_ipc(plugins: Arc<PluginHost>) -> io::Result<()> {
    let clients: Arc<Mutex<Vec<ClientHandle>>> = Arc::new(Mutex::new(Vec::new()));

    log::debug!("IPC HOST starting");

    {
        let clients = clients.clone();
        let plugins = plugins.clone();
        thread::Builder::new()
            .name("ipc-host-plugin-events".into())
            .spawn(move || {
                loop {
                    let snapshot = clients.lock().unwrap().clone();
                    for client in snapshot {
                        let sessions = client.plugin_sessions.lock().unwrap().clone();
                        for session_id in sessions {
                            while let Some(event) = plugins.poll_json(session_id) {
                                let mut frame = Vec::with_capacity(1 + event.len());
                                frame.push(0x12);
                                frame.extend_from_slice(&event);
                                if client.tx.send(frame).is_err() {
                                    break;
                                }
                            }
                        }
                    }
                    thread::sleep(Duration::from_millis(10));
                }
            })
            .expect("failed to spawn ipc-host-plugin-events");
    }

    let server = win_pipe::PipeServer::new(PIPE_PATH);
    let mut next_id: ClientId = 1;

    loop {
        log::debug!("IPC HOST waiting for client...");
        let (reader, writer) = server.accept()?;
        log::debug!("IPC HOST client connected");

        let client_id = next_id;
        next_id += 1;

        let plugins = plugins.clone();
        let clients = clients.clone();
        thread::Builder::new()
            .name(format!("ipc-host-client-{}", client_id))
            .spawn(move || handle_client(client_id, reader, writer, plugins, clients))
            .expect("failed to spawn client handler");
    }
}

fn handle_client(
    client_id: ClientId,
    reader: win_pipe::PipeReader,
    writer: win_pipe::PipeWriter,
    plugins: Arc<PluginHost>,
    clients: Arc<Mutex<Vec<ClientHandle>>>,
) {
    log::debug!("IPC HOST handle_client {}", client_id);

    let (tx, rx) = unbounded::<Vec<u8>>();
    let plugin_sessions = Arc::new(Mutex::new(Vec::new()));
    clients.lock().unwrap().push(ClientHandle {
        id: client_id,
        tx: tx.clone(),
        plugin_sessions: plugin_sessions.clone(),
    });

    let writer_handle = thread::Builder::new()
        .name(format!("ipc-host-writer-{}", client_id))
        .spawn(move || host_write_loop(client_id, writer, rx))
        .expect("failed to spawn host writer");

    host_read_loop(
        client_id,
        reader,
        plugins.clone(),
        plugin_sessions.clone(),
        tx,
    );

    for session_id in plugin_sessions.lock().unwrap().drain(..) {
        plugins.disconnect(session_id);
    }

    clients.lock().unwrap().retain(|c| c.id != client_id);
    let _ = writer_handle.join();
    log::debug!("IPC HOST {} disconnected", client_id);
}

fn host_read_loop(
    client_id: ClientId,
    mut reader: win_pipe::PipeReader,
    plugins: Arc<PluginHost>,
    plugin_sessions: Arc<Mutex<Vec<u64>>>,
    ack_tx: Sender<Vec<u8>>,
) {
    log::debug!("host read_loop {} started", client_id);
    loop {
        let frame = match read_frame(&mut reader) {
            Ok(f) => f,
            Err(e) => {
                if is_expected_disconnect(&e) {
                    log::debug!("host read_loop {}: client disconnected", client_id);
                } else {
                    log::warn!("host read_loop {}: {}", client_id, e);
                }
                break;
            }
        };
        if frame.is_empty() {
            continue;
        }

        let out = match frame[0] {
            0x10 => {
                let response = plugins.handle_json(&frame[1..]);
                if let Ok(response) = serde_json::from_slice::<PluginResponseEnvelope>(&response)
                    && let Some(session_id) = response.session_id
                    && !plugin_sessions.lock().unwrap().contains(&session_id)
                {
                    plugin_sessions.lock().unwrap().push(session_id);
                }
                let mut out = Vec::with_capacity(1 + response.len());
                out.push(0x11);
                out.extend_from_slice(&response);
                out
            }
            _ => continue,
        };

        if ack_tx.send(out).is_err() {
            log::warn!("host read_loop {}: writer channel closed", client_id);
            break;
        }
    }
    log::debug!("host read_loop {} exited", client_id);
}

fn is_expected_disconnect(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::BrokenPipe
            | io::ErrorKind::UnexpectedEof
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::NotConnected
    ) || matches!(error.raw_os_error(), Some(109 | 232 | 233))
}

fn host_write_loop(
    client_id: ClientId,
    mut writer: win_pipe::PipeWriter,
    rx: crossbeam_channel::Receiver<Vec<u8>>,
) {
    log::debug!("host write_loop {} started", client_id);
    loop {
        match rx.recv() {
            Ok(frame) => {
                if let Err(e) = write_frame(&mut writer, &frame) {
                    log::warn!("host write_loop {}: {}", client_id, e);
                    break;
                }
            }
            Err(_) => {
                log::debug!("host write_loop {}: channel closed", client_id);
                break;
            }
        }
    }
    log::debug!("host write_loop {} exited", client_id);
}
