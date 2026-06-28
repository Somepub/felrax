#[cfg(target_os = "android")]
pub mod android;

#[cfg(not(target_os = "android"))]
mod desktop;

#[cfg(target_os = "android")]
use android_activity::AndroidApp;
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
    #[cfg(target_os = "android")]
    pub fn init(app: &AndroidApp) -> Result<(), String> {
        android::init(app)
    }

    #[cfg(not(target_os = "android"))]
    pub fn init() -> Result<(), String> {
        desktop::init()
    }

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
            android::start(extension)
        }

        #[cfg(not(target_os = "android"))]
        {
            desktop::start(extension)
        }
    }

    pub fn stop(extension: &Extension) -> bool {
        #[cfg(target_os = "android")]
        {
            android::stop(extension)
        }

        #[cfg(not(target_os = "android"))]
        {
            desktop::stop(extension)
        }
    }

    pub fn is_running(id: &str) -> bool {
        #[cfg(target_os = "android")]
        {
            android::is_running(id)
        }

        #[cfg(not(target_os = "android"))]
        {
            desktop::is_running(id)
        }
    }
}
