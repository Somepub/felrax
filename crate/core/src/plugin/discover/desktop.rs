use libloading::{Library, Symbol};
use parking_lot::RwLock;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::plugin::discover::DiscoveredPlugin;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PluginInfoFFI {
    pub id: *const std::ffi::c_char,
    pub name: *const std::ffi::c_char,
    pub version: *const std::ffi::c_char,
}

type GetInfoFn = unsafe extern "C" fn() -> PluginInfoFFI;
type StartFn = unsafe extern "C" fn() -> bool;
type StopFn = unsafe extern "C" fn() -> bool;

#[allow(dead_code)]
struct LoadedPlugin {
    lib: Library,
    start: StartFn,
    stop: StopFn,
}

static LOADED: OnceLock<RwLock<HashMap<String, LoadedPlugin>>> = OnceLock::new();

fn loaded() -> &'static RwLock<HashMap<String, LoadedPlugin>> {
    LOADED.get_or_init(|| RwLock::new(HashMap::new()))
}

fn is_plugin_lib(p: &Path) -> bool {
    let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("");
    if cfg!(target_os = "windows") {
        ext.eq_ignore_ascii_case("dll")
    } else {
        ext.eq_ignore_ascii_case("so")
    }
}

unsafe fn cstr(ptr: *const std::ffi::c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    unsafe { std::ffi::CStr::from_ptr(ptr).to_string_lossy().to_string() }
}

pub fn is_running(id: &str) -> bool {
    loaded().read().contains_key(id)
}

pub fn discover_plugins() -> Vec<DiscoveredPlugin> {
    // TODO:: Figure out how to get proper path
    let dir = PathBuf::from("./plugins");
    let mut out = Vec::new();

    let rd = match std::fs::read_dir(dir) {
        Ok(v) => v,
        Err(_) => return out,
    };

    for e in rd.flatten() {
        let path = e.path();
        if !path.is_file() || !is_plugin_lib(&path) {
            continue;
        }

        unsafe {
            let lib = match Library::new(&path) {
                Ok(v) => v,
                Err(_) => continue,
            };

            let get_info: Symbol<GetInfoFn> = match lib.get(b"felrax_plugin_info\0") {
                Ok(v) => v,
                Err(_) => continue,
            };

            let info = get_info();
            let id = cstr(info.id);
            if id.is_empty() {
                continue;
            }
            let name = cstr(info.name);
            let version = cstr(info.version);

            out.push(DiscoveredPlugin {
                package_name: path.to_string_lossy().to_string(),
                service_name: String::new(),
                id,
                name,
                version,
                path,
            });
        }
    }

    out
}

pub fn start_plugin(p: &DiscoveredPlugin) -> bool {
    if is_running(&p.id) {
        return true;
    }

    unsafe {
        let lib = match Library::new(PathBuf::from(&p.package_name)) {
            Ok(v) => v,
            Err(_) => return false,
        };

        let start_sym: Symbol<StartFn> = match lib.get(b"felrax_plugin_start\0") {
            Ok(v) => v,
            Err(_) => return false,
        };
        let stop_sym: Symbol<StopFn> = match lib.get(b"felrax_plugin_stop\0") {
            Ok(v) => v,
            Err(_) => return false,
        };

        let start_fn: StartFn = *start_sym;
        let stop_fn: StopFn = *stop_sym;

        let ok = start_fn();
        if !ok {
            return false;
        }

        loaded().write().insert(
            p.id.clone(),
            LoadedPlugin {
                lib,
                start: start_fn,
                stop: stop_fn,
            },
        );

        true
    }
}

pub fn stop_plugin(p: &DiscoveredPlugin) -> bool {
    let mut map = loaded().write();
    let Some(lp) = map.remove(&p.id) else {
        return false;
    };

    unsafe { (lp.stop)() }
}
