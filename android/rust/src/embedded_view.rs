//! Android embedded map view and surface lifecycle.

mod commands;
mod renderer;
mod ui;

use super::android_state;
use commands::{apply_command, coalesce_commands, CommandContext};
use felrax_core::runtime::RuntimeHandle;
use jni::{
    errors::ThrowRuntimeExAndDefault,
    objects::{Global, JObject, JString},
    sys::jint,
    EnvUnowned,
};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        atomic::{AtomicU8, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant},
};

pub(super) enum Command {
    SurfaceCreated(usize),
    SurfaceChanged(u32, u32),
    SurfaceDestroyed(mpsc::Sender<()>),
    Touch {
        action: i32,
        id: i32,
        x: f32,
        y: f32,
        queued_at: Instant,
    },
    TrimMemory(bool),
    Repaint(Instant),
    Stop,
}

const MAX_COMMANDS_PER_FRAME: usize = 256;
const SURFACE_SETTLE_DELAY: Duration = Duration::from_millis(120);
const MAP_STATUS_STARTING: u8 = 0;
const MAP_STATUS_SURFACE_READY: u8 = 1;
const MAP_STATUS_FIRST_FRAME: u8 = 2;
const MAP_STATUS_FAILED: u8 = 3;
const MAP_STATUS_STOPPED: u8 = 4;

#[derive(Default)]
pub(super) struct FrameDiagnostics {
    pub(super) window_started: Option<Instant>,
    pub(super) frames: u64,
    pub(super) commands: u64,
    pub(super) touch_moves: u64,
    pub(super) touch_starts: u64,
    pub(super) touch_ends: u64,
    pub(super) touch_cancels: u64,
    pub(super) touch_resets: u64,
    pub(super) coalesced_moves: u64,
    pub(super) surface_changes: u64,
    pub(super) max_input_age: Duration,
    pub(super) ui_time: Duration,
    pub(super) max_ui_time: Duration,
    pub(super) render_time: Duration,
    pub(super) max_render_time: Duration,
}

impl FrameDiagnostics {
    pub(super) fn record_frame(&mut self, ui_time: Duration, render_time: Duration) {
        self.frames += 1;
        self.ui_time += ui_time;
        self.max_ui_time = self.max_ui_time.max(ui_time);
        self.render_time += render_time;
        self.max_render_time = self.max_render_time.max(render_time);
    }

    pub(super) fn log_if_due(&mut self, active_touches: usize, primary_touch_active: bool) {
        let started = self.window_started.get_or_insert_with(Instant::now);
        if started.elapsed() < Duration::from_secs(1) {
            return;
        }
        if self.frames == 0
            && self.commands == 0
            && self.surface_changes == 0
            && active_touches == 0
            && !primary_touch_active
        {
            self.window_started = Some(Instant::now());
            return;
        }
        let divisor = self.frames.max(1) as u32;
        log::debug!(
            "Embedded Felrax performance frames={} commands={} moves={} touch_start={} touch_end={} touch_cancel={} touch_reset={} active_touches={} primary_touch={} coalesced={} input_max_ms={:.1} ui_avg_ms={:.1} ui_max_ms={:.1} render_avg_ms={:.1} render_max_ms={:.1} surface_changes={}",
            self.frames,
            self.commands,
            self.touch_moves,
            self.touch_starts,
            self.touch_ends,
            self.touch_cancels,
            self.touch_resets,
            active_touches,
            primary_touch_active,
            self.coalesced_moves,
            self.max_input_age.as_secs_f64() * 1000.0,
            self.ui_time.div_f64(divisor as f64).as_secs_f64() * 1000.0,
            self.max_ui_time.as_secs_f64() * 1000.0,
            self.render_time.div_f64(divisor as f64).as_secs_f64() * 1000.0,
            self.max_render_time.as_secs_f64() * 1000.0,
            self.surface_changes,
        );
        *self = Self {
            window_started: Some(Instant::now()),
            ..Default::default()
        };
    }
}

