#![cfg(windows)]

use super::frame::{read_frame, write_frame};
use crate::plugin::bus::PluginBus;

use crossbeam_channel::{Sender, unbounded};
use log::debug;
use named_pipe::{ConnectingServer, PipeOptions, PipeServer, wait};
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

pub fn run_host_ipc(bus: Arc<PluginBus>) -> io::Result<()> {
    let clients: Arc<Mutex<Vec<ClientHandle>>> = Arc::new(Mutex::new(Vec::new()));

    debug!("IPC HOST starting");

    {
        let bus = bus.clone();
        let clients = clients.clone();
        thread::spawn(move || {
            loop {
                if let Some(evt_bytes) = bus.try_poll_event_bytes() {
                    let mut frame = Vec::with_capacity(1 + evt_bytes.len());
                    frame.push(0x02);
                    frame.extend_from_slice(&evt_bytes);

                    let snapshot = {
                        let g = clients.lock().unwrap();
                        g.clone()
                    };

                    for c in snapshot {
                        let _ = c.tx.send(frame.clone());
                    }
                } else {
                    thread::sleep(Duration::from_millis(5));
                }
            }
        });
    }

    let pipe_name = r"\\.\pipe\felrax_bus";

    let mut opts = PipeOptions::new(pipe_name);
    opts.first(true);

    let mut listeners: Vec<ConnectingServer> = opts.multiple(4)?;

    opts.first(false);

    let mut next_id: ClientId = 1;

    loop {
        debug!("IPC HOST waiting for client...");

        let which = wait(&listeners)?;
        let connecting = listeners.remove(which);
        let server = connecting.wait()?;

        debug!("IPC HOST client connected");

        listeners.push(opts.single()?);

        let client_id = next_id;
        next_id += 1;

        let bus = bus.clone();
        let clients = clients.clone();
        thread::spawn(move || {
            handle_client(client_id, server, bus, clients);
        });
    }
}

fn handle_client(
    client_id: ClientId,
    mut pipe: PipeServer,
    bus: Arc<PluginBus>,
    clients: Arc<Mutex<Vec<ClientHandle>>>,
) {
    debug!("IPC HOST handle_client {}", client_id);

    let (tx, rx) = unbounded::<Vec<u8>>();

    {
        let mut g = clients.lock().unwrap();
        g.push(ClientHandle { id: client_id, tx });
    }

    pipe.set_read_timeout(Some(Duration::from_millis(10)));

    loop {
        while let Ok(frame) = rx.try_recv() {
            if write_frame(&mut pipe, &frame).is_err() {
                break;
            }
        }

        let frame = match read_frame(&mut pipe) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::TimedOut => continue,
            Err(_) => break,
        };

        if frame.is_empty() || frame[0] != 0x00 {
            continue;
        }

        let ack_bytes = bus.submit_message(&frame[1..]);

        let mut out = Vec::with_capacity(1 + ack_bytes.len());
        out.push(0x01);
        out.extend_from_slice(&ack_bytes);

        if write_frame(&mut pipe, &out).is_err() {
            break;
        }
    }

    let mut g = clients.lock().unwrap();
    g.retain(|c| c.id != client_id);
    debug!("IPC HOST {} disconnected", client_id);
}
