//! Orientation handling for platform services.

use super::jni::with_activity;
use crate::profile::ScreenOrientation;
use jni::objects::{JObject, JValue};

pub fn set_orientation(orientation: ScreenOrientation) {
    let value = match orientation {
        ScreenOrientation::Auto => -1,
        ScreenOrientation::Landscape => 0,
        ScreenOrientation::Portrait => 1,
    };
    if let Err(error) = with_activity(|env, activity| {
        env.call_method(
            activity,
            jni::jni_str!("setRequestedOrientation"),
            jni::jni_sig!("(I)V"),
            &[JValue::Int(value)],
        )
        .map_err(|e| format!("setRequestedOrientation failed: {e:?}"))?;
        Ok(())
    }) {
        log::warn!("set_orientation: {error}");
    }
}

pub fn is_landscape() -> bool {
    with_activity(|env, context| {
        let service = JObject::from(
            env.new_string("window")
                .map_err(|e| format!("new_string: {e:?}"))?,
        );
        let window_manager = env
            .call_method(
                context,
                jni::jni_str!("getSystemService"),
                jni::jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
                &[JValue::Object(&service)],
            )
            .map_err(|e| format!("getSystemService: {e:?}"))?
            .l()
            .map_err(|e| format!("getSystemService returned invalid object: {e:?}"))?;
        let display = env
            .call_method(
                window_manager,
                jni::jni_str!("getDefaultDisplay"),
                jni::jni_sig!("()Landroid/view/Display;"),
                &[],
            )
            .map_err(|e| format!("getDefaultDisplay: {e:?}"))?
            .l()
            .map_err(|e| format!("getDefaultDisplay returned invalid object: {e:?}"))?;
        let rotation = env
            .call_method(
                display,
                jni::jni_str!("getRotation"),
                jni::jni_sig!("()I"),
                &[],
            )
            .map_err(|e| format!("getRotation: {e:?}"))?
            .i()
            .map_err(|e| format!("getRotation returned invalid value: {e:?}"))?;
        Ok(rotation == 1 || rotation == 3)
    })
    .unwrap_or(false)
}
