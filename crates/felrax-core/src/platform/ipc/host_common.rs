//! Shared IPC host behavior for IPC transport.

use super::frame::{read_frame, write_frame};
use crate::plugin::{
    PluginCommand, PluginError, PluginHost, PluginRequestEnvelope, PluginResponseEnvelope,
};
use crossbeam_channel::{Sender, bounded};
use std::io::{self, Read, Write};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::thread;

pub fn handle_client<R, W>(
    client_id: u64,
    reader: R,
    writer: W,
    plugins: Arc<PluginHost>,
    expected_disconnect: fn(&io::Error) -> bool,
) where
    R: Read + Send + 'static,
    W: Write + Send + 'static,
{
    log::debug!("IPC HOST handle_client {}", client_id);
    let (tx, rx) = bounded::<Vec<u8>>(HOST_WRITE_QUEUE_CAPACITY);
    let plugin_sessions = Arc::new(Mutex::new(Vec::new()));
    let alive = Arc::new(AtomicBool::new(true));
    let writer_handle = match thread::Builder::new()
        .name(format!("ipc-host-writer-{}", client_id))
        .spawn(move || host_write_loop(client_id, writer, rx))
    {
        Ok(handle) => handle,
        Err(error) => {
            log::error!("failed to spawn host writer for client {client_id}: {error}");
            return;
        }
    };
    host_read_loop(
        client_id,
        reader,
        plugins.clone(),
        plugin_sessions.clone(),
        tx,
        alive.clone(),
        expected_disconnect,
    );
    alive.store(false, Ordering::Release);
    for session_id in plugin_sessions
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .drain(..)
    {
        plugins.disconnect(session_id);
    }
    let _ = writer_handle.join();
    log::debug!("IPC HOST {} disconnected", client_id);
}

const HOST_WRITE_QUEUE_CAPACITY: usize = 256;

fn host_read_loop<R: Read>(
    client_id: u64,
    mut reader: R,
    plugins: Arc<PluginHost>,
    plugin_sessions: Arc<Mutex<Vec<u64>>>,
    ack_tx: Sender<Vec<u8>>,
    alive: Arc<AtomicBool>,
    expected_disconnect: fn(&io::Error) -> bool,
) {
    log::debug!("host read_loop {} started", client_id);
    loop {
        let frame = match read_frame(&mut reader) {
            Ok(frame) => frame,
            Err(error) => {
                if expected_disconnect(&error) {
                    log::debug!("host read_loop {}: client disconnected", client_id);
                } else {
                    log::warn!("host read_loop {}: {}", client_id, error);
                }
                break;
            }
        };
        if frame.is_empty() {
            continue;
        }
        let out = match frame[0] {
            0x10 => {
                let request = serde_json::from_slice::<PluginRequestEnvelope>(&frame[1..]).ok();
                let authorized = request.as_ref().is_none_or(|request| {
                    matches!(&request.command, PluginCommand::Connect { .. })
                        || request.session_id.is_some_and(|session_id| {
                            plugin_sessions
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner())
                                .contains(&session_id)
                        })
                });
                let response = if authorized {
                    plugins.handle_json(&frame[1..])
                } else {
                    let request = request.as_ref().expect("parsed request when unauthorized");
                    serde_json::to_vec(&PluginResponseEnvelope {
                        request_id: request.request_id.clone(),
                        session_id: request.session_id,
                        ok: false,
                        result: None,
                        error: Some(PluginError {
                            code: "sessionUnauthorized".to_owned(),
                            message: "plugin session belongs to another IPC connection".to_owned(),
                        }),
                    })
                    .unwrap_or_default()
                };
                let mut new_session = None;
                if let Ok(parsed) = serde_json::from_slice::<PluginResponseEnvelope>(&response)
                    && parsed.ok
                    && request.as_ref().is_some_and(|request| {
                        matches!(&request.command, PluginCommand::Connect { .. })
                    })
                    && let Some(session_id) = parsed.session_id
                    && !plugin_sessions
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .contains(&session_id)
                {
                    plugin_sessions
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .push(session_id);
                    new_session = Some(session_id);
                }
                if let Some(session_id) = new_session {
                    start_event_pump(session_id, plugins.clone(), ack_tx.clone(), alive.clone());
                }
                let mut out = Vec::with_capacity(response.len() + 1);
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

fn start_event_pump(
    session_id: u64,
    plugins: Arc<PluginHost>,
    tx: Sender<Vec<u8>>,
    alive: Arc<AtomicBool>,
) {
    if let Err(error) = thread::Builder::new()
        .name(format!("ipc-host-plugin-events-{session_id}"))
        .spawn(move || {
            while alive.load(Ordering::Acquire) && plugins.has_session(session_id) {
                let Some(event) = plugins.wait_json(session_id, std::time::Duration::from_secs(30))
                else {
                    continue;
                };
                let mut frame = Vec::with_capacity(event.len() + 1);
                frame.push(0x12);
                frame.extend_from_slice(&event);
                if tx.send(frame).is_err() {
                    return;
                }
            }
        })
    {
        log::error!("failed to spawn ipc-host-plugin-events for session {session_id}: {error}");
    }
}

fn host_write_loop<W: Write>(
    client_id: u64,
    mut writer: W,
    rx: crossbeam_channel::Receiver<Vec<u8>>,
) {
    log::debug!("host write_loop {} started", client_id);
    while let Ok(frame) = rx.recv() {
        if let Err(error) = write_frame(&mut writer, &frame) {
            log::warn!("host write_loop {}: {}", client_id, error);
            break;
        }
    }
    log::debug!("host write_loop {} exited", client_id);
}
