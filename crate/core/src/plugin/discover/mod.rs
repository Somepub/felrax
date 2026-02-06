#[cfg(not(target_os = "android"))]
mod desktop;

#[cfg(not(target_os = "android"))]
use std::path::Path;

use serde::{Deserialize, Serialize};

#[cfg(target_os = "android")]
use crate::plugin;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredPlugin {
    #[cfg(target_os = "android")]
    pub package_name: String,
    #[cfg(target_os = "android")]
    pub service_name: String,
    pub id: String,
    pub name: String,
    pub version: String,
    #[cfg(not(target_os = "android"))]
    pub path: String,
}

pub struct PluginDiscovery;

impl PluginDiscovery {
    pub fn discover_plugins() -> Vec<DiscoveredPlugin> {
        #[cfg(target_os = "android")]
        {
            return jni::discover_plugins()
                .into_iter()
                .map(|p| DiscoveredPlugin {
                    package_name: p.package_name,
                    service_name: p.service_name,
                    id: p.id,
                    name: p.name,
                    version: p.version,
                })
                .collect();
        }

        #[cfg(not(target_os = "android"))]
        {
            desktop::discover_plugins()
        }
    }

    pub fn start_plugin(p: &DiscoveredPlugin) -> bool {
        #[cfg(target_os = "android")]
        {
            return jni::start_plugin(&p.package_name, &p.service_name);
        }
        #[cfg(not(target_os = "android"))]
        {
            desktop::start_plugin(p)
        }
    }

    pub fn stop_plugin(p: &DiscoveredPlugin) -> bool {
        #[cfg(target_os = "android")]
        {
            return jni::stop_plugin(&p.package_name, &p.service_name);
        }
        #[cfg(not(target_os = "android"))]
        {
            desktop::stop_plugin(p)
        }
    }
}
