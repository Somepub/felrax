#[cfg(target_os = "android")]
mod android;

#[cfg(not(target_os = "android"))]
mod desktop;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Extension {
    pub id: String,
    pub name: String,
    pub version: String,
    #[cfg(not(target_os = "android"))]
    pub path: String,
    #[cfg(target_os = "android")]
    pub package_name: String,
    #[cfg(target_os = "android")]
    pub service_name: String,
}

pub struct ExtensionManager;

impl ExtensionManager {
    pub fn discover() -> Vec<Extension> {
        #[cfg(target_os = "android")]
        {
            android::discover()
        }

        #[cfg(not(target_os = "android"))]
        {
            desktop::discover()
        }
    }

    pub fn start(extension: &Extension) -> bool {
        #[cfg(target_os = "android")]
        {
            android::start(&extension.package_name, &extension.service_name)
        }

        #[cfg(not(target_os = "android"))]
        {
            desktop::start(extension)
        }
    }

    pub fn stop(extension: &Extension) -> bool {
        #[cfg(target_os = "android")]
        {
            android::stop(&extension.package_name, &extension.service_name)
        }

        #[cfg(not(target_os = "android"))]
        {
            desktop::stop(extension)
        }
    }
}
