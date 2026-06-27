use crossbeam_channel::Sender;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

pub trait StreamReceiver: Send + 'static {
    fn start(self: Box<Self>, nal_tx: Sender<Vec<u8>>, keep_running: Arc<AtomicBool>);

    fn label(&self) -> &str {
        "stream"
    }
}
