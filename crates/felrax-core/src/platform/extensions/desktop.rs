use log::error;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::OnceLock,
};

use crate::platform::extensions::Extension;

struct RunningPlugin {
    child: Child,
}

#[derive(Debug, Serialize, Deserialize)]
struct PluginMetadata {
    id: String,
    name: String,
    version: String,
}

static RUNNING: OnceLock<RwLock<HashMap<String, RunningPlugin>>> = OnceLock::new();

fn running() -> &'static RwLock<HashMap<String, RunningPlugin>> {
    RUNNING.get_or_init(|| RwLock::new(HashMap::new()))
}

fn is_plugin_binary(path: &Path) -> bool {
    #[cfg(target_os = "windows")]
    {
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("exe") || e.eq_ignore_ascii_case("dll"))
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
}

// Currently only supporting executables, but its possible to support
// script languages as well like Python, Node.
pub fn discover() -> Vec<Extension> {
    let mut out = Vec::new();
    #[cfg(debug_assertions)]
    let plugins_root: PathBuf = std::env::var_os("FELRAX_PLUGINS")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
            manifest_dir
                .parent()
                .and_then(|p| p.parent())
                .expect("failed to locate workspace root from CARGO_MANIFEST_DIR")
                .join("desktop")
                .join("_plugins")
        });
    #[cfg(not(debug_assertions))]
    let plugins_root = PathBuf::from("plugins");

    let Ok(dir_iter) = fs::read_dir(&plugins_root) else {
        return out;
    };

    for entry in dir_iter.flatten() {
        let plugin_dir = entry.path();
        if !plugin_dir.is_dir() {
            error!("Not a directory: {}", plugin_dir.display());
            continue;
        }

        let meta_path = plugin_dir.join("meta.json");
        let meta_bytes = match fs::read(&meta_path) {
            Ok(v) => v,
            Err(_) => {
                error!("Failed to read plugin metadata: {}", meta_path.display());
                continue;
            }
        };

        let meta: PluginMetadata = match serde_json::from_slice(&meta_bytes) {
            Ok(v) => v,
            Err(e) => {
                error!(
                    "Failed to parse plugin metadata: {}, {:?}",
                    meta_path.display(),
                    e
                );
                continue;
            }
        };

        let mut binary_path = None;

        let Ok(files) = fs::read_dir(&plugin_dir) else {
            continue;
        };

        for f in files.flatten() {
            let p = f.path();
            if p.is_file() && is_plugin_binary(&p) {
                binary_path = Some(p);
                break;
            }
        }

        let Some(binary_path) = binary_path else {
            continue;
        };

        out.push(Extension {
            id: meta.id,
            name: meta.name,
            version: meta.version,
            path: binary_path.to_string_lossy().to_string(),
        });
    }

    out
}

pub fn start(extension: &Extension) -> bool {
    if running().read().contains_key(&extension.id) {
        return true;
    }

    let child = match Command::new(&extension.path).spawn() {
        Ok(c) => c,
        Err(_) => return false,
    };

    running()
        .write()
        .insert(extension.id.clone(), RunningPlugin { child });

    true
}

pub fn stop(extension: &Extension) -> bool {
    let mut map = running().write();
    let Some(mut rp) = map.remove(&extension.id) else {
        return false;
    };

    let _ = rp.child.kill();
    let _ = rp.child.wait();
    true
}

pub fn is_running(id: &str) -> bool {
    running().read().contains_key(id)
}
