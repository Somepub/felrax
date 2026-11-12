//! Platform plugin host implementations.

#[cfg(target_os = "android")]
pub mod android;

#[cfg(not(target_os = "android"))]
mod desktop;

#[cfg(not(target_os = "android"))]
pub(crate) use desktop::{DesktopPluginRegistry, DesktopPluginRegistryHandle};

use crate::{
    platform::try_get_platform_context,
    plugin::{PLUGIN_API_VERSION, PluginSessionHealth},
};
use serde::{Deserialize, Serialize};
use web_time::Duration;

const PLUGIN_START_GRACE: Duration = Duration::from_secs(15);

const DEVELOPMENT_TOKEN_PREFIX: &str = "felrax-development-v1:";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginLifecycleState {
    Stopped,
    Starting,
    Running,
    Unresponsive,
    Crashed,
}

#[derive(Debug, Clone)]
pub struct PluginLifecycleStatus {
    pub state: PluginLifecycleState,
    pub detail: Option<String>,
    pub sessions: usize,
}

#[derive(Debug, Clone)]
pub(crate) enum BackendPluginStatus {
    Stopped,
    Alive,
    Crashed(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledPlugin {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default = "default_plugin_api_version")]
    pub api_version: u32,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub development: bool,

    #[cfg(not(target_os = "android"))]
    pub path: String,

    #[cfg(target_os = "android")]
    pub package_name: String,

    #[cfg(target_os = "android")]
    pub service_name: String,
}

pub struct PluginManager;

fn default_plugin_api_version() -> u32 {
    PLUGIN_API_VERSION
}

impl PluginManager {
    pub fn development_token(plugin_id: &str) -> String {
        format!("{DEVELOPMENT_TOKEN_PREFIX}{plugin_id}")
    }

