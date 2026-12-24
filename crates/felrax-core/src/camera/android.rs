//! Android handling for Felrax core camera.

mod decoder;
mod sender;
mod viewer_queue;

pub use decoder::{
    hw_decoder_create, hw_decoder_failed, hw_decoder_mark_failed, hw_decoder_pull, hw_decoder_push,
    hw_decoder_release, nv12_to_rgba,
};
use sender::SenderState;
pub(crate) use sender::notify_network_change;
pub(crate) use viewer_queue::request_preview_keyframe;

use crate::{
    camera::VideoCodec,
    group::GroupId,
    platform::jni::{find_app_class, with_activity},
};
use base64::Engine as _;
use jni::{
    EnvUnowned,
    objects::{Global, JClass, JValue},
};
use libsrtp::SendSession;
use std::sync::{Arc, Mutex, OnceLock};

static IROH_RT: std::sync::LazyLock<Option<tokio::runtime::Runtime>> =
    std::sync::LazyLock::new(|| tokio::runtime::Runtime::new().ok());

// this might change
#[cfg(target_os = "android")]
const MAX_CAMERA_VIEWERS: usize = 40;

#[cfg(target_os = "android")]
const CAMERA_VIEWER_QUEUE_CAPACITY: usize = 8;

#[cfg(target_os = "android")]
pub struct IrohSettings {
    pub fps: i32,
    pub bitrate: i32,
    pub width: i32,
    pub height: i32,
    pub front_camera: bool,
    pub iframe_interval: i32,
    pub video_codec: i32,
}

struct AndroidCameraState {
    stream_groups: Vec<GroupId>,
    generation: u64,
    settings: IrohSettings,
    sender: Option<SenderState>,
    last_offer_payload: Option<String>,
    max_fps: i32,
    decoder_class: Option<Arc<Global<JClass<'static>>>>,
}

static CAMERA_STATE: OnceLock<Mutex<AndroidCameraState>> = OnceLock::new();

#[cfg(target_os = "android")]
static RTP_SRTP_SENDER: OnceLock<Mutex<Option<SendSession>>> = OnceLock::new();

#[cfg(target_os = "android")]
fn rtp_srtp_sender() -> &'static Mutex<Option<SendSession>> {
    RTP_SRTP_SENDER.get_or_init(|| Mutex::new(None))
}

fn camera_state() -> &'static Mutex<AndroidCameraState> {
    CAMERA_STATE.get_or_init(|| {
        Mutex::new(AndroidCameraState {
            stream_groups: Vec::new(),
            generation: 0,
            settings: IrohSettings {
                fps: 15,
                bitrate: 1_500_000,
                width: 480,
                height: 360,
                front_camera: false,
                iframe_interval: 1,
                video_codec: VideoCodec::default_codec() as i32,
            },
            sender: None,
            last_offer_payload: None,
            max_fps: 30,
            decoder_class: None,
        })
    })
}

pub fn set_stream_groups(groups: &[GroupId]) {
    if let Ok(mut state) = camera_state().lock() {
        state.stream_groups.clear();
        state.stream_groups.extend_from_slice(groups);
    }
}

pub fn stream_groups() -> Vec<GroupId> {
    camera_state()
        .lock()
        .map(|state| state.stream_groups.clone())
        .unwrap_or_default()
}

pub fn video_codec() -> i32 {
    camera_state()
        .lock()
        .map(|state| state.settings.video_codec)
        .unwrap_or(0)
}

#[cfg(target_os = "android")]
pub(crate) fn current_camera_offer_payload() -> Option<String> {
    let state = camera_state().lock().ok()?;
    if let Some(sender) = state.sender.as_ref() {
        serde_json::to_vec(&sender.endpoint.addr())
            .ok()
            .map(|address| base64::engine::general_purpose::STANDARD.encode(address))
    } else {
        state
            .last_offer_payload
            .as_ref()
            .filter(|payload| payload.starts_with("SRTP1:"))
            .cloned()
    }
}

#[cfg(target_os = "android")]
pub(crate) fn set_camera_offer_payload(payload: Option<String>) {
    if let Ok(mut state) = camera_state().lock() {
        state.last_offer_payload = payload;
    }
}