pub struct NativeMapViewHandle {
    sender: mpsc::Sender<Command>,
    status: Arc<AtomicU8>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Drop for NativeMapViewHandle {
    fn drop(&mut self) {
        self.status.store(MAP_STATUS_STOPPED, Ordering::Release);
        let _ = self.sender.send(Command::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run_view(
    receiver: mpsc::Receiver<Command>,
    repaint_sender: mpsc::Sender<Command>,
    runtime: RuntimeHandle,
    data_dir: PathBuf,
    pixels_per_point: f32,
    activity: Option<Global<JObject<'static>>>,
    status: Arc<AtomicU8>,
) {
    let mut renderer = None;
    let mut ui = None;
    let mut events = Vec::new();
    let mut primary_touch_id = None;
    let mut active_touches = HashMap::new();
    let mut size = [1, 1];
    let mut next_repaint: Option<Instant> = Some(Instant::now());
    let mut dirty = true;
    let mut diagnostics = FrameDiagnostics::default();
    loop {
        let mut commands = Vec::new();
        if !dirty {
            let wait = next_repaint
                .map(|at| at.saturating_duration_since(Instant::now()))
                .unwrap_or(Duration::from_millis(100))
                .clamp(Duration::from_millis(1), Duration::from_millis(100));
            match receiver.recv_timeout(wait) {
                Ok(command) => commands.push(command),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
        while commands.len() < MAX_COMMANDS_PER_FRAME {
            let Ok(command) = receiver.try_recv() else {
                break;
            };
            commands.push(command);
        }

        if !commands.is_empty() {
            let commands = coalesce_commands(commands, &mut diagnostics);
            diagnostics.commands += commands.len() as u64;
            for command in commands {
                if let Command::Repaint(at) = &command {
                    next_repaint = Some(next_repaint.map_or(*at, |current| current.min(*at)));
                    dirty |= *at <= Instant::now();
                    continue;
                }
                dirty = true;
                if matches!(
                    &command,
                    Command::SurfaceCreated(_) | Command::SurfaceChanged(_, _)
                ) {
                    diagnostics.surface_changes += 1;
                }
                if let Command::Touch {
                    action, queued_at, ..
                } = &command
                {
                    diagnostics.max_input_age = diagnostics.max_input_age.max(queued_at.elapsed());
                    match action {
                        0 | 5 => diagnostics.touch_starts += 1,
                        1 | 6 => diagnostics.touch_ends += 1,
                        2 => diagnostics.touch_moves += 1,
                        3 => diagnostics.touch_cancels += 1,
                        _ => {}
                    }
                }
                let ui_repaint_sender = repaint_sender.clone();
                if apply_command(
                    command,
                    CommandContext {
                        runtime: &runtime,
                        data_dir: &data_dir,
                        renderer: &mut renderer,
                        ui: &mut ui,
                        events: &mut events,
                        primary_touch_id: &mut primary_touch_id,
                        active_touches: &mut active_touches,
                        size: &mut size,
                        pixels_per_point,
                        activity: activity.as_ref(),
                        repaint_sender: ui_repaint_sender,
                        status: &status,
                        diagnostics: &mut diagnostics,
                    },
                ) {
                    status.store(MAP_STATUS_STOPPED, Ordering::Release);
                    return;
                }
            }
        }

        let due = dirty || next_repaint.is_some_and(|at| Instant::now() >= at);
        let mut retry_render = false;
        match (renderer.as_mut(), ui.as_mut()) {
            (Some(renderer), Some(ui)) if due && renderer.has_surface() => {
                if !renderer.prepare_for_render() {
                    retry_render = true;
                } else {
                    let ui_started = Instant::now();
                    let mut output = ui.frame(size[0], size[1], std::mem::take(&mut events));
                    let ui_time = ui_started.elapsed();
                    let render_started = Instant::now();
                    let rendered = renderer.render(&ui.context, &output);
                    for id in &output.textures_delta.free {
                        renderer.render_state.renderer.write().free_texture(id);
                    }
                    output.textures_delta.clear();
                    if rendered {
                        status.store(MAP_STATUS_FIRST_FRAME, Ordering::Release);
                    } else {
                        retry_render = true;
                    }
                    let render_time = render_started.elapsed();
                    diagnostics.record_frame(ui_time, render_time);
                    let delay = output
                        .viewport_output
                        .values()
                        .map(|viewport| viewport.repaint_delay)
                        .min()
                        .unwrap_or(Duration::ZERO);
                    next_repaint = if delay == Duration::MAX {
                        None
                    } else {
                        Some(Instant::now() + delay)
                    };
                }
            }
            _ => {}
        }
        dirty = false;
        if retry_render {
            next_repaint = Some(Instant::now() + Duration::from_millis(16));
        }
        diagnostics.log_if_due(active_touches.len(), primary_touch_id.is_some());
    }
}

pub fn create(
    data_dir: PathBuf,
    pixels_per_point: f32,
    activity: Option<Global<JObject<'static>>>,
) -> usize {
    let runtime = match android_state()
        .lock()
        .ok()
        .and_then(|state| state.runtime.clone())
    {
        Some(runtime) => runtime,
        None => return 0,
    };
    let (sender, receiver) = mpsc::channel();
    let status = Arc::new(AtomicU8::new(MAP_STATUS_STARTING));
    let thread_status = status.clone();
    let repaint_sender = sender.clone();
    let thread = thread::Builder::new()
        .name("felrax-android-map".to_owned())
        .spawn(move || {
            let run_status = thread_status.clone();
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let runtime_context = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .build()
                    .expect("failed to create Felrax Android map runtime");
                runtime_context.block_on(async move {
                    run_view(
                        receiver,
                        repaint_sender,
                        runtime,
                        data_dir,
                        pixels_per_point,
                        activity,
                        run_status,
                    )
                });
            }));
            if let Err(payload) = result {
                thread_status.store(MAP_STATUS_FAILED, Ordering::Release);
                let message = payload
                    .downcast_ref::<&str>()
                    .copied()
                    .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                    .unwrap_or("unknown panic payload");
                log::error!("Embedded Felrax map render thread panicked: {message}");
            }
        })
        .map_err(|error| {
            log::error!("Unable to spawn the embedded Felrax map thread: {error}");
            error
        });
    let Ok(thread) = thread else { return 0 };
    Box::into_raw(Box::new(NativeMapViewHandle {
        sender,
        status,
        thread: Some(thread),
    })) as usize
}

unsafe fn handle<'a>(value: usize) -> Option<&'a NativeMapViewHandle> {
    (value as *const NativeMapViewHandle).as_ref()
}

pub fn surface_created(value: usize, window: usize) {
    if let Some(handle) = unsafe { handle(value) } {
        let _ = handle.sender.send(Command::SurfaceCreated(window));
    }
}

pub fn surface_changed(value: usize, width: u32, height: u32) {
    if let Some(handle) = unsafe { handle(value) } {
        let _ = handle.sender.send(Command::SurfaceChanged(width, height));
    }
}

pub fn surface_destroyed(value: usize) {
    if let Some(handle) = unsafe { handle(value) } {
        let (acknowledgement_sender, acknowledgement_receiver) = mpsc::channel();
        if handle
            .sender
            .send(Command::SurfaceDestroyed(acknowledgement_sender))
            .is_ok()
            && acknowledgement_receiver
                .recv_timeout(Duration::from_millis(750))
                .is_err()
        {
            // Bound the Java/UI callback wait. This timeout reports that
            // teardown was not acknowledged; it does not prove GPU completion.
            log::warn!("Timed out waiting for embedded Felrax map surface teardown");
        }
    }
}

pub fn touch(value: usize, action: i32, id: i32, x: f32, y: f32) {
    if let Some(handle) = unsafe { handle(value) } {
        let _ = handle.sender.send(Command::Touch {
            action,
            id,
            x,
            y,
            queued_at: Instant::now(),
        });
    }
}

pub fn trim_memory(value: usize, aggressive: bool) {
    if let Some(handle) = unsafe { handle(value) } {
        let _ = handle.sender.send(Command::TrimMemory(aggressive));
    }
}

pub fn surface_ready(value: usize) -> bool {
    unsafe { handle(value) }.is_some_and(|handle| {
        matches!(
            handle.status.load(Ordering::Acquire),
            MAP_STATUS_FIRST_FRAME
        )
    })
}

pub fn surface_failed(value: usize) -> bool {
    unsafe { handle(value) }
        .is_some_and(|handle| handle.status.load(Ordering::Acquire) == MAP_STATUS_FAILED)
}

pub unsafe fn destroy(value: usize) {
    if value != 0 {
        drop(unsafe { Box::from_raw(value as *mut NativeMapViewHandle) });
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_FelraxMapView_nativeCreate(
    mut env: EnvUnowned<'_>,
    _view: JObject,
    data_dir: JString,
    pixels_per_point: jni::sys::jfloat,
    activity: JObject,
) -> jni::sys::jlong {
    env.with_env(|env| -> jni::errors::Result<jni::sys::jlong> {
        let data_dir = match data_dir.try_to_string(env) {
            Ok(value) => PathBuf::from(value),
            Err(error) => {
                log::error!("Unable to read Felrax map data directory: {error:?}");
                return Ok(0);
            }
        };
        let activity = match env.new_global_ref(activity) {
            Ok(activity) => Some(activity),
            Err(error) => {
                log::error!("Unable to retain Android Activity for IME: {error:?}");
                None
            }
        };
        Ok(create(data_dir, pixels_per_point.max(1.0), activity) as jni::sys::jlong)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_FelraxMapView_nativeSurfaceCreated(
    env: EnvUnowned<'_>,
    _view: JObject,
    handle_value: jni::sys::jlong,
    surface: JObject,
) {
    let raw_env = env.as_raw();
    let window =
        unsafe { ndk_sys::ANativeWindow_fromSurface(raw_env as *mut _, surface.as_raw() as _) };
    if !window.is_null() {
        surface_created(handle_value as usize, window as usize);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_FelraxMapView_nativeSurfaceChanged(
    _env: EnvUnowned<'_>,
    _view: JObject,
    handle_value: jni::sys::jlong,
    width: jint,
    height: jint,
) {
    surface_changed(
        handle_value as usize,
        width.max(1) as u32,
        height.max(1) as u32,
    );
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_FelraxMapView_nativeSurfaceDestroyed(
    _env: EnvUnowned<'_>,
    _view: JObject,
    handle_value: jni::sys::jlong,
) {
    surface_destroyed(handle_value as usize);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_FelraxMapView_nativeSurfaceReady(
    _env: EnvUnowned<'_>,
    _view: JObject,
    handle_value: jni::sys::jlong,
) -> jni::sys::jboolean {
    surface_ready(handle_value as usize)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_FelraxMapView_nativeSurfaceFailed(
    _env: EnvUnowned<'_>,
    _view: JObject,
    handle_value: jni::sys::jlong,
) -> jni::sys::jboolean {
    surface_failed(handle_value as usize)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_FelraxMapView_nativeTouch(
    _env: EnvUnowned<'_>,
    _view: JObject,
    handle_value: jni::sys::jlong,
    action: jint,
    id: jint,
    x: jni::sys::jfloat,
    y: jni::sys::jfloat,
) {
    touch(handle_value as usize, action, id, x, y);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_FelraxMapView_nativeMemoryTrim(
    _env: EnvUnowned<'_>,
    _view: JObject,
    handle_value: jni::sys::jlong,
    aggressive: jni::sys::jboolean,
) {
    trim_memory(handle_value as usize, aggressive);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_FelraxMapView_nativeDestroy(
    _env: EnvUnowned<'_>,
    _view: JObject,
    handle_value: jni::sys::jlong,
) {
    unsafe { destroy(handle_value as usize) };
}
