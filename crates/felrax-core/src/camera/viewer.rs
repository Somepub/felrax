use crate::camera::RgbaFrame;
use crate::camera::decode::decode_loop;
use crate::camera::transport::StreamReceiver;
use crossbeam_channel::{Receiver, bounded};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
pub struct StreamViewer {
    pub frame_rx: Receiver<RgbaFrame>,
    running: Arc<AtomicBool>,
    pub label: String,
}
impl StreamViewer {
    pub fn start(transport: Box<dyn StreamReceiver>, sender_uid: &str) -> Self {
        let (nal_tx, nal_rx) = bounded::<Vec<u8>>(256);
        let (frame_tx, frame_rx) = bounded::<RgbaFrame>(240);
        let running = Arc::new(AtomicBool::new(true));
        let label = transport.label().to_string();
        transport.start(nal_tx, running.clone());
        let st = running.clone();
        let uid = sender_uid.to_string();
        std::thread::spawn(move || decode_loop(nal_rx, frame_tx, &uid, st));
        Self {
            frame_rx,
            running,
            label,
        }
    }
    pub fn stop(&self) {
        self.running
            .store(false, std::sync::atomic::Ordering::SeqCst);
    }
}
