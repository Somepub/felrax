use anyhow::Error;
use std::collections::HashMap;
#[cfg(target_os = "linux")]
use std::hash::{Hash, Hasher};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, PhysicalSize};
use tauri_runtime::UserEvent;
use tauri_runtime::window::{CursorIcon, WindowId};
use tauri_runtime_wry::tao::event::{
    ElementState, Event, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent as TaoWindowEvent,
};
use tauri_runtime_wry::tao::event_loop::{ControlFlow, EventLoopProxy, EventLoopWindowTarget};
use tauri_runtime_wry::tao::keyboard::{Key, KeyCode};
use tauri_runtime_wry::{Context, PluginBuilder, WindowMessage};
use tauri_runtime_wry::{EventLoopIterationContext, Message, Plugin, WebContextStore};

use crate::egui_plugin::renderer::Renderer;
use crate::egui_plugin::{get_id_from_tao_id, get_label_from_tao_id};

type EguiWindowMap = Arc<Mutex<HashMap<String, EguiWindow>>>;

pub struct Builder {
    app: AppHandle,
}

impl Builder {
    pub fn new(app: AppHandle) -> Self {
        Self { app }
    }
}

impl<T: UserEvent> PluginBuilder<T> for Builder {
    type Plugin = EguiPlugin<T>;

    fn build(self, _: Context<T>) -> Self::Plugin {
        let egui_window_map: EguiWindowMap = Arc::new(Mutex::new(HashMap::new()));
        self.app.manage(egui_window_map.clone());
        EguiPlugin::new(egui_window_map)
    }
}

pub struct EguiPlugin<T: UserEvent> {
    windows: EguiWindowMap,
    _phantom: std::marker::PhantomData<T>,
}

impl<T: UserEvent> EguiPlugin<T> {
    fn new(windows: EguiWindowMap) -> Self {
        Self {
            windows,
            _phantom: std::marker::PhantomData,
        }
    }

    fn render_window(
        &mut self,
        label: String,
        window_id: WindowId,
        proxy: &EventLoopProxy<Message<T>>,
        queue_wait: Option<Duration>,
    ) {
        let egui_win = match self.windows.lock() {
            Ok(mut windows) => windows.remove(&label),
            Err(_) => {
                log::error!("Felrax egui window state is poisoned");
                None
            }
        };
        let Some(mut egui_win) = egui_win else {
            return;
        };

        let active = egui_win.active.load(Ordering::Acquire);
        if active != egui_win.last_active {
            log::trace!(
                "Felrax egui active state changed label={} active={}",
                label,
                active
            );
            egui_win.last_active = active;
            if active {
                egui_win.activation_frame_pending = true;
                egui_win
                    .redraw_requested_at
                    .get_or_insert_with(Instant::now);
            }
        }

        if !active {
            egui_win.redraw_requested_at = None;
            egui_win.redraw_signal.cancel_timer();
            self.reinsert_window(label, egui_win);
            return;
        }

        let frame_started = Instant::now();
        let redraw_wait = egui_win
            .redraw_requested_at
            .map(|requested_at| requested_at.elapsed());
        let first_frame = egui_win.first_frame_pending;
        let activation_frame = egui_win.activation_frame_pending;
        if let Some(last_frame_at) = egui_win.last_frame_at {
            let gap = last_frame_at.elapsed();
            if gap >= Duration::from_millis(50) {
                log::trace!(
                    "Felrax egui frame gap label={} gap_ms={}",
                    label,
                    gap.as_millis()
                );
            }
        }

        if !egui_win.repaint_callback_set {
            let redraw_signal = egui_win.redraw_signal.clone();
            let is_rendering = egui_win.redraw_signal.clone();
            let active = egui_win.active.clone();
            egui_win
                .context
                .set_request_repaint_callback(move |request| {
                    if !active.load(Ordering::Acquire) {
                        return;
                    }
                    let delay = if request.delay.is_zero()
                        && is_rendering.rendering.load(Ordering::Acquire)
                    {
                        Duration::from_millis(16)
                    } else {
                        request.delay
                    };
                    redraw_signal.request_after(delay);
                });
            egui_win.repaint_callback_set = true;
        }

        egui_win
            .redraw_signal
            .rendering
            .store(true, Ordering::Release);
        let raw_input = egui_win.take_egui_input();
        let render_state = egui_win.renderer.render_state();
        let egui_context = egui_win.context.clone();

        let ui_started = Instant::now();
        let egui::FullOutput {
            textures_delta,
            shapes,
            pixels_per_point,
            platform_output,
            ..
        } = egui_context.run_ui(raw_input, |ctx| {
            (egui_win.ui_fn)(ctx, &render_state);
        });
        let ui_elapsed = ui_started.elapsed();

        if let Err(error) = egui_win.handle_platform_output(&platform_output, window_id, proxy) {
            log::error!("Error handling Felrax platform output: {error}");
        }

        let paint_jobs = egui_win.context.tessellate(shapes, pixels_per_point);
        let screen_descriptor = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [egui_win.size.width, egui_win.size.height],
            pixels_per_point,
        };

        let renderer_started = Instant::now();
        let presented =
            egui_win
                .renderer
                .render_frame(screen_descriptor, paint_jobs, textures_delta);
        let renderer_elapsed = renderer_started.elapsed();
        egui_win
            .redraw_signal
            .rendering
            .store(false, Ordering::Release);

        if presented {
            egui_win.first_frame_pending = false;
            egui_win.activation_frame_pending = false;
            egui_win.failed_present_count = 0;
            egui_win.redraw_requested_at = None;
            egui_win.last_frame_at = Some(Instant::now());
        } else if egui_win.active.load(Ordering::Acquire) {
            egui_win.failed_present_count = egui_win.failed_present_count.saturating_add(1);
            let retry_ms = 20_u64
                .saturating_mul(1_u64 << egui_win.failed_present_count.saturating_sub(1).min(5));
            egui_win.redraw_signal.cancel_timer();
            egui_win
                .redraw_signal
                .request_after(Duration::from_millis(retry_ms.min(800)));
        }

        let frame_elapsed = frame_started.elapsed();
        if (first_frame || activation_frame) && presented {
            log::trace!(
                "Felrax egui frame label={} first_frame={} activation={} presented=true redraw_wait_ms={} queue_wait_ms={} ui_ms={} wgpu_ms={} total_ms={}",
                label,
                first_frame,
                activation_frame,
                redraw_wait.map_or(0, |wait| wait.as_millis()),
                queue_wait.map_or(0, |wait| wait.as_millis()),
                ui_elapsed.as_millis(),
                renderer_elapsed.as_millis(),
                frame_elapsed.as_millis()
            );
        } else if (first_frame || activation_frame)
            && !presented
            && egui_win.last_perf_log_at.elapsed() >= Duration::from_secs(1)
        {
            log::warn!(
                "Felrax egui frame label={} first_frame={} activation={} presented=false redraw_wait_ms={} queue_wait_ms={} ui_ms={} wgpu_ms={} total_ms={}",
                label,
                first_frame,
                activation_frame,
                redraw_wait.map_or(0, |wait| wait.as_millis()),
                queue_wait.map_or(0, |wait| wait.as_millis()),
                ui_elapsed.as_millis(),
                renderer_elapsed.as_millis(),
                frame_elapsed.as_millis()
            );
            egui_win.last_perf_log_at = Instant::now();
        }
        if (ui_elapsed >= Duration::from_millis(100)
            || renderer_elapsed >= Duration::from_millis(100)
            || frame_elapsed >= Duration::from_millis(100)
            || redraw_wait.is_some_and(|wait| wait >= Duration::from_millis(50))
            || queue_wait.is_some_and(|wait| wait >= Duration::from_millis(50)))
            && egui_win.last_perf_log_at.elapsed() >= Duration::from_secs(5)
        {
            log::warn!(
                "Felrax egui slow frame label={} presented={} redraw_wait_ms={} queue_wait_ms={} ui_ms={} wgpu_ms={} total_ms={}",
                label,
                presented,
                redraw_wait.map_or(0, |wait| wait.as_millis()),
                queue_wait.map_or(0, |wait| wait.as_millis()),
                ui_elapsed.as_millis(),
                renderer_elapsed.as_millis(),
                frame_elapsed.as_millis()
            );
            egui_win.last_perf_log_at = Instant::now();
        }

