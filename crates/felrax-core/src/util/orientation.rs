use crate::profile::ScreenOrientation;

use super::jni::with_activity;
use jni::objects::{JObject, JValue};

pub fn set_orientation(orientation: ScreenOrientation) {
    // -1 = UNSPECIFIED (follows system)
    //  0 = LANDSCAPE   (forced)
    //  1 = PORTRAIT    (forced)
    let value: i32 = match orientation {
        ScreenOrientation::Auto => -1,
        ScreenOrientation::Landscape => 0,
        ScreenOrientation::Portrait => 1,
    };
    with_activity(|env, activity| {
        env.call_method(
            activity,
            "setRequestedOrientation",
            "(I)V",
            &[JValue::Int(value)],
        )
        .map_err(|e| format!("setRequestedOrientation failed: {e:?}"))?;
        Ok(())
    });
}

pub fn is_landscape() -> bool {
    with_activity(|env, context| {
        let wm_str = env
            .new_string("window")
            .map_err(|e| format!("new_string: {e:?}"))?;

        let window_manager = env
            .call_method(
                &context,
                "getSystemService",
                "(Ljava/lang/String;)Ljava/lang/Object;",
                &[jni::objects::JValue::Object(&JObject::from(wm_str))],
            )
            .map_err(|e| format!("getSystemService: {e:?}"))?
            .l()
            .map_err(|e| format!("getSystemService l: {e:?}"))?;

        let display = env
            .call_method(
                &window_manager,
                "getDefaultDisplay",
                "()Landroid/view/Display;",
                &[],
            )
            .map_err(|e| format!("getDefaultDisplay: {e:?}"))?
            .l()
            .map_err(|e| format!("getDefaultDisplay l: {e:?}"))?;

        let rotation = env
            .call_method(&display, "getRotation", "()I", &[])
            .map_err(|e| format!("getRotation: {e:?}"))?
            .i()
            .unwrap_or(0);

        Ok(rotation == 1 || rotation == 3)
    })
    .unwrap_or(false)
}
