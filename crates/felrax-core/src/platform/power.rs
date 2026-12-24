//! Power handling for platform services.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerActivityState {
    Active,
    Background,
}

impl PowerActivityState {
    #[cfg(target_os = "android")]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Active => "Screen on",
            Self::Background => "Screen off",
        }
    }

    #[cfg(not(target_os = "android"))]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Active => "Foreground",
            Self::Background => "Background",
        }
    }

    pub const fn index(self) -> usize {
        match self {
            Self::Active => 0,
            Self::Background => 1,
        }
    }
}

#[cfg(target_os = "android")]
pub fn activity_state() -> PowerActivityState {
    let interactive = super::jni::with_context(|env, context| {
        let service_name = env
            .new_string("power")
            .map_err(|error| format!("power service name: {error:?}"))?;
        let manager = env
            .call_method(
                context,
                jni::jni_str!("getSystemService"),
                jni::jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
                &[jni::objects::JValue::Object(&jni::objects::JObject::from(
                    service_name,
                ))],
            )
            .map_err(|error| format!("getSystemService: {error:?}"))?
            .l()
            .map_err(|error| format!("power service: {error:?}"))?;
        if manager.is_null() {
            return Err("power service unavailable".to_owned());
        }
        env.call_method(
            manager,
            jni::jni_str!("isInteractive"),
            jni::jni_sig!("()Z"),
            &[],
        )
        .map_err(|error| format!("isInteractive: {error:?}"))?
        .z()
        .map_err(|error| format!("interactive state: {error:?}"))
    })
    .unwrap_or(true);

    if interactive {
        PowerActivityState::Active
    } else {
        PowerActivityState::Background
    }
}

#[cfg(target_os = "windows")]
pub fn activity_state() -> PowerActivityState {
    use windows_sys::Win32::{
        Foundation::HWND,
        UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
    };

    let window: HWND = unsafe { GetForegroundWindow() };
    if window.is_null() {
        return PowerActivityState::Background;
    }
    let mut process_id = 0;
    unsafe { GetWindowThreadProcessId(window, &mut process_id) };
    if process_id == std::process::id() {
        PowerActivityState::Active
    } else {
        PowerActivityState::Background
    }
}

#[cfg(not(any(target_os = "android", target_os = "windows")))]
pub fn activity_state() -> PowerActivityState {
    PowerActivityState::Active
}

#[cfg(target_os = "android")]
pub fn battery_percent() -> Option<u8> {
    use jni::objects::{JObject, JValue};

    let level = super::jni::with_context(|env, context| {
        let service_name = env
            .new_string("batterymanager")
            .map_err(|error| format!("battery service name: {error:?}"))?;
        let manager = env
            .call_method(
                context,
                jni::jni_str!("getSystemService"),
                jni::jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
                &[JValue::Object(&JObject::from(service_name))],
            )
            .map_err(|error| format!("getSystemService: {error:?}"))?
            .l()
            .map_err(|error| format!("battery service: {error:?}"))?;
        if manager.is_null() {
            return Err("battery service unavailable".to_owned());
        }
        env.call_method(
            manager,
            jni::jni_str!("getIntProperty"),
            jni::jni_sig!("(I)I"),
            &[JValue::Int(4)],
        )
        .map_err(|error| format!("getIntProperty: {error:?}"))?
        .i()
        .map_err(|error| format!("battery level: {error:?}"))
    })
    .ok()?;

    u8::try_from(level).ok().filter(|level| *level <= 100)
}

#[cfg(target_os = "windows")]
pub fn battery_percent() -> Option<u8> {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

    let mut status = SYSTEM_POWER_STATUS::default();
    let result = unsafe { GetSystemPowerStatus(&mut status) };
    if result == 0 || status.BatteryLifePercent == 255 {
        return None;
    }
    Some(status.BatteryLifePercent.min(100))
}

#[cfg(not(any(target_os = "android", target_os = "windows")))]
pub fn battery_percent() -> Option<u8> {
    None
}