        self.reinsert_window(label, egui_win);
    }

    fn reinsert_window(&self, label: String, window: EguiWindow) {
        if let Ok(mut windows) = self.windows.lock() {
            windows.insert(label, window);
        } else {
            log::error!("Felrax egui window state is poisoned after rendering");
        }
    }
}

struct RedrawSignal {
    state: Mutex<RedrawState>,
    rendering: AtomicBool,
}

struct RedrawState {
    dispatcher: Option<Arc<dyn Fn() + Send + Sync>>,
    queued_at: Option<Instant>,
    pending: bool,
    deadline: Option<Instant>,
    timer: Option<tauri::async_runtime::JoinHandle<()>>,
}

impl RedrawSignal {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(RedrawState {
                dispatcher: None,
                queued_at: None,
                pending: false,
                deadline: None,
                timer: None,
            }),
            rendering: AtomicBool::new(false),
        })
    }

    fn set_dispatcher(&self, dispatcher: Arc<dyn Fn() + Send + Sync>) {
        let send = if let Ok(mut state) = self.state.lock() {
            if state.dispatcher.is_some() {
                return;
            }
            state.dispatcher = Some(dispatcher.clone());
            if state.pending && state.queued_at.is_none() {
                state.queued_at = Some(Instant::now());
                Some(dispatcher)
            } else {
                None
            }
        } else {
            None
        };
        if let Some(send) = send {
            send();
        }
    }

    fn request_now(&self) {
        let send = if let Ok(mut state) = self.state.lock() {
            state.pending = true;
            if state.queued_at.is_none() {
                if let Some(dispatcher) = state.dispatcher.clone() {
                    state.queued_at = Some(Instant::now());
                    Some(dispatcher)
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };
        if let Some(send) = send {
            send();
        }
    }

    fn request_after(self: &Arc<Self>, delay: Duration) {
        if delay.is_zero() {
            self.request_now();
            return;
        }
        let deadline = Instant::now() + delay;
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        if state.deadline.is_some_and(|at| at <= deadline) {
            return;
        }
        if let Some(timer) = state.timer.take() {
            timer.abort();
        }
        state.deadline = Some(deadline);
        let signal = Arc::downgrade(self);
        state.timer = Some(tauri::async_runtime::spawn(async move {
            tokio::time::sleep(delay).await;
            if let Some(signal) = signal.upgrade() {
                signal.fire_due(deadline);
            }
        }));
    }

    fn fire_due(&self, deadline: Instant) {
        let due = if let Ok(mut state) = self.state.lock() {
            if state.deadline == Some(deadline) {
                state.deadline = None;
                state.timer = None;
                true
            } else {
                false
            }
        } else {
            false
        };
        if due {
            self.request_now();
        }
    }

    fn take_event(&self) -> Option<Duration> {
        let mut state = self.state.lock().ok()?;
        let sent_at = state.queued_at.take()?;
        state.pending = false;
        Some(sent_at.elapsed())
    }

    fn cancel_timer(&self) {
        if let Ok(mut state) = self.state.lock() {
            if let Some(timer) = state.timer.take() {
                timer.abort();
            }
            state.deadline = None;
        }
    }
}

impl<T: UserEvent> Plugin<T> for EguiPlugin<T> {
    fn on_event(
        &mut self,
        event: &Event<Message<T>>,
        _event_loop: &EventLoopWindowTarget<Message<T>>,
        proxy: &EventLoopProxy<Message<T>>,
        _control_flow: &mut ControlFlow,
        context: EventLoopIterationContext<'_, T>,
        _: &WebContextStore,
    ) -> bool {
        match event {
            Event::MainEventsCleared => {
                let Ok(mut windows) = self.windows.lock() else {
                    return false;
                };
                let app_windows = context.windows.0.borrow();
                for (label, window) in windows.iter_mut() {
                    if let Some((window_id, _)) = app_windows
                        .iter()
                        .find(|(_, app_window)| app_window.label() == label)
                    {
                        let redraw_proxy = proxy.clone();
                        let window_id = *window_id;
                        window.redraw_signal.set_dispatcher(Arc::new(move || {
                            redraw_proxy
                                .send_event(Message::Window(
                                    window_id,
                                    WindowMessage::RequestRedraw,
                                ))
                                .ok();
                        }));
                        if window.initial_redraw_pending {
                            window.initial_redraw_pending = false;
                            window.redraw_signal.request_now();
                        }
                    }
                }
            }
            Event::UserEvent(Message::Window(window_id, WindowMessage::RequestRedraw)) => {
                let label = context
                    .windows
                    .0
                    .borrow()
                    .get(window_id)
                    .map(|window| window.label().to_string());
                if let Some(label) = label {
                    let redraw_signal = self.windows.lock().ok().and_then(|windows| {
                        windows
                            .get(&label)
                            .map(|window| window.redraw_signal.clone())
                    });
                    if let Some(redraw_signal) = redraw_signal {
                        if let Some(queue_wait) = redraw_signal.take_event() {
                            self.render_window(label, *window_id, proxy, Some(queue_wait));
                        }
                        return true;
                    }
                }
            }
            Event::WindowEvent {
                event, window_id, ..
            } => {
                if let Some(label) = get_label_from_tao_id(window_id, &context) {
                    let Ok(mut windows) = self.windows.lock() else {
                        log::error!("Felrax egui window state is poisoned");
                        return false;
                    };
                    if let Some(egui_win) = windows.get_mut(&label) {
                        match event {
                            TaoWindowEvent::Resized(size) => {
                                let render_size = egui_win.render_size(*size);
                                egui_win.size = render_size;
                                egui_win
                                    .renderer
                                    .resize(render_size.width, render_size.height);
                                egui_win.redraw_requested_at = Some(Instant::now());
                                egui_win.redraw_signal.request_now();
                                return true;
                            }
                            TaoWindowEvent::ScaleFactorChanged {
                                scale_factor,
                                new_inner_size,
                            } => {
                                egui_win.scale_factor = *scale_factor as f32;
                                egui_win.context.set_zoom_factor(egui_win.scale_factor);
                                let render_size = egui_win.render_size(**new_inner_size);
                                egui_win.size = render_size;
                                egui_win
                                    .renderer
                                    .resize(render_size.width, render_size.height);
                                egui_win.redraw_requested_at = Some(Instant::now());
                                egui_win.redraw_signal.request_now();
                                return true;
                            }
                            TaoWindowEvent::Focused(focused) => {
                                egui_win.egui_input.focused = *focused;
                                egui_win
                                    .egui_input
                                    .events
                                    .push(egui::Event::WindowFocused(*focused));
                                egui_win.redraw_requested_at = Some(Instant::now());
                                egui_win.redraw_signal.request_now();
                                return false;
                            }
                            _ => {
                                if !egui_win.active.load(Ordering::Acquire) {
                                    return false;
                                }
                                let consumed = egui_win.handle_event(event);
                                if consumed {
                                    egui_win.redraw_signal.request_now();
                                }
                                return consumed;
                            }
                        }
                    }
                }
            }
            Event::RedrawRequested(window_id) => {
                if let Some(label) = get_label_from_tao_id(window_id, &context)
                    && let Some(id) = get_id_from_tao_id(window_id, &context)
                {
                    let queue_wait = self.windows.lock().ok().and_then(|windows| {
                        windows
                            .get(&label)
                            .and_then(|window| window.redraw_signal.take_event())
                    });
                    self.render_window(label, id, proxy, queue_wait);
                }
            }
            &_ => {}
        }

        false
    }
}

struct EguiWindow {
    context: egui::Context,
    renderer: Renderer,
    clipboard: Option<arboard::Clipboard>,
    size: PhysicalSize<u32>,
    ui_fn: Box<dyn FnMut(&mut egui::Ui, &egui_wgpu::RenderState)>,
    start_time: Instant,
    egui_input: egui::RawInput,
    pointer_pos: Option<egui::Pos2>,
    scale_factor: f32,
    modifiers: egui::Modifiers,
    active: Arc<AtomicBool>,
    #[cfg(target_os = "linux")]
    gtk_primary_touch: Option<u64>,
    pointer_passthrough_top: f32,
    render_top_inset: f32,
    redraw_signal: Arc<RedrawSignal>,
    initial_redraw_pending: bool,
    repaint_callback_set: bool,
    last_active: bool,
    first_frame_pending: bool,
    activation_frame_pending: bool,
    redraw_requested_at: Option<Instant>,
    failed_present_count: u32,
    last_frame_at: Option<Instant>,
    last_perf_log_at: Instant,
    last_cursor_icon: Option<egui::CursorIcon>,
}

unsafe impl Send for EguiWindow {}
unsafe impl Sync for EguiWindow {}

impl EguiWindow {
    fn render_size(&self, host_size: PhysicalSize<u32>) -> PhysicalSize<u32> {
        let inset = (self.render_top_inset * self.scale_factor).ceil().max(0.0) as u32;
        PhysicalSize::new(
            host_size.width.max(1),
            host_size.height.saturating_sub(inset).max(1),
        )
    }

    fn handle_event(&mut self, event: &TaoWindowEvent) -> bool {
        match event {
            TaoWindowEvent::CursorMoved { position, .. } => {
                let pos = egui::Pos2::new(
                    position.x as f32 / self.scale_factor,
                    position.y as f32 / self.scale_factor,
                );
                self.pointer_pos = Some(pos);
                if pos.y < self.pointer_passthrough_top {
                    self.egui_input.events.push(egui::Event::PointerGone);
                    return false;
                }
                self.egui_input.events.push(egui::Event::PointerMoved(pos));
                true
            }
            TaoWindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = egui::Modifiers {
                    alt: modifiers.alt_key(),
                    ctrl: modifiers.control_key(),
                    shift: modifiers.shift_key(),
                    #[cfg(target_os = "macos")]
                    mac_cmd: modifiers.super_key(),
                    #[cfg(target_os = "macos")]
                    command: modifiers.super_key(),
                    #[cfg(not(target_os = "macos"))]
                    mac_cmd: false,
                    #[cfg(not(target_os = "macos"))]
                    command: modifiers.control_key(),
                };
                self.egui_input.modifiers = self.modifiers;
                true
            }
            TaoWindowEvent::MouseInput { state, button, .. } => {
                if self
                    .pointer_pos
                    .is_some_and(|position| position.y < self.pointer_passthrough_top)
                {
                    return false;
                }
                let pressed = *state == ElementState::Pressed;
                let button = match button {
                    MouseButton::Left => egui::PointerButton::Primary,
                    MouseButton::Right => egui::PointerButton::Secondary,
                    MouseButton::Middle => egui::PointerButton::Middle,
                    _ => return false,
                };

                let Some(pos) = self.pointer_pos else {
                    return false;
                };

                self.egui_input.events.push(egui::Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers: self.modifiers,
                });
                true
            }
            TaoWindowEvent::CursorLeft { .. } => {
                self.egui_input.events.push(egui::Event::PointerGone);
                true
            }
            TaoWindowEvent::MouseWheel { delta, .. } => {
                if self
                    .pointer_pos
                    .is_some_and(|position| position.y < self.pointer_passthrough_top)
                {
                    return false;
                }
                let (unit, delta) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => {
                        (egui::MouseWheelUnit::Line, egui::vec2(*x, *y))
                    }
                    MouseScrollDelta::PixelDelta(pos) => (
                        egui::MouseWheelUnit::Point,
                        egui::vec2(
                            pos.x as f32 / self.scale_factor,
                            pos.y as f32 / self.scale_factor,
                        ),
                    ),
                    _ => (egui::MouseWheelUnit::Point, egui::Vec2::ZERO),
                };
                self.egui_input.events.push(egui::Event::MouseWheel {
                    unit,
                    delta,
                    phase: egui::TouchPhase::Move,
                    modifiers: self.modifiers,
                });
                true
            }
            TaoWindowEvent::KeyboardInput { event, .. } => self.handle_keyboard_event(event),
            _ => false,
        }
    }

    fn handle_keyboard_event(&mut self, event: &KeyEvent) -> bool {
        let pressed = event.state == ElementState::Pressed;
        let mut handled = false;

        if matches!(event.logical_key, Key::Shift) {
            self.modifiers.shift = pressed;
            self.egui_input.modifiers = self.modifiers;
        }

        log::debug!(
            "Felrax egui keyboard event logical={:?} text={:?} shift={} pressed={}",
            event.logical_key,
            event.text,
            self.modifiers.shift,
            pressed
        );

        let logical_key = translate_logical_key(&event.logical_key);
        let physical_key = translate_physical_key(&event.physical_key);
        let active_key = logical_key.or(physical_key);

        if pressed {
            if let Some(key) = active_key {
                if is_cut_command(self.modifiers, key) {
                    self.egui_input.events.push(egui::Event::Cut);
                    return true;
                }
                if is_copy_command(self.modifiers, key) {
                    self.egui_input.events.push(egui::Event::Copy);
                    return true;
                }
                if is_paste_command(self.modifiers, key) {
                    if let Some(text) = self.clipboard_text() {
                        if !text.is_empty() {
                            self.egui_input.events.push(egui::Event::Paste(text));
                        }
                    }
                    return true;
                }
            }
        }

        if pressed {
            if let Some(text) = keyboard_text(event, self.modifiers) {
                self.egui_input.events.push(egui::Event::Text(text));
                handled = true;
            }
        }

        if let Some(key) = active_key {
            self.egui_input.events.push(egui::Event::Key {
                key,
                physical_key,
                pressed,
                repeat: event.repeat,
                modifiers: self.modifiers,
            });
            handled = true;
        }

        handled
    }

    fn clipboard_text(&mut self) -> Option<String> {
        let clipboard = self.clipboard.as_mut()?;
        match clipboard.get_text() {
            Ok(text) => Some(text.replace("\r\n", "\n")),
            Err(error) => {
                log::warn!("Felrax egui clipboard paste failed: {error}");
                None
            }
        }
    }

    fn handle_platform_output(
        &mut self,
        platform_output: &egui::PlatformOutput,
        window_id: tauri_runtime::window::WindowId,
        proxy: &EventLoopProxy<Message<impl UserEvent>>,
    ) -> Result<(), Error> {
        let cursor_icon = platform_output.cursor_icon;
        if self.last_cursor_icon != Some(cursor_icon) {
            self.last_cursor_icon = Some(cursor_icon);
            let tauri_cursor = egui_cursor_to_tauri_cursor(cursor_icon);
            if let Err(error) = proxy.send_event(Message::Window(
                window_id,
                WindowMessage::SetCursorIcon(tauri_cursor),
            )) {
                log::error!("Failed to set Felrax cursor: {error}");
            }
        }

        for command in &platform_output.commands {
            match command {
                egui::output::OutputCommand::CopyText(text) => {
                    if let Some(clipboard) = self.clipboard.as_mut() {
                        if let Err(error) = clipboard.set_text(text.clone()) {
                            log::warn!("Felrax egui clipboard copy failed: {error}");
                        }
                    }
                }
                egui::output::OutputCommand::CopyImage(image) => {
                    log::debug!(
                        "Felrax egui clipboard image copy ignored: {}x{}",
                        image.width(),
                        image.height()
                    );
                }
                egui::output::OutputCommand::OpenUrl(url) => {
                    println!(
                        "URL open requested: {} (target: {:?})",
                        url.url, url.new_tab
                    );
                }
            }
        }

        Ok(())
    }

    fn take_egui_input(&mut self) -> egui::RawInput {
        let mut input = std::mem::take(&mut self.egui_input);
        input.time = Some(self.start_time.elapsed().as_secs_f64());
        input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(
                self.size.width as f32 / self.scale_factor,
                self.size.height as f32 / self.scale_factor,
            ),
        ));
        input
    }
}

