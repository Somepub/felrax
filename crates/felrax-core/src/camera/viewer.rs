//! Viewer handling for Felrax core camera.

use crate::camera::RgbaFrame;
use crate::camera::decode::decode_loop;
use crate::camera::transport::StreamReceiver;
use crossbeam_channel::{Receiver, bounded};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::thread::JoinHandle;

const NAL_QUEUE_CAPACITY: usize = 32;
const FRAME_QUEUE_CAPACITY: usize = 3;

pub struct StreamViewer {
    pub frame_rx: Receiver<RgbaFrame>,
    running: Arc<AtomicBool>,
    pub label: String,
    transport_thread: Option<JoinHandle<()>>,
    decoder_thread: Option<JoinHandle<()>>,
}
impl StreamViewer {
    pub fn start(transport: Box<dyn StreamReceiver>, sender_uid: &str) -> Self {
        let (nal_tx, nal_rx) = bounded::<Vec<u8>>(NAL_QUEUE_CAPACITY);
        let (frame_tx, frame_rx) = bounded::<RgbaFrame>(FRAME_QUEUE_CAPACITY);
        let running = Arc::new(AtomicBool::new(true));
        let label = transport.label().to_string();
        let transport_rx = nal_rx.clone();
        let transport_running = running.clone();
        let transport_thread = std::thread::spawn(move || {
            transport.run(nal_tx, transport_rx, transport_running);
        });
        let st = running.clone();
        let uid = sender_uid.to_string();
        let decoder_frame_rx = frame_rx.clone();
        let decoder_thread =
            std::thread::spawn(move || decode_loop(nal_rx, frame_tx, decoder_frame_rx, &uid, st));
        Self {
            frame_rx,
            running,
            label,
            transport_thread: Some(transport_thread),
            decoder_thread: Some(decoder_thread),
        }
    }
    pub fn stop(&self) {
        self.running
            .store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

impl Drop for StreamViewer {
    fn drop(&mut self) {
        self.stop();
        if let Some(thread) = self.transport_thread.take() {
            let _ = thread.join();
        }
        if let Some(thread) = self.decoder_thread.take() {
            let _ = std::thread::Builder::new()
                .name("camera-decoder-reaper".to_owned())
                .spawn(move || {
                    let _ = thread.join();
                });
        }
    }
}
