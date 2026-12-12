//! Check plugin capabilities before running commands.

use super::PluginError;
use std::collections::BTreeSet;

pub(super) fn require(
    capabilities: &BTreeSet<String>,
    capability: &str,
) -> Result<(), PluginError> {
    capabilities
        .contains(capability)
        .then_some(())
        .ok_or_else(|| {
            plugin_error(
                "capabilityDenied",
                format!("capability `{capability}` was not granted"),
            )
        })
}

pub(super) fn plugin_error(code: impl Into<String>, message: impl Into<String>) -> PluginError {
    PluginError {
        code: code.into(),
        message: message.into(),
    }
}
