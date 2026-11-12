//! Desktop handling for platform plugins.

use crate::{
    platform::{
        ipc::IPC_NAMESPACE_ENV,
        plugins::{BackendPluginStatus, InstalledPlugin},
        try_get_platform_context,
    },
    plugin::PLUGIN_API_VERSION,
};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::{Child, Command},
};

struct RunningPlugin {
    child: Child,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PluginMetadata {
    id: String,
    name: String,
    version: String,
    #[serde(default = "default_api_version")]
    api_version: u32,
    #[serde(default)]
    capabilities: Vec<String>,
    #[serde(default)]
    development: bool,
}

pub struct DesktopPluginRegistry {
    running: RwLock<HashMap<String, RunningPlugin>>,
}

pub type DesktopPluginRegistryHandle = std::sync::Arc<DesktopPluginRegistry>;

fn default_api_version() -> u32 {
    PLUGIN_API_VERSION
}

impl DesktopPluginRegistry {
    pub fn new() -> Self {
        Self {
            running: RwLock::new(HashMap::new()),
        }
    }

    pub fn init(&self) -> Result<(), String> {
        Ok(())
    }

    fn running(&self) -> &RwLock<HashMap<String, RunningPlugin>> {
        &self.running
    }
}

impl Default for DesktopPluginRegistry {
    fn default() -> Self {
        Self::new()
    }
}

fn is_plugin_binary(path: &Path) -> bool {
    #[cfg(target_os = "windows")]
    {
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("exe"))
            .unwrap_or(false)
    }

    #[cfg(target_os = "linux")]
    {
        use is_executable::IsExecutable;

        if path.extension().is_some() {
            return false;
        }

        path.is_executable()
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = path;
        false
    }
}

pub fn discover() -> Vec<InstalledPlugin> {
    let mut out = Vec::new();

    let plugins_root = plugins_root();

    let Ok(dir_iter) = fs::read_dir(&plugins_root) else {
        return out;
    };

    for entry in dir_iter.flatten() {
        let plugin_dir = entry.path();

        if !plugin_dir.is_dir() {
            log::error!("Not a directory: {}", plugin_dir.display());
            continue;
        }

        let meta_path = plugin_dir.join("meta.json");

        let meta_bytes = match fs::read(&meta_path) {
            Ok(v) => v,
            Err(e) => {
                log::error!(
                    "Failed to read plugin metadata: {}, {:?}",
                    meta_path.display(),
                    e
                );
                continue;
            }
        };

        let meta: PluginMetadata = match serde_json::from_slice(&meta_bytes) {
            Ok(v) => v,
            Err(e) => {
                log::error!(
                    "Failed to parse plugin metadata: {}, {:?}",
                    meta_path.display(),
                    e
                );
                continue;
            }
        };

        let binary_path = match find_plugin_binary(&plugin_dir) {
            Some(v) => v,
            None => continue,
        };

        out.push(InstalledPlugin {
            id: meta.id,
            name: meta.name,
            version: meta.version,
            api_version: meta.api_version,
            capabilities: meta.capabilities,
            development: cfg!(debug_assertions) && meta.development,
            path: binary_path.to_string_lossy().to_string(),
        });
    }

    out
}

fn find_plugin_binary(plugin_dir: &Path) -> Option<PathBuf> {
    let files = fs::read_dir(plugin_dir).ok()?;

    for file in files.flatten() {
        let path = file.path();

        if path.is_file() && is_plugin_binary(&path) {
            return Some(path);
        }
    }

    None
}

