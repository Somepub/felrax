#[cfg(target_os = "android")]
use crate::plugin::jni::{discover_plugins, start_plugin, stop_plugin};

#[derive(Debug, Clone)]
pub struct DiscoveredPlugin {
    pub package_name: String,
    pub service_name: String,
    pub id: String,
    pub name: String,
    pub version: String,
}

pub struct PluginDiscovery;

impl PluginDiscovery {
    pub fn discover_plugins() -> Vec<DiscoveredPlugin> {
        #[cfg(target_os = "android")]
        {
            return discover_plugins()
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
            Vec::new()
        }
    }

    pub fn start_plugin(p: &DiscoveredPlugin) -> bool {
        #[cfg(target_os = "android")]
        {
            return start_plugin(&p.package_name, &p.service_name);
        }
        #[cfg(not(target_os = "android"))]
        {
            false
        }
    }

    pub fn stop_plugin(p: &DiscoveredPlugin) -> bool {
        #[cfg(target_os = "android")]
        {
            return stop_plugin(&p.package_name, &p.service_name);
        }
        #[cfg(not(target_os = "android"))]
        {
            false
        }
    }
}
