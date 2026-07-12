use crate::platform::jni::with_activity;

pub fn get_window_insets() -> (i32, i32, i32, i32) {
    with_activity(|env, activity| {
        let window = env
            .call_method(&activity, "getWindow", "()Landroid/view/Window;", &[])
            .map_err(|e| format!("getWindow: {e:?}"))?
            .l()
            .map_err(|e| format!("getWindow l: {e:?}"))?;

        let decor = env
            .call_method(&window, "getDecorView", "()Landroid/view/View;", &[])
            .map_err(|e| format!("getDecorView: {e:?}"))?
            .l()
            .map_err(|e| format!("getDecorView l: {e:?}"))?;

        let insets_obj = env
            .call_method(
                &decor,
                "getRootWindowInsets",
                "()Landroid/view/WindowInsets;",
                &[],
            )
            .map_err(|e| format!("getRootWindowInsets: {e:?}"))?
            .l()
            .map_err(|e| format!("getRootWindowInsets l: {e:?}"))?;

        let top = env
            .call_method(&insets_obj, "getStableInsetTop", "()I", &[])
            .map_err(|e| format!("top: {e:?}"))?
            .i()
            .unwrap_or(0);
        let bottom = env
            .call_method(&insets_obj, "getStableInsetBottom", "()I", &[])
            .map_err(|e| format!("bottom: {e:?}"))?
            .i()
            .unwrap_or(0);
        let left = env
            .call_method(&insets_obj, "getStableInsetLeft", "()I", &[])
            .map_err(|e| format!("left: {e:?}"))?
            .i()
            .unwrap_or(0);
        let right = env
            .call_method(&insets_obj, "getStableInsetRight", "()I", &[])
            .map_err(|e| format!("right: {e:?}"))?
            .i()
            .unwrap_or(0);

        Ok((top, bottom, left, right))
    })
    .unwrap_or((32, 48, 0, 0))
}