#[cfg(target_os = "linux")]
fn with_gtk_egui_window(
    windows: &EguiWindowMap,
    label: &str,
    update: impl FnOnce(&mut EguiWindow),
) {
    let redraw = windows.lock().ok().and_then(|mut windows| {
        let window = windows.get_mut(label)?;
        if !window.active.load(Ordering::Acquire) {
            return None;
        }
        update(window);
        Some(window.redraw_signal.clone())
    });
    if let Some(redraw) = redraw {
        redraw.request_now();
    }
}

#[cfg(target_os = "linux")]
fn gtk_modifiers(state: gtk::gdk::ModifierType) -> egui::Modifiers {
    let command = state.contains(gtk::gdk::ModifierType::CONTROL_MASK);
    egui::Modifiers {
        alt: state.contains(gtk::gdk::ModifierType::MOD1_MASK),
        ctrl: command,
        shift: state.contains(gtk::gdk::ModifierType::SHIFT_MASK),
        mac_cmd: false,
        command,
    }
}

#[cfg(target_os = "linux")]
fn gtk_pointer_button(
    windows: &EguiWindowMap,
    label: &str,
    event: &gtk::gdk::EventButton,
    pressed: bool,
) -> gtk::glib::Propagation {
    let (x, y) = event.position();
    let pos = egui::Pos2::new(x as f32, y as f32);
    let modifiers = gtk_modifiers(event.state());
    let button = match event.button() {
        1 => egui::PointerButton::Primary,
        2 => egui::PointerButton::Middle,
        3 => egui::PointerButton::Secondary,
        _ => return gtk::glib::Propagation::Stop,
    };
    with_gtk_egui_window(windows, label, |window| {
        window.pointer_pos = Some(pos);
        window.modifiers = modifiers;
        window.egui_input.modifiers = modifiers;
        window
            .egui_input
            .events
            .push(egui::Event::PointerMoved(pos));
        window.egui_input.events.push(egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers,
        });
    });
    gtk::glib::Propagation::Stop
}

