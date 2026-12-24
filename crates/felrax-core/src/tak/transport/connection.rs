use super::{
    io::{
        CotReadContext, connect_tcp, connect_tls, note_connection_up, read_cot_stream, run_quic,
        send_event_subscription,
    },
    manager::{QueuedCot, sleep_or_stop},
};
use crate::{
    dispatcher::{DispatcherEvent, DispatcherHandle},
    profile::{TakServer, TakServerConnectionState, TakServerProtocol, TakServerStatus},
};
use crossbeam_channel::{Receiver, Sender};
use parking_lot::RwLock;
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

pub(super) fn run_server(
    server: TakServer,
    dispatcher: DispatcherHandle,
    stop: Arc<AtomicBool>,
    connected: Arc<AtomicBool>,
    status: Arc<RwLock<HashMap<String, TakServerStatus>>>,
    delivery_ack_tx: Sender<(String, u64, bool)>,
    outbound_rx: Receiver<QueuedCot>,
) {
    let mut retry_delay = Duration::from_secs(1);
    while !stop.load(Ordering::SeqCst) {
        if let Some(current) = status.write().get_mut(&server.id) {
            current.connection = if retry_delay == Duration::from_secs(1) {
                TakServerConnectionState::Connecting
            } else {
                TakServerConnectionState::Reconnecting
            };
        }
        log::info!(
            "TAK server connecting id={} address={} protocol={}",
            server.id,
            server.address(),
            server.protocol.label()
        );
        let result = match server.protocol {
            TakServerProtocol::Tcp => connect_tcp(&server).and_then(|mut stream| {
                (|| {
                    send_event_subscription(&mut stream, &server)?;
                    note_connection_up(&status, &server.id);
                    connected.store(true, Ordering::SeqCst);
                    dispatcher.dispatch(DispatcherEvent::TakConnected {
                        server_id: server.id.clone(),
                    });
                    read_cot_stream(
                        stream,
                        CotReadContext {
                            server: &server,
                            dispatcher: &dispatcher,
                            stop: &stop,
                            delivery_ack_tx: &delivery_ack_tx,
                            outbound_rx: &outbound_rx,
                            status: &status,
                            receive_from_tak: server.receive_from_tak,
                        },
                    )
                })()
            }),
            TakServerProtocol::Ssl => connect_tls(&server).and_then(|mut stream| {
                (|| {
                    send_event_subscription(&mut stream, &server)?;
                    note_connection_up(&status, &server.id);
                    connected.store(true, Ordering::SeqCst);
                    dispatcher.dispatch(DispatcherEvent::TakConnected {
                        server_id: server.id.clone(),
                    });
                    read_cot_stream(
                        stream,
                        CotReadContext {
                            server: &server,
                            dispatcher: &dispatcher,
                            stop: &stop,
                            delivery_ack_tx: &delivery_ack_tx,
                            outbound_rx: &outbound_rx,
                            status: &status,
                            receive_from_tak: server.receive_from_tak,
                        },
                    )
                })()
            }),
            TakServerProtocol::Quic => run_quic(
                &server,
                &dispatcher,
                &stop,
                &connected,
                &status,
                &delivery_ack_tx,
                &outbound_rx,
            ),
        };
        if connected.swap(false, Ordering::SeqCst) {
            dispatcher.dispatch(DispatcherEvent::TakDisconnected {
                server_id: server.id.clone(),
            });
        }
        while let Ok(delivery) = outbound_rx.try_recv() {
            let _ = delivery_ack_tx.send((server.id.clone(), delivery.id, false));
        }
        if stop.load(Ordering::SeqCst) {
            break;
        }
        match result {
            Ok(()) => {
                if let Some(current) = status.write().get_mut(&server.id) {
                    current.last_error = Some("TAK Server closed the connection".to_owned());
                }
                log::warn!(
                    "TAK server disconnected id={} reason=connection closed",
                    server.id
                );
                retry_delay = Duration::from_secs(1);
            }
            Err(error) => {
                if let Some(current) = status.write().get_mut(&server.id) {
                    current.last_error = Some(error.clone());
                }
                log::warn!(
                    "TAK server connection failed id={} error={error}",
                    server.id
                );
            }
        }
        if let Some(current) = status.write().get_mut(&server.id) {
            current.connection = TakServerConnectionState::Reconnecting;
        }
        log::info!(
            "TAK server reconnect scheduled id={} delay_ms={}",
            server.id,
            retry_delay.as_millis()
        );
        sleep_or_stop(&stop, retry_delay);
        retry_delay = (retry_delay * 2).min(Duration::from_secs(60));
    }
    connected.store(false, Ordering::SeqCst);
    if let Some(current) = status.write().get_mut(&server.id) {
        current.connection = TakServerConnectionState::Disabled;
    }
    log::info!("TAK server worker stopped id={}", server.id);
}
