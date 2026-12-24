//! Viewer handling for Felrax core camera.

use crate::camera::StreamReceiver;
use crate::camera::decode::decode_loop;
use crate::camera::{RgbaFrame, VideoCodec};
use crossbeam_channel::{Receiver, bounded};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::thread::JoinHandle;

const NAL_QUEUE_CAPACITY: usize = 32;
const FRAME_QUEUE_CAPACITY: usize = 3;

#[derive(Clone, Debug, Default)]
pub enum StreamTransportState {
    #[default]
    Starting,
    Connecting,
    Connected,
    WaitingForKeyframe,
    Receiving,
    Reconnecting(String),
    Failed(String),
    Stopped,
}

pub(crate) fn set_transport_state(
    state: &Arc<Mutex<StreamTransportState>>,
    next: StreamTransportState,
) {
    if let Ok(mut current) = state.lock() {
        *current = next;
    }
}

pub struct StreamViewer {
    pub frame_rx: Receiver<RgbaFrame>,
    running: Arc<AtomicBool>,
    pub label: String,
    decoder_error: Arc<Mutex<Option<String>>>,
    transport_state: Arc<Mutex<StreamTransportState>>,
    transport_thread: Option<JoinHandle<()>>,
    decoder_thread: Option<JoinHandle<()>>,
}
impl StreamViewer {
    pub fn start(transport: Box<dyn StreamReceiver>, sender_uid: &str, codec: VideoCodec) -> Self {
        let (nal_tx, nal_rx) = bounded::<Vec<u8>>(NAL_QUEUE_CAPACITY);
        let (frame_tx, frame_rx) = bounded::<RgbaFrame>(FRAME_QUEUE_CAPACITY);
        let running = Arc::new(AtomicBool::new(true));
        let label = transport.label().to_string();
        let transport_rx = nal_rx.clone();
        let transport_running = running.clone();
        let transport_finished = running.clone();
        let transport_state = Arc::new(Mutex::new(StreamTransportState::Starting));
        let transport_state_thread = transport_state.clone();
        let transport_thread = std::thread::spawn(move || {
            transport.run(
                nal_tx,
                transport_rx,
                transport_running.clone(),
                transport_state_thread.clone(),
            );
            if !transport_running.load(std::sync::atomic::Ordering::Acquire) {
                set_transport_state(&transport_state_thread, StreamTransportState::Stopped);
            } else if let Ok(mut current) = transport_state_thread.lock()
                && !matches!(
                    &*current,
                    StreamTransportState::Failed(_) | StreamTransportState::Reconnecting(_)
                )
            {
                *current =
                    StreamTransportState::Failed("transport stopped unexpectedly".to_owned());
            }
            transport_finished.store(false, std::sync::atomic::Ordering::Release);
        });
        let st = running.clone();
        let uid = sender_uid.to_string();
        let decoder_frame_rx = frame_rx.clone();
        let decoder_running = running.clone();
        let decoder_error = Arc::new(Mutex::new(None));
        let decoder_error_slot = decoder_error.clone();
        let decoder_thread = std::thread::spawn(move || {
            if let Err(error) = decode_loop(nal_rx, frame_tx, decoder_frame_rx, &uid, st, codec) {
                log::error!("[{uid}] video decoder unavailable: {error}");
                if let Ok(mut current) = decoder_error_slot.lock() {
                    *current = Some(error);
                }
            }
            decoder_running.store(false, std::sync::atomic::Ordering::Release);
        });
        Self {
            frame_rx,
            running,
            label,
            decoder_error,
            transport_state,
            transport_thread: Some(transport_thread),
            decoder_thread: Some(decoder_thread),
        }
    }
    pub fn stop(&self) {
        self.running
            .store(false, std::sync::atomic::Ordering::SeqCst);
        set_transport_state(&self.transport_state, StreamTransportState::Stopped);
    }

    pub fn is_running(&self) -> bool {
        self.running.load(std::sync::atomic::Ordering::Acquire)
    }

    pub fn decoder_error(&self) -> Option<String> {
        self.decoder_error
            .lock()
            .ok()
            .and_then(|error| error.clone())
    }

    pub fn transport_state(&self) -> StreamTransportState {
        self.transport_state
            .lock()
            .map(|state| state.clone())
            .unwrap_or(StreamTransportState::Stopped)
    }
}

impl Drop for StreamViewer {
    fn drop(&mut self) {
        self.stop();
        let transport = self.transport_thread.take();
        let decoder = self.decoder_thread.take();
        if transport.is_some() || decoder.is_some() {
            let _ = std::thread::Builder::new()
                .name("camera-viewer-reaper".to_owned())
                .spawn(move || {
                    if let Some(thread) = transport {
                        let _ = thread.join();
                    }
                    if let Some(thread) = decoder {
                        let _ = thread.join();
                    }
                });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Arc, AtomicBool, Mutex, StreamTransportState, StreamViewer, bounded};
    use std::time::Duration;

    #[test]
    fn dropping_a_viewer_does_not_wait_for_transport() {
        let (release_tx, release_rx) = bounded::<()>(1);
        let transport_thread = std::thread::spawn(move || {
            let _ = release_rx.recv();
        });
        let (_, frame_rx) = bounded(1);
        let viewer = StreamViewer {
            frame_rx,
            running: Arc::new(AtomicBool::new(true)),
            label: String::new(),
            decoder_error: Arc::new(Mutex::new(None)),
            transport_state: Arc::new(Mutex::new(StreamTransportState::Starting)),
            transport_thread: Some(transport_thread),
            decoder_thread: None,
        };
        let (dropped_tx, dropped_rx) = bounded(1);
        let dropper = std::thread::spawn(move || {
            drop(viewer);
            let _ = dropped_tx.send(());
        });
        let dropped_without_waiting = dropped_rx.recv_timeout(Duration::from_secs(2)).is_ok();
        let _ = release_tx.send(());
        dropper.join().unwrap();
        assert!(dropped_without_waiting);
    }
}
