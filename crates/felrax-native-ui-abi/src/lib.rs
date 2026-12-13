//! Shared ABI contract for the dynamically linked desktop UI.

macro_rules! fingerprint {
    ($assertions:literal) => {
        concat!(
            "felrax-native-ui-v1;assertions=",
            $assertions,
            ";egui=0.37.0;egui-features=bytemuck,default,default_fonts,experimental,persistence,ron,serde;egui-wgpu=0.37.0;egui-wgpu-features=default,winit,capture,x11,wayland;wgpu=30.0.1;wgpu-features=default,dx12,fragile-send-sync-non-atomic-wasm,gles,metal,parking_lot,std,vulkan,web,webgl,webgpu,wgpu-core,wgsl;wgpu-core=30.0.1;wgpu-core-deps-windows-linux-android=30.0.1;wgpu-hal=30.0.1;naga=30.0.1;naga-types=30.0.1;wgpu-naga-bridge=30.0.1;wgpu-types=30.0.1"
        )
    };
}

pub const NATIVE_UI_ABI_VERSION: u32 = 1;

#[cfg(debug_assertions)]
pub const NATIVE_UI_ABI_FINGERPRINT: &str = fingerprint!("on");
#[cfg(not(debug_assertions))]
pub const NATIVE_UI_ABI_FINGERPRINT: &str = fingerprint!("off");

#[cfg(debug_assertions)]
pub const NATIVE_UI_ABI_FINGERPRINT_C: &[u8] = concat!(fingerprint!("on"), "\0").as_bytes();
#[cfg(not(debug_assertions))]
pub const NATIVE_UI_ABI_FINGERPRINT_C: &[u8] = concat!(fingerprint!("off"), "\0").as_bytes();
