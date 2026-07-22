use crate::network::bus::NetworkBus;
use crate::platform::ipc::{PIPE_PATH, win_pipe};

use super::frame::{read_frame, write_frame};
use crossbeam_channel::{Sender, unbounded};
use log::{debug, warn};
use std::io;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

type ClientId = u64;

#[derive(Clone)]
struct ClientHandle {
    id: ClientId,
    tx: Sender<Vec<u8>>,
}

// Windows host-side IPC server for plugins via \\.\pipe\felrax_bus.
// Accepts clients, runs per-client read/write loops, and returns ACKs for commands.
// Broadcasts host events to all connected clients via a shared client list.
pub fn run_host_ipc(bus: Arc<NetworkBus>) -> io::Result<()> {
    let clients: Arc<Mutex<Vec<ClientHandle>>> = Arc::new(Mutex::new(Vec::new()));

    debug!("IPC HOST starting");

    {
        let bus = bus.clone();
        let clients = clients.clone();
        thread::Builder::new()
            .name("ipc-host-broadcaster".into())
            .spawn(move || {
                loop {
                    if let Some(evt_bytes) = bus.try_recv_outbound_bytes() {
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

    let server = win_pipe::PipeServer::new(PIPE_PATH);
    let mut next_id: ClientId = 1;

    loop {
        debug!("IPC HOST waiting for client...");
        let (reader, writer) = server.accept()?;
        debug!("IPC HOST client connected");

        let client_id = next_id;
        next_id += 1;

        let bus = bus.clone();
        let clients = clients.clone();
        thread::Builder::new()
            .name(format!("ipc-host-client-{}", client_id))
            .spawn(move || handle_client(client_id, reader, writer, bus, clients))
            .expect("failed to spawn client handler");
    }
}

fn handle_client(
    client_id: ClientId,
    reader: win_pipe::PipeReader,
    writer: win_pipe::PipeWriter,
    bus: Arc<NetworkBus>,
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
    mut reader: win_pipe::PipeReader,
    bus: Arc<NetworkBus>,
    ack_tx: Sender<Vec<u8>>,
) {
    debug!("host read_loop {} started", client_id);
    loop {
        let frame = match read_frame(&mut reader) {
            Ok(f) => f,
            Err(e) => {
                if is_expected_disconnect(&e) {
                    debug!("host read_loop {}: client disconnected", client_id);
                } else {
                    warn!("host read_loop {}: {}", client_id, e);
                }
                break;
            }
        };
        if frame.is_empty() || frame[0] != 0x00 {
            continue;
        }

        let ack_bytes = bus.receive_bytes(&frame[1..]);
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