#[cfg(target_os = "linux")]
fn gtk_touch_event(windows: &EguiWindowMap, label: &str, event: &gtk::gdk::EventTouch) {
    let pointer_emulated = event.is_emulating_pointer();
    let (x, y) = event.position();
    let pos = egui::Pos2::new(x as f32, y as f32);
    let modifiers = gtk_modifiers(event.state());
    let touch_id = event
        .event_sequence()
        .map(|sequence| {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            sequence.hash(&mut hasher);
            hasher.finish()
        })
        .unwrap_or(0);
    let (phase, pointer_pressed, pointer_released) = match event.event_type() {
        gtk::gdk::EventType::TouchBegin => (egui::TouchPhase::Start, true, false),
        gtk::gdk::EventType::TouchUpdate => (egui::TouchPhase::Move, false, false),
        gtk::gdk::EventType::TouchEnd => (egui::TouchPhase::End, false, true),
        gtk::gdk::EventType::TouchCancel => (egui::TouchPhase::Cancel, false, true),
        _ => return,
    };

    with_gtk_egui_window(windows, label, |window| {
        window.modifiers = modifiers;
        window.egui_input.modifiers = modifiers;
        window.egui_input.events.push(egui::Event::Touch {
            device_id: egui::TouchDeviceId(0),
            id: egui::TouchId(touch_id),
            phase,
            pos,
            force: None,
        });

        if !pointer_emulated && pointer_pressed && window.gtk_primary_touch.is_none() {
            window.gtk_primary_touch = Some(touch_id);
            window.pointer_pos = Some(pos);
            window
                .egui_input
                .events
                .push(egui::Event::PointerMoved(pos));
            window.egui_input.events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers,
            });
        } else if !pointer_emulated && window.gtk_primary_touch == Some(touch_id) {
            window.pointer_pos = Some(pos);
            window
                .egui_input
                .events
                .push(egui::Event::PointerMoved(pos));
            if pointer_released {
                window.egui_input.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers,
                });
                window.egui_input.events.push(egui::Event::PointerGone);
                window.gtk_primary_touch = None;
            }
        }
    });
}

#[cfg(target_os = "linux")]
fn gtk_key_event(
    windows: &EguiWindowMap,
    label: &str,
    keyval: gtk::gdk::keys::Key,
    state: gtk::gdk::ModifierType,
    pressed: bool,
) -> gtk::glib::Propagation {
    let key_name = keyval.name().map(|name| name.to_string());
    let mut modifiers = gtk_modifiers(state);
    match key_name.as_deref() {
        Some("Shift_L" | "Shift_R") => modifiers.shift = pressed,
        Some("Control_L" | "Control_R") => {
            modifiers.ctrl = pressed;
            modifiers.command = pressed;
        }
        Some("Alt_L" | "Alt_R") => modifiers.alt = pressed,
        _ => {}
    }
    let key = gtk_key_to_egui(keyval, key_name.as_deref());
    with_gtk_egui_window(windows, label, |window| {
        window.modifiers = modifiers;
        window.egui_input.modifiers = modifiers;
        let Some(key) = key else {
            return;
        };

        if pressed {
            if is_cut_command(modifiers, key) {
                window.egui_input.events.push(egui::Event::Cut);
                return;
            }
            if is_copy_command(modifiers, key) {
                window.egui_input.events.push(egui::Event::Copy);
                return;
            }
            if is_paste_command(modifiers, key) {
                if let Some(text) = window.clipboard_text() {
                    if !text.is_empty() {
                        window.egui_input.events.push(egui::Event::Paste(text));
                    }
                }
                return;
            }
            if !modifiers.ctrl && !modifiers.command && !modifiers.alt {
                if let Some(character) = keyval
                    .to_unicode()
                    .filter(|character| is_printable(*character))
                {
                    window
                        .egui_input
                        .events
                        .push(egui::Event::Text(character.to_string()));
                }
            }
        }

        window.egui_input.events.push(egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        });
    });
    gtk::glib::Propagation::Stop
}

