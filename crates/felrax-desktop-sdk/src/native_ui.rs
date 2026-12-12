//! Native UI creation, rendering, and destruction across the desktop SDK boundary.

use crate::{DesktopRuntime, runtime::set_last_error};
use eframe::egui_wgpu;
use felrax_core::{
    map::{
        create_draw_handler, create_graphic_handler, create_marker_handler,
        create_selection_handler,
    },
    runtime::RuntimeHandle,
};
use felrax_egui::{FelraxUi, UiRuntime, UiStateHandle};
use galileo::control::UserEventHandler;
use galileo_egui::{EguiMapOptions, EguiMapState};
use std::{
    ffi::{c_char, c_void},
    panic::AssertUnwindSafe,
    ptr,
};
use {
    naga as _, naga_types as _, wgpu_core as _, wgpu_hal as _, wgpu_naga_bridge as _,
    wgpu_types as _,
};

#[cfg(any(target_os = "linux", windows))]
use wgpu_core_deps_windows_linux_android as _;

const NATIVE_UI_ABI_VERSION: u32 = 1;
const NATIVE_UI_ABI_FINGERPRINT: &[u8] = if cfg!(debug_assertions) {
    b"felrax-native-ui-v1;assertions=on;egui=0.37.0;egui-features=bytemuck,default,default_fonts,experimental,persistence,ron,serde;egui-wgpu=0.37.0;egui-wgpu-features=default,winit,capture,x11,wayland;wgpu=30.0.1;wgpu-features=default,dx12,fragile-send-sync-non-atomic-wasm,gles,metal,parking_lot,std,vulkan,web,webgl,webgpu,wgpu-core,wgsl;wgpu-core=30.0.1;wgpu-core-deps-windows-linux-android=30.0.1;wgpu-hal=30.0.1;naga=30.0.1;naga-types=30.0.1;wgpu-naga-bridge=30.0.1;wgpu-types=30.0.1\0"
} else {
    b"felrax-native-ui-v1;assertions=off;egui=0.37.0;egui-features=bytemuck,default,default_fonts,experimental,persistence,ron,serde;egui-wgpu=0.37.0;egui-wgpu-features=default,winit,capture,x11,wayland;wgpu=30.0.1;wgpu-features=default,dx12,fragile-send-sync-non-atomic-wasm,gles,metal,parking_lot,std,vulkan,web,webgl,webgpu,wgpu-core,wgsl;wgpu-core=30.0.1;wgpu-core-deps-windows-linux-android=30.0.1;wgpu-hal=30.0.1;naga=30.0.1;naga-types=30.0.1;wgpu-naga-bridge=30.0.1;wgpu-types=30.0.1\0"
};

/// Native egui view state owned by the host renderer.
pub struct FelraxNativeUi {
    ui: FelraxUi,
    top_inset: f32,
}

fn create_handlers(runtime: &RuntimeHandle) -> Vec<Box<dyn UserEventHandler>> {
    let map_state = runtime.map_state();
    let dispatcher = runtime.dispatcher();
    let profile = runtime.profile();
    let (draw_meta, graphic_meta, marker_meta) = {
        let state = map_state.read();
        (
            state.draw_meta.clone(),
            state.graphic_meta.clone(),
            state.marker_meta.clone(),
        )
    };
    vec![
        Box::new(create_draw_handler(dispatcher.clone(), draw_meta)),
        Box::new(create_graphic_handler(dispatcher.clone(), graphic_meta)),
        Box::new(create_marker_handler(dispatcher.clone(), marker_meta)),
        Box::new(create_selection_handler(dispatcher, map_state, profile)),
    ]
}

#[unsafe(no_mangle)]
pub extern "C" fn felrax_native_ui_abi_version() -> u32 {
    NATIVE_UI_ABI_VERSION
}

#[unsafe(no_mangle)]
pub extern "C" fn felrax_native_ui_abi_fingerprint() -> *const c_char {
    NATIVE_UI_ABI_FINGERPRINT.as_ptr().cast()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn felrax_native_ui_create(
    runtime: *mut DesktopRuntime,
    egui_context: *const c_void,
    render_state: *const c_void,
    top_inset: f32,
) -> *mut FelraxNativeUi {
    if runtime.is_null() || egui_context.is_null() || render_state.is_null() {
        set_last_error("native UI requires runtime, egui context, and render state");
        return ptr::null_mut();
    }
    let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
        let runtime = unsafe { &*runtime };
        let egui_context = unsafe { &*(egui_context.cast::<egui::Context>()) };
        let render_state = unsafe { &*(render_state.cast::<egui_wgpu::RenderState>()) };
        egui::theme::DefaultStyle::register(egui_context);
        egui_context.add_plugin(egui::text_selection::LabelSelectionState::default());
        egui_context.add_plugin(egui::DragAndDrop::default());
        let runtime_handle = runtime.runtime_handle();
        let map_state = EguiMapState::new_shared(
            runtime_handle.map(),
            egui_context.clone(),
            render_state.clone(),
            create_handlers(&runtime_handle),
            EguiMapOptions::default(),
        );
        FelraxNativeUi {
            ui: FelraxUi::new_hosted(
                map_state,
                UiRuntime::embedded(runtime_handle),
                egui_context,
                runtime.data_dir().join("tile_cache"),
                UiStateHandle::default(),
            ),
            top_inset: top_inset.max(0.0),
        }
    }));
    match result {
        Ok(ui) => Box::into_raw(Box::new(ui)),
        Err(_) => {
            set_last_error("native UI initialization panicked");
            ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn felrax_native_ui_render(
    native_ui: *mut FelraxNativeUi,
    egui_ui: *mut c_void,
) -> bool {
    if native_ui.is_null() || egui_ui.is_null() {
        set_last_error("native UI render requires native UI and host UI");
        return false;
    }
    let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
        let native_ui = unsafe { &mut *native_ui };
        let egui_ui = unsafe { &mut *(egui_ui.cast::<egui::Ui>()) };
        native_ui
            .ui
            .show_ui_with_top_inset(egui_ui, native_ui.top_inset);
    }));
    if result.is_err() {
        set_last_error("native UI render panicked");
        return false;
    }
    true
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn felrax_native_ui_destroy(native_ui: *mut FelraxNativeUi) {
    if !native_ui.is_null() {
        drop(unsafe { Box::from_raw(native_ui) });
    }
}
