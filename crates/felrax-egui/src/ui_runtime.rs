use felrax_core::{
    dispatcher::DispatcherHandle,
    map::{MapStateHandle, RendererHandle},
    platform::PlatformContextHandle,
    profile::ProfileHandle,
    runtime::{RuntimeHandle, RuntimeSnapshot},
};
use galileo::SharedMap;

#[derive(Clone)]
pub struct UiRuntime {
    inner: RuntimeHandle,
}

impl UiRuntime {
    pub fn embedded(inner: RuntimeHandle) -> Self {
        Self { inner }
    }

    pub(crate) fn snapshot(&self) -> RuntimeSnapshot {
        self.inner.snapshot()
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

    pub(crate) fn renderer(&self) -> RendererHandle {
        self.inner.renderer()
    }

    pub(crate) fn profile(&self) -> ProfileHandle {
        self.inner.profile()
    }

    pub(crate) fn context(&self) -> PlatformContextHandle {
        self.inner.context()
    }
}