#[cfg(target_os = "linux")]
fn gtk_key_to_egui(keyval: gtk::gdk::keys::Key, key_name: Option<&str>) -> Option<egui::Key> {
    let named = match key_name? {
        "Left" => Some(egui::Key::ArrowLeft),
        "Right" => Some(egui::Key::ArrowRight),
        "Up" => Some(egui::Key::ArrowUp),
        "Down" => Some(egui::Key::ArrowDown),
        "Escape" => Some(egui::Key::Escape),
        "Tab" => Some(egui::Key::Tab),
        "BackSpace" => Some(egui::Key::Backspace),
        "Return" | "KP_Enter" => Some(egui::Key::Enter),
        "space" => Some(egui::Key::Space),
        "Insert" => Some(egui::Key::Insert),
        "Delete" => Some(egui::Key::Delete),
        "Home" => Some(egui::Key::Home),
        "End" => Some(egui::Key::End),
        "Page_Up" | "Prior" => Some(egui::Key::PageUp),
        "Page_Down" | "Next" => Some(egui::Key::PageDown),
        "F1" => Some(egui::Key::F1),
        "F2" => Some(egui::Key::F2),
        "F3" => Some(egui::Key::F3),
        "F4" => Some(egui::Key::F4),
        "F5" => Some(egui::Key::F5),
        "F6" => Some(egui::Key::F6),
        "F7" => Some(egui::Key::F7),
        "F8" => Some(egui::Key::F8),
        "F9" => Some(egui::Key::F9),
        "F10" => Some(egui::Key::F10),
        "F11" => Some(egui::Key::F11),
        "F12" => Some(egui::Key::F12),
        _ => None,
    };
    named.or_else(|| {
        let character = keyval.to_unicode()?;
        let character = character.to_string();
        let logical = Key::Character(&character);
        translate_logical_key(&logical)
    })
}

fn translate_logical_key(key: &Key) -> Option<egui::Key> {
    match key {
        Key::Character(ch) => {
            let ch = ch.chars().next()?;
            match ch {
                'a'..='z' | 'A'..='Z' => {
                    let key_char = ch.to_ascii_uppercase();
                    match key_char {
                        'A' => Some(egui::Key::A),
                        'B' => Some(egui::Key::B),
                        'C' => Some(egui::Key::C),
                        'D' => Some(egui::Key::D),
                        'E' => Some(egui::Key::E),
                        'F' => Some(egui::Key::F),
                        'G' => Some(egui::Key::G),
                        'H' => Some(egui::Key::H),
                        'I' => Some(egui::Key::I),
                        'J' => Some(egui::Key::J),
                        'K' => Some(egui::Key::K),
                        'L' => Some(egui::Key::L),
                        'M' => Some(egui::Key::M),
                        'N' => Some(egui::Key::N),
                        'O' => Some(egui::Key::O),
                        'P' => Some(egui::Key::P),
                        'Q' => Some(egui::Key::Q),
                        'R' => Some(egui::Key::R),
                        'S' => Some(egui::Key::S),
                        'T' => Some(egui::Key::T),
                        'U' => Some(egui::Key::U),
                        'V' => Some(egui::Key::V),
                        'W' => Some(egui::Key::W),
                        'X' => Some(egui::Key::X),
                        'Y' => Some(egui::Key::Y),
                        'Z' => Some(egui::Key::Z),
                        _ => None,
                    }
                }
                '0'..='9' => match ch {
                    '0' => Some(egui::Key::Num0),
                    '1' => Some(egui::Key::Num1),
                    '2' => Some(egui::Key::Num2),
                    '3' => Some(egui::Key::Num3),
                    '4' => Some(egui::Key::Num4),
                    '5' => Some(egui::Key::Num5),
                    '6' => Some(egui::Key::Num6),
                    '7' => Some(egui::Key::Num7),
                    '8' => Some(egui::Key::Num8),
                    '9' => Some(egui::Key::Num9),
                    _ => None,
                },
                ' ' => Some(egui::Key::Space),
                ':' => Some(egui::Key::Colon),
                ',' => Some(egui::Key::Comma),
                '\\' => Some(egui::Key::Backslash),
                '/' => Some(egui::Key::Slash),
                '|' => Some(egui::Key::Pipe),
                '?' => Some(egui::Key::Questionmark),
                '!' => Some(egui::Key::Exclamationmark),
                '[' => Some(egui::Key::OpenBracket),
                ']' => Some(egui::Key::CloseBracket),
                '{' => Some(egui::Key::OpenCurlyBracket),
                '}' => Some(egui::Key::CloseCurlyBracket),
                '`' => Some(egui::Key::Backtick),
                '-' => Some(egui::Key::Minus),
                '.' => Some(egui::Key::Period),
                '+' => Some(egui::Key::Plus),
                '=' => Some(egui::Key::Equals),
                ';' => Some(egui::Key::Semicolon),
                '\'' => Some(egui::Key::Quote),
                _ => None,
            }
        }
        _ => None,
    }
}

