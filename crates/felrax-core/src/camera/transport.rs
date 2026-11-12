//! Transport integration for Felrax core camera.

use crossbeam_channel::{Receiver, Sender};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

pub trait StreamReceiver: Send + 'static {
    fn run(
        self: Box<Self>,
        nal_tx: Sender<Vec<u8>>,
        nal_rx: Receiver<Vec<u8>>,
        keep_running: Arc<AtomicBool>,
    );

    fn label(&self) -> &str {
        "stream"
    }
}
