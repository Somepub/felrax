use crossbeam_channel::Sender;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

pub trait StreamReceiver: Send + 'static {
    fn start(self: Box<Self>, nal_tx: Sender<Vec<u8>>, keep_running: Arc<AtomicBool>);

    fn label(&self) -> &str {
        "stream"
    }
}