fn translate_physical_key(key: &KeyCode) -> Option<egui::Key> {
    match key {
        KeyCode::ArrowDown => Some(egui::Key::ArrowDown),
        KeyCode::ArrowLeft => Some(egui::Key::ArrowLeft),
        KeyCode::ArrowRight => Some(egui::Key::ArrowRight),
        KeyCode::ArrowUp => Some(egui::Key::ArrowUp),
        KeyCode::Escape => Some(egui::Key::Escape),
        KeyCode::Tab => Some(egui::Key::Tab),
        KeyCode::Backspace => Some(egui::Key::Backspace),
        KeyCode::Delete => Some(egui::Key::Delete),
        KeyCode::Enter | KeyCode::NumpadEnter => Some(egui::Key::Enter),
        KeyCode::Space => Some(egui::Key::Space),
        KeyCode::Insert => Some(egui::Key::Insert),
        KeyCode::Home => Some(egui::Key::Home),
        KeyCode::End => Some(egui::Key::End),
        KeyCode::PageUp => Some(egui::Key::PageUp),
        KeyCode::PageDown => Some(egui::Key::PageDown),
        KeyCode::Comma => Some(egui::Key::Comma),
        KeyCode::Period => Some(egui::Key::Period),
        KeyCode::Semicolon => Some(egui::Key::Semicolon),
        KeyCode::Backslash => Some(egui::Key::Backslash),
        KeyCode::Slash | KeyCode::NumpadDivide => Some(egui::Key::Slash),
        KeyCode::BracketLeft => Some(egui::Key::OpenBracket),
        KeyCode::BracketRight => Some(egui::Key::CloseBracket),
        KeyCode::Backquote => Some(egui::Key::Backtick),
        KeyCode::Quote => Some(egui::Key::Quote),
        KeyCode::Cut => Some(egui::Key::Cut),
        KeyCode::Copy => Some(egui::Key::Copy),
        KeyCode::Paste => Some(egui::Key::Paste),
        KeyCode::Minus | KeyCode::NumpadSubtract => Some(egui::Key::Minus),
        KeyCode::NumpadAdd => Some(egui::Key::Plus),
        KeyCode::Equal => Some(egui::Key::Equals),
        KeyCode::Digit0 | KeyCode::Numpad0 => Some(egui::Key::Num0),
        KeyCode::Digit1 | KeyCode::Numpad1 => Some(egui::Key::Num1),
        KeyCode::Digit2 | KeyCode::Numpad2 => Some(egui::Key::Num2),
        KeyCode::Digit3 | KeyCode::Numpad3 => Some(egui::Key::Num3),
        KeyCode::Digit4 | KeyCode::Numpad4 => Some(egui::Key::Num4),
        KeyCode::Digit5 | KeyCode::Numpad5 => Some(egui::Key::Num5),
        KeyCode::Digit6 | KeyCode::Numpad6 => Some(egui::Key::Num6),
        KeyCode::Digit7 | KeyCode::Numpad7 => Some(egui::Key::Num7),
        KeyCode::Digit8 | KeyCode::Numpad8 => Some(egui::Key::Num8),
        KeyCode::Digit9 | KeyCode::Numpad9 => Some(egui::Key::Num9),
        KeyCode::KeyA => Some(egui::Key::A),
        KeyCode::KeyB => Some(egui::Key::B),
        KeyCode::KeyC => Some(egui::Key::C),
        KeyCode::KeyD => Some(egui::Key::D),
        KeyCode::KeyE => Some(egui::Key::E),
        KeyCode::KeyF => Some(egui::Key::F),
        KeyCode::KeyG => Some(egui::Key::G),
        KeyCode::KeyH => Some(egui::Key::H),
        KeyCode::KeyI => Some(egui::Key::I),
        KeyCode::KeyJ => Some(egui::Key::J),
        KeyCode::KeyK => Some(egui::Key::K),
        KeyCode::KeyL => Some(egui::Key::L),
        KeyCode::KeyM => Some(egui::Key::M),
        KeyCode::KeyN => Some(egui::Key::N),
        KeyCode::KeyO => Some(egui::Key::O),
        KeyCode::KeyP => Some(egui::Key::P),
        KeyCode::KeyQ => Some(egui::Key::Q),
        KeyCode::KeyR => Some(egui::Key::R),
        KeyCode::KeyS => Some(egui::Key::S),
        KeyCode::KeyT => Some(egui::Key::T),
        KeyCode::KeyU => Some(egui::Key::U),
        KeyCode::KeyV => Some(egui::Key::V),
        KeyCode::KeyW => Some(egui::Key::W),
        KeyCode::KeyX => Some(egui::Key::X),
        KeyCode::KeyY => Some(egui::Key::Y),
        KeyCode::KeyZ => Some(egui::Key::Z),
        KeyCode::F1 => Some(egui::Key::F1),
        KeyCode::F2 => Some(egui::Key::F2),
        KeyCode::F3 => Some(egui::Key::F3),
        KeyCode::F4 => Some(egui::Key::F4),
        KeyCode::F5 => Some(egui::Key::F5),
        KeyCode::F6 => Some(egui::Key::F6),
        KeyCode::F7 => Some(egui::Key::F7),
        KeyCode::F8 => Some(egui::Key::F8),
        KeyCode::F9 => Some(egui::Key::F9),
        KeyCode::F10 => Some(egui::Key::F10),
        KeyCode::F11 => Some(egui::Key::F11),
        KeyCode::F12 => Some(egui::Key::F12),
        _ => None,
    }
}

fn is_printable(character: char) -> bool {
    !character.is_ascii_control()
        && !(''..='').contains(&character)
        && !('󰀀'..='󿿽').contains(&character)
        && !('􀀀'..='􏿽').contains(&character)
}

fn keyboard_text(event: &KeyEvent, modifiers: egui::Modifiers) -> Option<String> {
    if modifiers.ctrl || modifiers.command || modifiers.mac_cmd {
        return None;
    }

    let text = event.text.or_else(|| match &event.logical_key {
        Key::Character(text) => Some(text.as_ref()),
        _ => None,
    })?;
    let mut text = text
        .chars()
        .filter(|character| is_printable(*character))
        .collect::<String>();
    if text.is_empty() {
        return None;
    }

    if modifiers.shift {
        if let Some((plain, shifted)) = shifted_physical_text(&event.physical_key) {
            if text == plain {
                text.clear();
                text.push_str(shifted);
            }
        }
    }

    Some(text)
}

fn shifted_physical_text(key: &KeyCode) -> Option<(&'static str, &'static str)> {
    match key {
        KeyCode::KeyA => Some(("a", "A")),
        KeyCode::KeyB => Some(("b", "B")),
        KeyCode::KeyC => Some(("c", "C")),
        KeyCode::KeyD => Some(("d", "D")),
        KeyCode::KeyE => Some(("e", "E")),
        KeyCode::KeyF => Some(("f", "F")),
        KeyCode::KeyG => Some(("g", "G")),
        KeyCode::KeyH => Some(("h", "H")),
        KeyCode::KeyI => Some(("i", "I")),
        KeyCode::KeyJ => Some(("j", "J")),
        KeyCode::KeyK => Some(("k", "K")),
        KeyCode::KeyL => Some(("l", "L")),
        KeyCode::KeyM => Some(("m", "M")),
        KeyCode::KeyN => Some(("n", "N")),
        KeyCode::KeyO => Some(("o", "O")),
        KeyCode::KeyP => Some(("p", "P")),
        KeyCode::KeyQ => Some(("q", "Q")),
        KeyCode::KeyR => Some(("r", "R")),
        KeyCode::KeyS => Some(("s", "S")),
        KeyCode::KeyT => Some(("t", "T")),
        KeyCode::KeyU => Some(("u", "U")),
        KeyCode::KeyV => Some(("v", "V")),
        KeyCode::KeyW => Some(("w", "W")),
        KeyCode::KeyX => Some(("x", "X")),
        KeyCode::KeyY => Some(("y", "Y")),
        KeyCode::KeyZ => Some(("z", "Z")),
        KeyCode::Digit0 => Some(("0", ")")),
        KeyCode::Digit1 => Some(("1", "!")),
        KeyCode::Digit2 => Some(("2", "@")),
        KeyCode::Digit3 => Some(("3", "#")),
        KeyCode::Digit4 => Some(("4", "$")),
        KeyCode::Digit5 => Some(("5", "%")),
        KeyCode::Digit6 => Some(("6", "^")),
        KeyCode::Digit7 => Some(("7", "&")),
        KeyCode::Digit8 => Some(("8", "*")),
        KeyCode::Digit9 => Some(("9", "(")),
        KeyCode::Backquote => Some(("`", "~")),
        KeyCode::Minus => Some(("-", "_")),
        KeyCode::Equal => Some(("=", "+")),
        KeyCode::BracketLeft => Some(("[", "{")),
        KeyCode::BracketRight => Some(("]", "}")),
        KeyCode::Backslash => Some(("\\", "|")),
        KeyCode::Semicolon => Some((";", ":")),
        KeyCode::Quote => Some(("'", "\"")),
        KeyCode::Comma => Some((",", "<")),
        KeyCode::Period => Some((".", ">")),
        KeyCode::Slash => Some(("/", "?")),
        _ => None,
    }
}

fn is_cut_command(modifiers: egui::Modifiers, key: egui::Key) -> bool {
    key == egui::Key::Cut
        || (modifiers.command && key == egui::Key::X)
        || (cfg!(target_os = "windows") && modifiers.shift && key == egui::Key::Delete)
}

fn is_copy_command(modifiers: egui::Modifiers, key: egui::Key) -> bool {
    key == egui::Key::Copy
        || (modifiers.command && key == egui::Key::C)
        || (cfg!(target_os = "windows") && modifiers.ctrl && key == egui::Key::Insert)
}

fn is_paste_command(modifiers: egui::Modifiers, key: egui::Key) -> bool {
    key == egui::Key::Paste
        || (modifiers.command && key == egui::Key::V)
        || (cfg!(target_os = "windows") && modifiers.shift && key == egui::Key::Insert)
}

