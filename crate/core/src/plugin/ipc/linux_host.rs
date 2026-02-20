use std::io;
use std::os::unix::net::UnixListener;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, unbounded};
use log::{debug, warn};

use crate::plugin::bus::PluginBus;
use crate::plugin::ipc::linux_socket::SocketStream;
use super::frame::{read_frame, write_frame};

type ClientId = u64;

#[derive(Clone)]
struct ClientHandle {
    id: ClientId,
    tx: Sender<Vec<u8>>,
}

const DEFAULT_SOCKET_PATH: &str = "/tmp/felrax_bus.sock";

pub fn run_host_ipc(bus: Arc<PluginBus>) -> io::Result<()> {
    let socket_path = std::env::var("FELRAX_SOCKET")
        .unwrap_or_else(|_| DEFAULT_SOCKET_PATH.to_string());

    let _ = std::fs::remove_file(&socket_path);

    let listener = UnixListener::bind(&socket_path)?;
    let clients: Arc<Mutex<Vec<ClientHandle>>> = Arc::new(Mutex::new(Vec::new()));

    debug!("IPC HOST starting on {}", socket_path);

    {
        let bus = bus.clone();
        let clients = clients.clone();
        thread::Builder::new()
            .name("ipc-host-broadcaster".into())
            .spawn(move || {
                loop {
                    if let Some(evt_bytes) = bus.try_poll_event_bytes() {
                        let mut frame = Vec::with_capacity(1 + evt_bytes.len());
                        frame.push(0x02);
                        frame.extend_from_slice(&evt_bytes);

                        let snapshot = clients.lock().unwrap().clone();
                        for c in snapshot {
                            let _ = c.tx.send(frame.clone());
                        }
                    } else {
                        thread::sleep(Duration::from_millis(5));
                    }
                }
            })
            .expect("failed to spawn ipc-host-broadcaster");
    }

    let mut next_id: ClientId = 1;

    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                debug!("IPC HOST client connected");
                let client_id = next_id;
                next_id += 1;

                let reader = SocketStream::new(stream.try_clone()?);
                let writer = SocketStream::new(stream);

                let bus = bus.clone();
                let clients = clients.clone();
                thread::Builder::new()
                    .name(format!("ipc-host-client-{}", client_id))
                    .spawn(move || handle_client(client_id, reader, writer, bus, clients))
                    .expect("failed to spawn client handler");
            }
            Err(e) => {
                warn!("IPC HOST accept error: {}", e);
            }
        }
    }

    Ok(())
}

fn handle_client(
    client_id: ClientId,
    reader: SocketStream,
    writer: SocketStream,
    bus: Arc<PluginBus>,
    clients: Arc<Mutex<Vec<ClientHandle>>>,
) {
    debug!("IPC HOST handle_client {}", client_id);

    let (tx, rx) = unbounded::<Vec<u8>>();
    clients.lock().unwrap().push(ClientHandle {
        id: client_id,
        tx: tx.clone(),
    });

    let writer_handle = thread::Builder::new()
        .name(format!("ipc-host-writer-{}", client_id))
        .spawn(move || host_write_loop(client_id, writer, rx))
        .expect("failed to spawn host writer");

    host_read_loop(client_id, reader, bus, tx);

    clients.lock().unwrap().retain(|c| c.id != client_id);
    let _ = writer_handle.join();
    debug!("IPC HOST {} disconnected", client_id);
}

fn host_read_loop(
    client_id: ClientId,
    mut reader: SocketStream,
    bus: Arc<PluginBus>,
    ack_tx: Sender<Vec<u8>>,
) {
    debug!("host read_loop {} started", client_id);
    loop {
        let frame = match read_frame(&mut reader) {
            Ok(f) => f,
            Err(e) => {
                warn!("host read_loop {}: {}", client_id, e);
                break;
            }
        };
        if frame.is_empty() || frame[0] != 0x00 {
            continue;
        }

        let ack_bytes = bus.submit_message(&frame[1..]);
        let mut out = Vec::with_capacity(1 + ack_bytes.len());
        out.push(0x01);
        out.extend_from_slice(&ack_bytes);

        if ack_tx.send(out).is_err() {
            warn!("host read_loop {}: writer channel closed", client_id);
            break;
        }
    }
    debug!("host read_loop {} exited", client_id);
}

fn host_write_loop(
    client_id: ClientId,
    mut writer: SocketStream,
    rx: Receiver<Vec<u8>>,
) {
    debug!("host write_loop {} started", client_id);
    loop {
        match rx.recv() {
            Ok(frame) => {
                if let Err(e) = write_frame(&mut writer, &frame) {
                    warn!("host write_loop {}: {}", client_id, e);
                    break;
                }
            }
            Err(_) => {
                debug!("host write_loop {}: channel closed", client_id);
                break;
            }
        }
    }
    debug!("host write_loop {} exited", client_id);
}
