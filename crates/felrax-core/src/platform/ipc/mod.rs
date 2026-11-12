//! Local IPC framing and platform client or host implementations.

#[cfg(any(target_os = "windows", target_os = "linux"))]
use std::sync::Arc;

#[cfg(any(target_os = "windows", target_os = "linux"))]
use crate::plugin::PluginHost;

pub mod frame;

#[cfg(any(target_os = "windows", target_os = "linux"))]
mod host_common;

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

pub const IPC_NAMESPACE_ENV: &str = "FELRAX_IPC_NAMESPACE";

#[cfg(any(target_os = "windows", target_os = "linux"))]
fn endpoint(namespace: &str) -> std::io::Result<String> {
    if !namespace
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "IPC namespace may only contain ASCII letters, numbers, '-' and '_'",
        ));
    }
    let suffix = match namespace {
        "" | "default" => String::new(),
        value => format!("_{value}"),
    };

    #[cfg(target_os = "windows")]
    return Ok(format!(r"\\.\pipe\felrax_bus{suffix}"));

    #[cfg(target_os = "linux")]
    return Ok(format!("/tmp/felrax_bus{suffix}.sock"));

    #[allow(unreachable_code)]
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "IPC endpoint is unavailable on this platform",
    ))
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub fn run_host_ipc(plugins: Arc<PluginHost>, namespace: &str) -> std::io::Result<()> {
    let endpoint = endpoint(namespace)?;
    #[cfg(target_os = "windows")]
    {
        return win_host::run_host_ipc(plugins, &endpoint);
    }

    #[cfg(target_os = "linux")]
    {
        return linux_host::run_host_ipc(plugins, &endpoint);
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
        let namespace = std::env::var(IPC_NAMESPACE_ENV).unwrap_or_else(|_| "default".to_owned());
        let endpoint = endpoint(&namespace)?;
        #[cfg(target_os = "windows")]
        {
            return Ok(Self {
                imp: win_client::ClientImpl::connect(&endpoint)?,
            });
        }

        #[cfg(target_os = "linux")]
        {
            return Ok(Self {
                imp: linux_client::ClientImpl::connect(&endpoint)?,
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
