use crate::device::ScreenOrientation;

use super::jni::with_activity;
use jni::objects::JValue;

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
    with_activity(|env, activity| {
        let window_manager = env
            .call_method(
                &activity,
                "getWindowManager",
                "()Landroid/view/WindowManager;",
                &[],
            )
            .map_err(|e| format!("getWindowManager: {e:?}"))?
            .l()
            .map_err(|e| format!("getWindowManager l: {e:?}"))?;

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
