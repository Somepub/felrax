//! Linux host handling for IPC transport.

use crate::platform::ipc::linux_socket::SocketStream;
use crate::plugin::PluginHost;
use std::io;
use std::os::unix::net::UnixListener;
use std::sync::Arc;
use std::thread;

pub fn run_host_ipc(plugins: Arc<PluginHost>, endpoint: &str) -> io::Result<()> {
    let _ = std::fs::remove_file(endpoint);
    let listener = UnixListener::bind(endpoint)?;
    log::debug!("IPC HOST starting on {endpoint}");
    let mut next_id = 1u64;
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                log::debug!("IPC HOST client connected");
                let client_id = next_id;
                next_id += 1;
                let reader = SocketStream::new(stream.try_clone()?);
                let writer = SocketStream::new(stream);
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
            Err(error) => log::warn!("IPC HOST accept error: {}", error),
        }
    }
    Ok(())
}

fn is_expected_disconnect(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::BrokenPipe
            | io::ErrorKind::UnexpectedEof
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::NotConnected
    )
}
