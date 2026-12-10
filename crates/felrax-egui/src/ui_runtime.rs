//! UI runtime coordination for Felrax UI.

use felrax_core::profile::{
    TakServerGroup, TakServerGroupStatus, TakServerMissionContent, TakServerStatus,
};

use felrax_core::runtime::RuntimeSnapshot;
use felrax_core::{
    dispatcher::DispatcherHandle,
    map::{MapSelectionUiHandles, MapStateHandle, RendererHandle},
    platform::PlatformContextHandle,
    profile::ProfileHandle,
    runtime::RuntimeHandle,
};
use galileo::SharedMap;

#[derive(Clone)]
/// UI-facing access to the shared Felrax runtime.
pub struct UiRuntime {
    inner: RuntimeHandle,
}

impl UiRuntime {
    /// Wrap an existing runtime for use by an embedded UI.
    pub fn embedded(inner: RuntimeHandle) -> Self {
        Self { inner }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn snapshot(&self) -> RuntimeSnapshot {
        self.inner.snapshot()
    }

    pub(crate) fn try_snapshot(&self) -> Option<RuntimeSnapshot> {
        self.inner.try_snapshot()
    }

    pub(crate) fn map(&self) -> SharedMap {
        self.inner.map()
    }

    pub(crate) fn dispatcher(&self) -> DispatcherHandle {
        self.inner.dispatcher()
    }

    pub(crate) fn map_state(&self) -> MapStateHandle {
        self.inner.map_state()
    }

    pub(crate) fn map_selection_ui(&self) -> MapSelectionUiHandles {
        self.inner.map_selection_ui()
    }

    pub(crate) fn renderer(&self) -> RendererHandle {
        self.inner.renderer()
    }

    pub(crate) fn profile(&self) -> ProfileHandle {
        self.inner.profile()
    }

    pub(crate) fn context(&self) -> PlatformContextHandle {
        self.inner.context()
    }

    pub(crate) fn tak_server_status(&self, server_id: &str) -> Option<TakServerStatus> {
        self.inner.tak_server_status(server_id)
    }

    pub(crate) fn tak_server_group_status(&self, server_id: &str) -> Option<TakServerGroupStatus> {
        self.inner.tak_server_group_status(server_id)
    }

    pub(crate) fn set_tak_server_groups(
        &self,
        server_id: &str,
        groups: Vec<TakServerGroup>,
    ) -> bool {
        self.inner.set_tak_server_groups(server_id, groups)
    }

    pub(crate) fn sync_tak_mission(&self, server_id: &str, mission_name: String) -> bool {
        self.inner.sync_tak_mission(server_id, mission_name)
    }

    pub(crate) fn list_tak_mission_files(&self, server_id: &str, mission_name: String) -> bool {
        self.inner.list_tak_mission_files(server_id, mission_name)
    }

    pub(crate) fn download_tak_mission_file(
        &self,
        server_id: &str,
        mission_name: String,
        content: TakServerMissionContent,
    ) -> bool {
        self.inner
            .download_tak_mission_file(server_id, mission_name, content)
    }
}