fn egui_cursor_to_tauri_cursor(egui_cursor: egui::CursorIcon) -> CursorIcon {
    match egui_cursor {
        egui::CursorIcon::Default => CursorIcon::Default,
        egui::CursorIcon::None => CursorIcon::Default,
        egui::CursorIcon::ContextMenu => CursorIcon::ContextMenu,
        egui::CursorIcon::Help => CursorIcon::Help,
        egui::CursorIcon::PointingHand => CursorIcon::Hand,
        egui::CursorIcon::Progress => CursorIcon::Progress,
        egui::CursorIcon::Wait => CursorIcon::Wait,
        egui::CursorIcon::Cell => CursorIcon::Cell,
        egui::CursorIcon::Crosshair => CursorIcon::Crosshair,
        egui::CursorIcon::Text => CursorIcon::Text,
        egui::CursorIcon::VerticalText => CursorIcon::VerticalText,
        egui::CursorIcon::Alias => CursorIcon::Alias,
        egui::CursorIcon::Copy => CursorIcon::Copy,
        egui::CursorIcon::Move => CursorIcon::Move,
        egui::CursorIcon::NoDrop => CursorIcon::NoDrop,
        egui::CursorIcon::NotAllowed => CursorIcon::NotAllowed,
        egui::CursorIcon::Grab => CursorIcon::Grab,
        egui::CursorIcon::Grabbing => CursorIcon::Grabbing,
        egui::CursorIcon::AllScroll => CursorIcon::AllScroll,
        egui::CursorIcon::ResizeHorizontal => CursorIcon::EwResize,
        egui::CursorIcon::ResizeNeSw => CursorIcon::NeswResize,
        egui::CursorIcon::ResizeNwSe => CursorIcon::NwseResize,
        egui::CursorIcon::ResizeVertical => CursorIcon::NsResize,
        egui::CursorIcon::ZoomIn => CursorIcon::ZoomIn,
        egui::CursorIcon::ZoomOut => CursorIcon::ZoomOut,
        _ => CursorIcon::Default,
    }
}

pub trait AppHandleExt {
    fn start_controlled_egui_for_window_with_render_state_and_init(
        &self,
        label: &str,
        active: Arc<AtomicBool>,
        pointer_passthrough_top: f32,
        initialize: Option<Box<dyn FnOnce(&egui::Context, &egui_wgpu::RenderState)>>,
        ui_fn: Box<dyn FnMut(&mut egui::Ui, &egui_wgpu::RenderState)>,
    ) -> Result<(), Error>;

    #[cfg(target_os = "linux")]
    fn start_controlled_egui_for_gtk_area_with_render_state_and_init(
        &self,
        label: &str,
        area: gtk::DrawingArea,
        active: Arc<AtomicBool>,
        render_top_inset: f32,
        initialize: Option<Box<dyn FnOnce(&egui::Context, &egui_wgpu::RenderState)>>,
        ui_fn: Box<dyn FnMut(&mut egui::Ui, &egui_wgpu::RenderState)>,
    ) -> Result<(), Error>;

    fn request_egui_redraw(&self, label: &str) -> Result<(), Error>;
}

