#[cfg(any(target_os = "windows", target_os = "linux"))]
use std::sync::Arc;

#[cfg(any(target_os = "windows", target_os = "linux"))]
use crate::plugin::PluginHost;

pub mod frame;

#[cfg(target_os = "windows")]
pub mod win_pipe;

#[cfg(target_os = "windows")]
pub mod win_host;

#[cfg(target_os = "windows")]
pub mod win_client;

#[cfg(target_os = "linux")]
pub mod linux_socket;

#[cfg(target_os = "linux")]
pub mod linux_client;

#[cfg(target_os = "linux")]
pub mod linux_host;

#[cfg(target_os = "android")]
pub mod android;

// Add /run/socket for prod?
#[cfg(target_os = "linux")]
const SOCKET_PATH: &str = "/tmp/felrax_bus.sock";

#[cfg(target_os = "windows")]
const PIPE_PATH: &str = r"\\.\pipe\felrax_bus";

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub fn run_host_ipc(plugins: Arc<PluginHost>) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        return win_host::run_host_ipc(plugins);
    }

    #[cfg(target_os = "linux")]
    {
        return linux_host::run_host_ipc(plugins);
    }

    #[allow(unreachable_code)]
    Ok(())
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub struct ClientInner {
    #[cfg(target_os = "windows")]
    imp: win_client::ClientImpl,
    #[cfg(target_os = "linux")]
    imp: linux_client::ClientImpl,
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
impl ClientInner {
    pub fn connect() -> std::io::Result<Self> {
        #[cfg(target_os = "windows")]
        {
            return Ok(Self {
                imp: win_client::ClientImpl::connect()?,
            });
        }

        #[cfg(target_os = "linux")]
        {
            return Ok(Self {
                imp: linux_client::ClientImpl::connect()?,
            });
        }

        #[allow(unreachable_code)]
        Err(std::io::Error::new(
            std::io::ErrorKind::Other,
            "unsupported platform",
        ))
    }

    pub fn send_plugin_request(&mut self, bytes: &[u8]) -> std::io::Result<Vec<u8>> {
        self.imp.send_plugin_request(bytes)
    }

    pub fn poll_plugin_event(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        self.imp.poll_plugin_event()
    }

    pub fn wait_plugin_event(
        &mut self,
        timeout: std::time::Duration,
    ) -> std::io::Result<Option<Vec<u8>>> {
        self.imp.wait_plugin_event(timeout)
    }
}