pub fn start(
    registry: &DesktopPluginRegistry,
    plugin: &InstalledPlugin,
    token: &str,
) -> Result<(), String> {
    match status(registry, &plugin.id) {
        BackendPluginStatus::Alive => return Ok(()),
        BackendPluginStatus::Crashed(_) => {
            registry.running().write().remove(&plugin.id);
        }
        BackendPluginStatus::Stopped => {}
    }

    let ipc_namespace = try_get_platform_context()
        .map(|context| context.ipc_namespace.clone())
        .unwrap_or_else(|| "default".to_owned());
    let child = match Command::new(&plugin.path)
        .env("FELRAX_PLUGIN_ID", &plugin.id)
        .env("FELRAX_PLUGIN_TOKEN", token)
        .env(IPC_NAMESPACE_ENV, ipc_namespace)
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            log::error!(
                "Failed to start plugin {} at {}: {:?}",
                plugin.id,
                plugin.path,
                e
            );
            return Err(format!(
                "failed to start plugin {} at {}: {e}",
                plugin.id, plugin.path
            ));
        }
    };

    registry
        .running()
        .write()
        .insert(plugin.id.clone(), RunningPlugin { child });

    Ok(())
}

pub fn stop(registry: &DesktopPluginRegistry, plugin: &InstalledPlugin) -> Result<(), String> {
    let mut map = registry.running().write();

    let Some(running_plugin) = map.get_mut(&plugin.id) else {
        return Ok(());
    };

    if running_plugin
        .child
        .try_wait()
        .map_err(|error| format!("failed to inspect plugin {}: {error}", plugin.id))?
        .is_none()
    {
        running_plugin
            .child
            .kill()
            .map_err(|error| format!("failed to stop plugin {}: {error}", plugin.id))?;
        running_plugin
            .child
            .wait()
            .map_err(|error| format!("failed to reap plugin {}: {error}", plugin.id))?;
    }

    map.remove(&plugin.id);
    Ok(())
}

pub fn status(registry: &DesktopPluginRegistry, id: &str) -> BackendPluginStatus {
    let mut processes = registry.running().write();
    let Some(plugin) = processes.get_mut(id) else {
        return BackendPluginStatus::Stopped;
    };

    match plugin.child.try_wait() {
        Ok(None) => BackendPluginStatus::Alive,
        Ok(Some(exit)) => BackendPluginStatus::Crashed(match exit.code() {
            Some(code) => format!("process exited with code {code}"),
            None => "process terminated without an exit code".to_owned(),
        }),
        Err(error) => BackendPluginStatus::Crashed(format!("process status failed: {error}")),
    }
}

pub fn uninstall(plugin: &InstalledPlugin) -> Result<(), String> {
    let root = plugins_root()
        .canonicalize()
        .map_err(|error| format!("failed to resolve plugins directory: {error}"))?;
    let binary = PathBuf::from(&plugin.path)
        .canonicalize()
        .map_err(|error| format!("failed to resolve plugin binary: {error}"))?;
    let directory = binary
        .parent()
        .ok_or_else(|| "plugin binary has no parent directory".to_owned())?
        .to_path_buf();

    if directory.parent() != Some(root.as_path()) {
        return Err(format!(
            "refusing to uninstall plugin outside {}",
            root.display()
        ));
    }
    let metadata = fs::symlink_metadata(&directory)
        .map_err(|error| format!("failed to inspect plugin directory: {error}"))?;
    if metadata.file_type().is_symlink() || is_reparse_point(&metadata) {
        return Err("refusing to uninstall a linked plugin directory".to_owned());
    }

    fs::remove_dir_all(&directory)
        .map_err(|error| format!("failed to remove {}: {error}", directory.display()))
}

#[cfg(target_os = "windows")]
fn is_reparse_point(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(target_os = "windows"))]
fn is_reparse_point(_metadata: &fs::Metadata) -> bool {
    false
}

fn plugins_root() -> PathBuf {
    #[cfg(debug_assertions)]
    {
        std::env::var_os("FELRAX_PLUGINS")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
                manifest_dir
                    .parent()
                    .and_then(|p| p.parent())
                    .map(|root| root.join("desktop").join(".dev").join("plugins"))
                    .unwrap_or_else(|| manifest_dir.join("desktop").join(".dev").join("plugins"))
            })
    }

    #[cfg(not(debug_assertions))]
    {
        PathBuf::from("plugins")
    }
}