    pub fn activate_development(plugin: &InstalledPlugin) -> Result<(), String> {
        if !plugin.development {
            return Err(format!("plugin {} is not a development plugin", plugin.id));
        }

        #[cfg(all(
            debug_assertions,
            not(any(target_os = "android", target_arch = "wasm32"))
        ))]
        {
            let context = try_get_platform_context()
                .ok_or_else(|| "platform context is not initialized".to_owned())?;
            context.plugins.register_plugin(
                plugin.id.clone(),
                plugin.capabilities.clone(),
                Some(Self::development_token(&plugin.id)),
            );
            return Ok(());
        }

        #[cfg(target_os = "android")]
        return Self::start(plugin);

        #[allow(unreachable_code)]
        Err("development plugins are unavailable on this build".to_owned())
    }

    #[cfg(target_os = "android")]
    pub fn init() -> Result<(), String> {
        android::init()
    }

    #[cfg(not(target_os = "android"))]
    pub fn init() -> Result<(), String> {
        try_get_platform_context()
            .map(|context| context.desktop_plugins.init())
            .unwrap_or(Ok(()))
    }

    pub fn discover() -> Vec<InstalledPlugin> {
        #[cfg(target_os = "android")]
        {
            android::discover()
        }

        #[cfg(not(target_os = "android"))]
        {
            desktop::discover()
        }
    }

    pub fn start(plugin: &InstalledPlugin) -> Result<(), String> {
        if plugin.api_version != PLUGIN_API_VERSION {
            return Err(format!(
                "plugin {} requires API {}, host provides {}",
                plugin.id, plugin.api_version, PLUGIN_API_VERSION
            ));
        }
        if matches!(Self::backend_status(&plugin.id), BackendPluginStatus::Alive) {
            return Ok(());
        }
        let token = uuid::Uuid::new_v4().to_string();
        if let Some(context) = try_get_platform_context() {
            context.plugins.register_plugin(
                plugin.id.clone(),
                plugin.capabilities.clone(),
                Some(token.clone()),
            );
        }
        #[cfg(target_os = "android")]
        let result = android::start(plugin, &token);
        #[cfg(not(target_os = "android"))]
        let result = try_get_platform_context()
            .map(|context| desktop::start(&context.desktop_plugins, plugin, &token))
            .unwrap_or_else(|| Err("platform context is not initialized".to_owned()));
        if let Err(error) = result {
            if let Some(context) = try_get_platform_context() {
                context.plugins.disconnect_plugin(&plugin.id);
            }
            if let Some(context) = try_get_platform_context() {
                context.plugins.clear_plugin_started(&plugin.id);
            }
            Err(error)
        } else {
            if let Some(context) = try_get_platform_context() {
                context.plugins.mark_plugin_started(&plugin.id);
            }
            Ok(())
        }
    }

    pub fn stop(plugin: &InstalledPlugin) -> Result<(), String> {
        #[cfg(target_os = "android")]
        android::stop(plugin)?;
        #[cfg(not(target_os = "android"))]
        {
            let context = try_get_platform_context()
                .ok_or_else(|| "platform context is not initialized".to_owned())?;
            desktop::stop(&context.desktop_plugins, plugin)?;
        }

        if let Some(context) = try_get_platform_context() {
            context.plugins.disconnect_plugin(&plugin.id);
        }
        if let Some(context) = try_get_platform_context() {
            context.plugins.clear_plugin_started(&plugin.id);
        }
        Ok(())
    }

    pub fn status(plugin: &InstalledPlugin) -> PluginLifecycleStatus {
        let backend = Self::backend_status(&plugin.id);
        let sessions = try_get_platform_context()
            .map(|context| {
                context
                    .plugins
                    .statuses()
                    .into_iter()
                    .filter(|session| session.plugin_id == plugin.id)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let session_count = sessions.len();

        if sessions
            .iter()
            .any(|session| session.health == PluginSessionHealth::Healthy)
        {
            return PluginLifecycleStatus {
                state: PluginLifecycleState::Running,
                detail: None,
                sessions: session_count,
            };
        }
        if sessions
            .iter()
            .any(|session| session.health == PluginSessionHealth::Unresponsive)
        {
            return PluginLifecycleStatus {
                state: PluginLifecycleState::Unresponsive,
                detail: Some("heartbeat timed out".to_owned()),
                sessions: session_count,
            };
        }

        match backend {
            BackendPluginStatus::Stopped => PluginLifecycleStatus {
                state: PluginLifecycleState::Stopped,
                detail: None,
                sessions: session_count,
            },
            BackendPluginStatus::Crashed(detail) => {
                if let Some(context) = try_get_platform_context() {
                    context.plugins.disconnect_plugin(&plugin.id);
                }
                if let Some(context) = try_get_platform_context() {
                    context.plugins.clear_plugin_started(&plugin.id);
                }
                PluginLifecycleStatus {
                    state: PluginLifecycleState::Crashed,
                    detail: Some(detail),
                    sessions: session_count,
                }
            }
            BackendPluginStatus::Alive => {
                let within_grace = try_get_platform_context()
                    .and_then(|context| context.plugins.plugin_started_at(&plugin.id))
                    .is_some_and(|started| started.elapsed() <= PLUGIN_START_GRACE);
                PluginLifecycleStatus {
                    state: if within_grace {
                        PluginLifecycleState::Starting
                    } else {
                        PluginLifecycleState::Unresponsive
                    },
                    detail: (!within_grace).then(|| "did not connect to the Plugin API".to_owned()),
                    sessions: 0,
                }
            }
        }
    }

    pub fn uninstall(plugin: &InstalledPlugin) -> Result<(), String> {
        Self::stop(plugin)?;
        if let Some(context) = try_get_platform_context() {
            context.plugins.clear_plugin_started(&plugin.id);
        }

        #[cfg(target_os = "android")]
        {
            android::uninstall(plugin)
        }

        #[cfg(not(target_os = "android"))]
        {
            desktop::uninstall(plugin)
        }
    }

    fn backend_status(id: &str) -> BackendPluginStatus {
        #[cfg(target_os = "android")]
        {
            android::status(id)
        }

        #[cfg(not(target_os = "android"))]
        {
            try_get_platform_context()
                .map(|context| desktop::status(&context.desktop_plugins, id))
                .unwrap_or(BackendPluginStatus::Stopped)
        }
    }
}
