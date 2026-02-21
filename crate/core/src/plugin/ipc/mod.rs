#[cfg(not(target_os = "android"))]
use std::sync::Arc;

#[cfg(not(target_os = "android"))]
use crate::plugin::bus::PluginBus;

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

#[cfg(not(target_os = "android"))]
pub fn run_host_ipc(bus: Arc<PluginBus>) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        return win_host::run_host_ipc(bus);
    }

    #[cfg(target_os = "linux")]
    {
        return linux_host::run_host_ipc(bus);
    }

    #[allow(unreachable_code)]
    Ok(())
}

#[cfg(not(target_os = "android"))]
pub struct ClientInner {
    #[cfg(target_os = "windows")]
    imp: win_client::ClientImpl,
    #[cfg(target_os = "linux")]
    imp: linux_client::ClientImpl,
}

#[cfg(not(target_os = "android"))]
impl ClientInner {
    pub fn connect(endpoint: Option<&str>) -> std::io::Result<Self> {
        #[cfg(target_os = "windows")]
        {
            return Ok(Self {
                imp: win_client::ClientImpl::connect(endpoint)?,
            });
        }
        #[cfg(target_os = "linux")]
        {
            return Ok(Self {
                imp: linux_client::ClientImpl::connect(endpoint)?,
            });
        }
        #[allow(unreachable_code)]
        Err(std::io::Error::new(
            std::io::ErrorKind::Other,
            "unsupported platform",
        ))
    }

    pub fn send_command(&mut self, bytes: &[u8]) -> std::io::Result<Vec<u8>> {
        self.imp.send_command(bytes)?;
        self.imp.wait_for_ack()
    }

    pub fn poll_event(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        self.imp.poll_event()
    }
}