impl AppHandleExt for AppHandle {
    fn start_controlled_egui_for_window_with_render_state_and_init(
        &self,
        label: &str,
        active: Arc<AtomicBool>,
        pointer_passthrough_top: f32,
        initialize: Option<Box<dyn FnOnce(&egui::Context, &egui_wgpu::RenderState)>>,
        ui_fn: Box<dyn FnMut(&mut egui::Ui, &egui_wgpu::RenderState)>,
    ) -> Result<(), Error> {
        #[cfg(target_os = "linux")]
        use gtk::prelude::WidgetExt;

        let egui_windows = self
            .try_state::<EguiWindowMap>()
            .ok_or(Error::msg("TauriPluginEgui is not initialized"))?;

        let window = self
            .get_window(label)
            .ok_or(Error::msg("No Window found with the provided label."))?;
        let was_visible = window.is_visible().unwrap_or(true);

        #[cfg(target_os = "linux")]
        let native_window = if !was_visible {
            Some(window.gtk_window()?)
        } else {
            None
        };

        #[cfg(target_os = "linux")]
        if let Some(native_window) = native_window.as_ref() {
            native_window.realize();
            native_window.show_all();
            while gtk::events_pending() {
                gtk::main_iteration();
            }
        }

        #[cfg(not(target_os = "linux"))]
        if !was_visible {
            window.show()?;
        }

        let scale_factor = window.scale_factor().unwrap_or(1.0) as f32;
        let size = window.inner_size()?;
        let PhysicalSize { width, height } = size;

        let context = egui::Context::default();
        context.set_zoom_factor(scale_factor);
        context.add_plugin(egui::text_selection::LabelSelectionState::default());
        let renderer_window = window.clone();
        let renderer_result = tauri::async_runtime::block_on(async move {
            Renderer::new(renderer_window, width, height).await
        })
        .map_err(|error| Error::msg(format!("Felrax renderer initialization failed: {error:?}")));

        #[cfg(target_os = "linux")]
        if let Some(native_window) = native_window {
            native_window.hide();
            if !was_visible {
                window.hide()?;
            }
        }

        #[cfg(not(target_os = "linux"))]
        if !was_visible {
            window.hide()?;
        }
        let renderer = renderer_result?;
        if let Some(initialize) = initialize {
            let render_state = renderer.render_state();
            initialize(&context, &render_state);
        }
        let initial_active = active.load(Ordering::Acquire);

        let mut managed_windows = egui_windows
            .lock()
            .map_err(|_| Error::msg("Felrax egui window state is poisoned"))?;
        managed_windows.insert(
            label.to_string(),
            EguiWindow {
                context,
                renderer,
                clipboard: arboard::Clipboard::new().ok(),
                ui_fn,
                size,
                start_time: Instant::now(),
                egui_input: egui::RawInput::default(),
                pointer_pos: None,
                scale_factor,
                modifiers: egui::Modifiers::NONE,
                active,
                #[cfg(target_os = "linux")]
                gtk_primary_touch: None,
                pointer_passthrough_top: pointer_passthrough_top.max(0.0),
                render_top_inset: 0.0,
                redraw_signal: RedrawSignal::new(),
                initial_redraw_pending: true,
                repaint_callback_set: false,
                last_active: initial_active,
                first_frame_pending: true,
                activation_frame_pending: false,
                redraw_requested_at: Some(Instant::now()),
                failed_present_count: 0,
                last_frame_at: None,
                last_perf_log_at: Instant::now(),
                last_cursor_icon: None,
            },
        );

        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn start_controlled_egui_for_gtk_area_with_render_state_and_init(
        &self,
        label: &str,
        area: gtk::DrawingArea,
        active: Arc<AtomicBool>,
        render_top_inset: f32,
        initialize: Option<Box<dyn FnOnce(&egui::Context, &egui_wgpu::RenderState)>>,
        ui_fn: Box<dyn FnMut(&mut egui::Ui, &egui_wgpu::RenderState)>,
    ) -> Result<(), Error> {
        use gtk::prelude::WidgetExt;

        let egui_windows = self
            .try_state::<EguiWindowMap>()
            .ok_or(Error::msg("TauriPluginEgui is not initialized"))?;
        let window = self
            .get_window(label)
            .ok_or(Error::msg("No Window found with the provided label."))?;
        let scale_factor = window.scale_factor().unwrap_or(1.0) as f32;
        let host_size = window.inner_size()?;
        let inset = (render_top_inset * scale_factor).ceil().max(0.0) as u32;
        let size = PhysicalSize::new(
            host_size.width.max(1),
            host_size.height.saturating_sub(inset).max(1),
        );
        let area_for_destroy = area.clone();
        area.realize();
        while gtk::events_pending() {
            gtk::main_iteration();
        }
        let width = size.width;
        let height = size.height;
        let renderer = tauri::async_runtime::block_on(async move {
            Renderer::new_for_gtk_area(area, width, height).await
        })
        .map_err(|error| {
            Error::msg(format!(
                "Felrax GTK renderer initialization failed: {error:?}"
            ))
        })?;

        let context = egui::Context::default();
        context.set_zoom_factor(scale_factor);
        context.add_plugin(egui::text_selection::LabelSelectionState::default());
        if let Some(initialize) = initialize {
            let render_state = renderer.render_state();
            initialize(&context, &render_state);
        }
        let initial_active = active.load(Ordering::Acquire);
        let mut managed_windows = egui_windows
            .lock()
            .map_err(|_| Error::msg("Felrax egui window state is poisoned"))?;
        managed_windows.insert(
            label.to_string(),
            EguiWindow {
                context,
                renderer,
                clipboard: arboard::Clipboard::new().ok(),
                ui_fn,
                size,
                start_time: Instant::now(),
                egui_input: egui::RawInput::default(),
                pointer_pos: None,
                scale_factor,
                modifiers: egui::Modifiers::NONE,
                active,
                #[cfg(target_os = "linux")]
                gtk_primary_touch: None,
                pointer_passthrough_top: 0.0,
                render_top_inset,
                redraw_signal: RedrawSignal::new(),
                initial_redraw_pending: true,
                repaint_callback_set: false,
                last_active: initial_active,
                first_frame_pending: true,
                activation_frame_pending: false,
                redraw_requested_at: Some(Instant::now()),
                failed_present_count: 0,
                last_frame_at: None,
                last_perf_log_at: Instant::now(),
                last_cursor_icon: None,
            },
        );
        drop(managed_windows);
        let windows_for_destroy = (*egui_windows).clone();
        let label_for_destroy = label.to_owned();
        area_for_destroy.connect_destroy(move |_| {
            if let Ok(mut windows) = windows_for_destroy.lock() {
                windows.remove(&label_for_destroy);
            }
        });

        let windows_for_input = (*egui_windows).clone();
        let label_for_input = label.to_owned();
        area_for_destroy.connect_motion_notify_event(move |_, event| {
            let (x, y) = event.position();
            let pos = egui::Pos2::new(x as f32, y as f32);
            let modifiers = gtk_modifiers(event.state());
            with_gtk_egui_window(&windows_for_input, &label_for_input, |window| {
                window.pointer_pos = Some(pos);
                window.modifiers = modifiers;
                window.egui_input.modifiers = modifiers;
                window
                    .egui_input
                    .events
                    .push(egui::Event::PointerMoved(pos));
            });
            gtk::glib::Propagation::Stop
        });

        let windows_for_input = (*egui_windows).clone();
        let label_for_input = label.to_owned();
        area_for_destroy.connect_button_press_event(move |area, event| {
            area.grab_focus();
            gtk_pointer_button(&windows_for_input, &label_for_input, event, true)
        });

        let windows_for_input = (*egui_windows).clone();
        let label_for_input = label.to_owned();
        area_for_destroy.connect_button_release_event(move |_, event| {
            gtk_pointer_button(&windows_for_input, &label_for_input, event, false)
        });

        let windows_for_input = (*egui_windows).clone();
        let label_for_input = label.to_owned();
        area_for_destroy.connect_leave_notify_event(move |_, _| {
            with_gtk_egui_window(&windows_for_input, &label_for_input, |window| {
                window.egui_input.events.push(egui::Event::PointerGone);
            });
            gtk::glib::Propagation::Stop
        });

        let windows_for_input = (*egui_windows).clone();
        let label_for_input = label.to_owned();
        area_for_destroy.connect_scroll_event(move |_, event| {
            let modifiers = gtk_modifiers(event.state());
            let (dx, dy) = match event.direction() {
                gtk::gdk::ScrollDirection::Up => (0.0, 1.0),
                gtk::gdk::ScrollDirection::Down => (0.0, -1.0),
                gtk::gdk::ScrollDirection::Left => (1.0, 0.0),
                gtk::gdk::ScrollDirection::Right => (-1.0, 0.0),
                gtk::gdk::ScrollDirection::Smooth => {
                    let (dx, dy) = event.delta();
                    (-dx as f32, -dy as f32)
                }
                _ => (0.0, 0.0),
            };
            let unit = if event.direction() == gtk::gdk::ScrollDirection::Smooth {
                egui::MouseWheelUnit::Point
            } else {
                egui::MouseWheelUnit::Line
            };
            let phase = if event.is_stop() {
                egui::TouchPhase::End
            } else {
                egui::TouchPhase::Move
            };
            with_gtk_egui_window(&windows_for_input, &label_for_input, |window| {
                window.modifiers = modifiers;
                window.egui_input.modifiers = modifiers;
                window.egui_input.events.push(egui::Event::MouseWheel {
                    unit,
                    delta: egui::vec2(dx, dy),
                    phase,
                    modifiers,
                });
            });
            gtk::glib::Propagation::Stop
        });

        let windows_for_input = (*egui_windows).clone();
        let label_for_input = label.to_owned();
        area_for_destroy.connect_touch_event(move |_, event| {
            if let Ok(event) = event.clone().downcast::<gtk::gdk::EventTouch>() {
                gtk_touch_event(&windows_for_input, &label_for_input, &event);
            }
            gtk::glib::Propagation::Stop
        });

        let windows_for_input = (*egui_windows).clone();
        let label_for_input = label.to_owned();
        area_for_destroy.connect_key_press_event(move |_, event| {
            gtk_key_event(
                &windows_for_input,
                &label_for_input,
                event.keyval(),
                event.state(),
                true,
            )
        });

        let windows_for_input = (*egui_windows).clone();
        let label_for_input = label.to_owned();
        area_for_destroy.connect_key_release_event(move |_, event| {
            gtk_key_event(
                &windows_for_input,
                &label_for_input,
                event.keyval(),
                event.state(),
                false,
            )
        });

        let windows_for_input = (*egui_windows).clone();
        let label_for_input = label.to_owned();
        area_for_destroy.connect_focus_in_event(move |_, _| {
            with_gtk_egui_window(&windows_for_input, &label_for_input, |window| {
                window.egui_input.focused = true;
                window
                    .egui_input
                    .events
                    .push(egui::Event::WindowFocused(true));
            });
            gtk::glib::Propagation::Proceed
        });

        let windows_for_input = (*egui_windows).clone();
        let label_for_input = label.to_owned();
        area_for_destroy.connect_focus_out_event(move |_, _| {
            with_gtk_egui_window(&windows_for_input, &label_for_input, |window| {
                window.egui_input.focused = false;
                window
                    .egui_input
                    .events
                    .push(egui::Event::WindowFocused(false));
            });
            gtk::glib::Propagation::Proceed
        });
        Ok(())
    }

    fn request_egui_redraw(&self, label: &str) -> Result<(), Error> {
        let egui_windows = self
            .try_state::<EguiWindowMap>()
            .ok_or(Error::msg("TauriPluginEgui is not initialized"))?;
        let mut windows = egui_windows
            .lock()
            .map_err(|_| Error::msg("Felrax egui window state is poisoned"))?;
        let window = windows
            .get_mut(label)
            .ok_or_else(|| Error::msg("No egui window found with the provided label."))?;
        window.redraw_requested_at = Some(Instant::now());
        window.redraw_signal.request_now();
        log::trace!("Felrax egui redraw requested label={label}");
        Ok(())
    }
}
