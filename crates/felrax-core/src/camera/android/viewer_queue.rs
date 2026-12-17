use super::ViewerQueue;
use crate::platform::jni::{find_app_class, with_env};
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(target_os = "android")]
pub(super) fn queue_viewer_nal(viewer: &ViewerQueue, nal: &[u8]) -> bool {
    viewer.tx.try_send(nal.to_vec()).is_ok()
}

#[cfg(target_os = "android")]
pub(super) fn clear_viewer_queue(viewer: &ViewerQueue) {
    while viewer.rx.try_recv().is_ok() {}
}

#[cfg(target_os = "android")]
pub(super) fn request_keyframe() {
    if let Err(error) = with_env(|env| {
        let class = find_app_class(env, "app.felrax.CameraSender")?;
        env.call_static_method(
            class,
            jni::jni_str!("requestKeyFrame"),
            jni::jni_sig!("()V"),
            &[],
        )
        .map_err(|error| format!("CameraSender.requestKeyFrame failed: {error:?}"))?;
        Ok(())
    }) {
        log::warn!("unable to request a camera keyframe: {error}");
    }
}

#[cfg(target_os = "android")]
pub(crate) fn request_preview_keyframe() {
    request_keyframe();
}

#[cfg(target_os = "android")]
pub(super) async fn wait_for_shutdown(shutdown: &AtomicBool) {
    while !shutdown.load(Ordering::Acquire) {
        tokio::time::sleep(web_time::Duration::from_millis(100)).await;
    }
}
