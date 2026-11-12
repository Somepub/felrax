//! Win host handling for IPC transport.

use crate::platform::ipc::win_pipe;
use crate::plugin::PluginHost;
use std::io;
use std::sync::Arc;
use std::thread;

pub fn run_host_ipc(plugins: Arc<PluginHost>, endpoint: &str) -> io::Result<()> {
    log::debug!("IPC HOST starting on {endpoint}");
    let server = win_pipe::PipeServer::new(endpoint);
    let mut next_id = 1u64;
    loop {
        log::debug!("IPC HOST waiting for client...");
        let (reader, writer) = server.accept()?;
        log::debug!("IPC HOST client connected");
        let client_id = next_id;
        next_id += 1;
        let plugins = plugins.clone();
        if let Err(error) = thread::Builder::new()
            .name(format!("ipc-host-client-{client_id}"))
            .spawn(move || {
                super::host_common::handle_client(
                    client_id,
                    reader,
                    writer,
                    plugins,
                    is_expected_disconnect,
                )
            })
        {
            log::error!("failed to spawn IPC client handler {client_id}: {error}");
        }
    }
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
