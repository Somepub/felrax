//! Tauri window and renderer integration for the native Felrax UI.

mod app_handle;
mod keyboard;
mod plugin;
mod renderer;
mod window;

pub use app_handle::AppHandleExt;
pub use plugin::Builder;
pub(crate) use plugin::{EguiInitializeFn, EguiUiFn};
use tauri_runtime::UserEvent;
use tauri_runtime::window::WindowId;
use tauri_runtime_wry::EventLoopIterationContext;
use tauri_runtime_wry::tao::window::WindowId as TaoWindowId;

pub(crate) fn get_id_from_tao_id<T: UserEvent>(
    tao_id: &TaoWindowId,
    context: &EventLoopIterationContext<'_, T>,
) -> Option<WindowId> {
    context.window_id_map.get(tao_id)
}
pub(crate) fn get_label_from_tao_id<T: UserEvent>(
    tao_id: &TaoWindowId,
    context: &EventLoopIterationContext<'_, T>,
) -> Option<String> {
    get_id_from_tao_id(tao_id, context).and_then(|id| {
        context
            .windows
            .0
            .borrow()
            .get(&id)
            .map(|ww| ww.label().to_string())
    })
}
