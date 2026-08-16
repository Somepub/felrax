use crate::platform::ipc::SOCKET_PATH;
use crate::platform::ipc::linux_socket::SocketStream;
use crate::plugin::{PluginHost, PluginResponseEnvelope};

use super::frame::{read_frame, write_frame};
use crossbeam_channel::{Receiver, Sender, unbounded};
use std::io;
use std::os::unix::net::UnixListener;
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

pub fn run_host_ipc(plugins: Arc<PluginHost>) -> io::Result<()> {
    let _ = std::fs::remove_file(&SOCKET_PATH);

    let listener = UnixListener::bind(&SOCKET_PATH)?;
    let clients: Arc<Mutex<Vec<ClientHandle>>> = Arc::new(Mutex::new(Vec::new()));

    log::debug!("IPC HOST starting on {}", SOCKET_PATH);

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

    let mut next_id: ClientId = 1;

    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                log::debug!("IPC HOST client connected");
                let client_id = next_id;
                next_id += 1;

                let reader = SocketStream::new(stream.try_clone()?);
                let writer = SocketStream::new(stream);

                let clients = clients.clone();
                let plugins = plugins.clone();
                thread::Builder::new()
                    .name(format!("ipc-host-client-{}", client_id))
                    .spawn(move || handle_client(client_id, reader, writer, plugins, clients))
                    .expect("failed to spawn client handler");
            }
            Err(e) => {
                log::warn!("IPC HOST accept error: {}", e);
            }
        }
    }

    Ok(())
}

fn handle_client(
    client_id: ClientId,
    reader: SocketStream,
    writer: SocketStream,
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
    mut reader: SocketStream,
    plugins: Arc<PluginHost>,
    plugin_sessions: Arc<Mutex<Vec<u64>>>,
    ack_tx: Sender<Vec<u8>>,
) {
    log::debug!("host read_loop {} started", client_id);
    loop {
        let frame = match read_frame(&mut reader) {
            Ok(f) => f,
            Err(e) => {
                log::warn!("host read_loop {}: {}", client_id, e);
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

fn host_write_loop(client_id: ClientId, mut writer: SocketStream, rx: Receiver<Vec<u8>>) {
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