#[cfg(target_os = "android")]
struct ViewerQueue {
    id: u64,
    remote_id: [u8; 32],
    connection: iroh::endpoint::Connection,
    tx: crossbeam_channel::Sender<Vec<u8>>,
    rx: crossbeam_channel::Receiver<Vec<u8>>,
    waiting_for_keyframe: bool,
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_CameraSender_getTargetFps(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
) -> i32 {
    camera_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .settings
        .fps
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_CameraSender_getTargetBitrate(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
) -> i32 {
    camera_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .settings
        .bitrate
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_CameraSender_getTargetWidth(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
) -> i32 {
    camera_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .settings
        .width
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_CameraSender_getTargetHeight(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
) -> i32 {
    camera_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .settings
        .height
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_CameraSender_isFrontCamera(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
) -> bool {
    camera_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .settings
        .front_camera
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_CameraSender_getIFrameInterval(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
) -> i32 {
    camera_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .settings
        .iframe_interval
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_CameraSender_getVideoCodec(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
) -> i32 {
    camera_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .settings
        .video_codec
}

#[cfg(target_os = "android")]
pub fn configure_camera(
    fps: i32,
    bitrate: i32,
    width: i32,
    height: i32,
    front: bool,
    iframe: i32,
    video_codec: i32,
) {
    let mut s = camera_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    s.settings.fps = fps;
    s.settings.bitrate = bitrate;
    s.settings.width = width;
    s.settings.height = height;
    s.settings.front_camera = front;
    s.settings.iframe_interval = iframe;
    s.settings.video_codec = video_codec;
    s.last_offer_payload = None;
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_CameraSender_setMaxFps(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
    max_fps: i32,
) {
    camera_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .max_fps = max_fps;
    log::info!("Camera max FPS reported: {max_fps}");
}

pub fn get_max_fps() -> i32 {
    #[cfg(target_os = "android")]
    {
        camera_state()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .max_fps
    }
    #[cfg(not(target_os = "android"))]
    {
        60
    }
}

#[cfg(target_os = "android")]
pub fn start_capture(stream_uid: &str, mode: &str) {
    let multicast_group = super::rtp::multicast_group_for(stream_uid);
    if let Err(e) = call_capture("start", Some((stream_uid, mode, &multicast_group))) {
        log::error!("camera start_capture: {e}");
    }
}

#[cfg(target_os = "android")]
pub fn stop_capture(mode: &str) {
    if let Err(e) = call_capture("stop", Some((mode, "", ""))) {
        log::error!("camera stop_capture: {e}");
    }
}

#[cfg(target_os = "android")]
fn call_capture(method: &str, args: Option<(&str, &str, &str)>) -> Result<(), String> {
    with_activity(|env, activity| {
        let class = find_app_class(env, "app.felrax.CameraCapture")?;
        match args {
            Some((uid_or_mode, mode, multicast_group)) if method == "start" => {
                let mode_jstr = env.new_string(mode).map_err(|e| format!("{e:?}"))?;
                let multicast_jstr = env
                    .new_string(multicast_group)
                    .map_err(|e| format!("{e:?}"))?;
                let uid_jstr = env.new_string(uid_or_mode).map_err(|e| format!("{e:?}"))?;
                env.call_static_method(
                        class,
                        jni::jni_str!("start"),
                        jni::jni_sig!("(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;ILjava/lang/String;)V"),
                        &[
                            JValue::Object(&activity),
                            JValue::Object(&mode_jstr),
                            JValue::Object(&multicast_jstr),
                            JValue::Int(5004),
                            JValue::Object(&uid_jstr),
                        ],
                    ).map_err(|e| format!("CameraCapture.start failed: {e:?}"))?;
            }
            Some((_mode, _, _)) => {
                env.call_static_method(class, jni::jni_str!("stop"), jni::jni_sig!("()V"), &[])
                    .map_err(|e| format!("CameraCapture.stop failed: {e:?}"))?;
            }
            None => {
                let method_name = match method {
                    "start" => jni::jni_str!("start"),
                    "stop" => jni::jni_str!("stop"),
                    _ => return Err(format!("Unknown CameraCapture method: {method}")),
                };
                env.call_static_method(class, method_name, jni::jni_sig!("()V"), &[])
                    .map_err(|e| format!("CameraCapture.{method} failed: {e:?}"))?;
            }
        }
        Ok(())
    })
}
