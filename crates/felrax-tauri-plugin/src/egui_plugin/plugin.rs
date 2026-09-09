use anyhow::Error;
use std::collections::HashMap;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, PhysicalSize};
use tauri_runtime::UserEvent;
use tauri_runtime::window::CursorIcon;
use tauri_runtime_wry::tao::event::{
    ElementState, Event, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent as TaoWindowEvent,
};
use tauri_runtime_wry::tao::event_loop::{ControlFlow, EventLoopProxy, EventLoopWindowTarget};
use tauri_runtime_wry::tao::keyboard::{Key, KeyCode};
use tauri_runtime_wry::{Context, PluginBuilder, WindowMessage};
use tauri_runtime_wry::{EventLoopIterationContext, Message, Plugin, WebContextStore};

use crate::egui_plugin::renderer::Renderer;
use crate::egui_plugin::{get_id_from_tao_id, get_label_from_tao_id};

/// A map of EguiWindow instances, keyed by their Tauri window label.
type EguiWindowMap = Arc<Mutex<HashMap<String, EguiWindow>>>;

// The builder pattern is mandatorily needed for a Tauri `.wry_plugin()`
// It sets up the tauri state + offers a hook into the event system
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
    _phantom: std::marker::PhantomData<T>, // this does nothing, just keeps compiler happy
}

impl<T: UserEvent> EguiPlugin<T> {
    fn new(windows: EguiWindowMap) -> Self {
        Self {
            windows,
            _phantom: std::marker::PhantomData,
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
                for (label, window) in windows.iter_mut() {
                    let active = window.active.load(Ordering::Acquire);
                    if active != window.last_active {
                        log::debug!(
                            "Felrax egui active state changed label={} active={}",
                            label,
                            active
                        );
                        window.last_active = active;
                        window.initial_redraw_pending = true;
                        if window.redraw_requested_at.is_none() {
                            window.redraw_requested_at = Some(Instant::now());
                        }
                    }
                }
                let pending_labels: Vec<String> = windows
                    .iter()
                    .filter_map(|(label, window)| {
                        window.initial_redraw_pending.then_some(label.clone())
                    })
                    .collect();
                let app_windows = context.windows.0.borrow();
                for label in pending_labels {
                    if let Some((window_id, _)) = app_windows
                        .iter()
                        .find(|(_, window)| window.label() == label)
                    {
                        proxy
                            .send_event(Message::Window(*window_id, WindowMessage::RequestRedraw))
                            .ok();
                        if let Some(window) = windows.get_mut(&label) {
                            window.initial_redraw_pending = false;
                            log::debug!("Felrax egui redraw dispatched label={label}");
                        }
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
                                egui_win.size = PhysicalSize::new(size.width, size.height);
                                egui_win.renderer.resize(size.width, size.height);
                                egui_win.initial_redraw_pending = true;
                                egui_win.redraw_requested_at = Some(Instant::now());
                                if let Some(id) = get_id_from_tao_id(window_id, &context) {
                                    proxy
                                        .send_event(Message::Window(
                                            id,
                                            WindowMessage::RequestRedraw,
                                        ))
                                        .ok();
                                }
                                return true;
                            }
                            TaoWindowEvent::Focused(focused) => {
                                egui_win.egui_input.focused = *focused;
                                egui_win
                                    .egui_input
                                    .events
                                    .push(egui::Event::WindowFocused(*focused));
                                egui_win.initial_redraw_pending = true;
                                egui_win.redraw_requested_at = Some(Instant::now());
                                if let Some(id) = get_id_from_tao_id(window_id, &context) {
                                    proxy
                                        .send_event(Message::Window(
                                            id,
                                            WindowMessage::RequestRedraw,
                                        ))
                                        .ok();
                                }
                                return false;
                            }
                            _ => {
                                if !egui_win.active.load(Ordering::Acquire) {
                                    return false;
                                }
                                let consumed = egui_win.handle_event(event);

                                let win_id = get_id_from_tao_id(window_id, &context);

                                // Request redraw after input events to process accumulated events
                                if let Some(id) = win_id {
                                    proxy
                                        .send_event(Message::Window(
                                            id,
                                            WindowMessage::RequestRedraw,
                                        ))
                                        .ok();
                                }

                                // Request a redraw after any input event
                                return consumed;
                            }
                        }
                    }
                }
            }
            Event::RedrawRequested(window_id) => {
                if let Some(label) = get_label_from_tao_id(window_id, &context) {
                    let Ok(mut windows) = self.windows.lock() else {
                        log::error!("Felrax egui window state is poisoned");
                        return false;
                    };
                    if let Some(egui_win) = windows.get_mut(&label) {
                        if !egui_win.active.load(Ordering::Acquire) {
                            egui_win.renderer.clear_transparent();
                            egui_win.rendered_while_active = false;
                            return false;
                        }
                        let frame_started = Instant::now();
                        if let Some(requested_at) = egui_win.redraw_requested_at.take() {
                            let wait = requested_at.elapsed();
                            if wait >= Duration::from_millis(100) {
                                log::warn!(
                                    "Felrax egui redraw delayed label={} wait_ms={}",
                                    label,
                                    wait.as_millis()
                                );
                            }
                        }
                        if let Some(last_frame_at) = egui_win.last_frame_at {
                            let gap = last_frame_at.elapsed();
                            if gap >= Duration::from_millis(250) {
                                log::debug!(
                                    "Felrax egui frame gap label={} gap_ms={}",
                                    label,
                                    gap.as_millis()
                                );
                            }
                        }
                        egui_win.rendered_while_active = true;
                        if !egui_win.repaint_callback_set {
                            if let Some(win_id) = get_id_from_tao_id(window_id, &context) {
                                let repaint_proxy = proxy.clone();
                                egui_win.context.set_request_repaint_callback(move |_| {
                                    repaint_proxy
                                        .send_event(Message::Window(
                                            win_id,
                                            WindowMessage::RequestRedraw,
                                        ))
                                        .ok();
                                });
                                egui_win.repaint_callback_set = true;
                            }
                        }
                        // Get the egui context from the EguiWindow
                        let raw_input = egui_win.take_egui_input();

                        let render_state = egui_win.renderer.render_state();
                        let egui_context = egui_win.context.clone();

                        // Run `ui_fn` (which describes the UI)
                        // This function comes from the tauri app itself and runs every frame.
                        // The `ctx.run()` method processes the inputs and drawings and returns output:
                        // 1. texture info to give to GPU
                        // 2. platform_output to handl events like cursor, copy-paste etc.
                        // 3. pixels_per_point which is the scale factor for rendering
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
                        if ui_elapsed >= Duration::from_millis(100) {
                            log::warn!(
                                "Felrax egui UI render slow label={} duration_ms={}",
                                label,
                                ui_elapsed.as_millis()
                            );
                        }

                        // Handle platform output (clipboard, cursor, links)
                        if let Some(win_id) = get_id_from_tao_id(window_id, &context) {
                            if let Err(e) =
                                egui_win.handle_platform_output(&platform_output, win_id, &proxy)
                            {
                                eprintln!("Error handling platform output: {}", e);
                            }
                        }

                        // Converts all the shapes into triangles meshes
                        let paint_jobs = egui_win.context.tessellate(shapes, pixels_per_point);

                        let width = egui_win.size.width;
                        let height = egui_win.size.height;

                        let screen_descriptor = egui_wgpu::ScreenDescriptor {
                            size_in_pixels: [width, height],
                            pixels_per_point: pixels_per_point,
                        };

                        // Finally we render textures, paint jobs, etc. using the GPU
                        let renderer_started = Instant::now();
                        let rendered = egui_win.renderer.render_frame(
                            screen_descriptor,
                            paint_jobs,
                            textures_delta,
                        );
                        let renderer_elapsed = renderer_started.elapsed();
                        if renderer_elapsed >= Duration::from_millis(100) {
                            log::warn!(
                                "Felrax egui GPU render slow label={} duration_ms={}",
                                label,
                                renderer_elapsed.as_millis()
                            );
                        }

                        if !rendered {
                            if let Some(win_id) = get_id_from_tao_id(window_id, &context) {
                                proxy
                                    .send_event(Message::Window(
                                        win_id,
                                        WindowMessage::RequestRedraw,
                                    ))
                                    .ok();
                            }
                        }

                        egui_win.last_frame_at = Some(Instant::now());
                        let frame_elapsed = frame_started.elapsed();
                        if frame_elapsed >= Duration::from_millis(100) {
                            log::warn!(
                                "Felrax egui frame slow label={} duration_ms={}",
                                label,
                                frame_elapsed.as_millis()
                            );
                        }

                        // Check if egui wants us to repaint and request another redraw
                        if egui_win.context.has_requested_repaint() {
                            let win_id = get_id_from_tao_id(window_id, &context);
                            if let Some(id) = win_id {
                                proxy
                                    .send_event(Message::Window(id, WindowMessage::RequestRedraw))
                                    .ok();
                            }
                        }
                    }
                }
            }
            &_ => {}
        }

        // Return false to let other plugins/handlers process the event
        false
    }
}

/// A collection egui context, renderer and a UI function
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
    pointer_passthrough_top: f32,
    initial_redraw_pending: bool,
    repaint_callback_set: bool,
    rendered_while_active: bool,
    last_active: bool,
    redraw_requested_at: Option<Instant>,
    last_frame_at: Option<Instant>,
}

unsafe impl Send for EguiWindow {}
unsafe impl Sync for EguiWindow {}

impl EguiWindow {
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
                self.pointer_pos = None;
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
        // Handle cursor changes
        let cursor_icon = platform_output.cursor_icon;
        let tauri_cursor = egui_cursor_to_tauri_cursor(cursor_icon);

        if let Err(e) = proxy.send_event(Message::Window(
            window_id,
            WindowMessage::SetCursorIcon(tauri_cursor),
        )) {
            eprintln!("Failed to send cursor message: {}", e);
        }

        // Handle commands (clipboard, URL opening, etc.)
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
                    // TODO: Open URL in default browser
                    // For now, just print to console as a placeholder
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
        egui::CursorIcon::None => CursorIcon::Default, // No equivalent, use default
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
        // Fallback for any other variants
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

        // check if plugin is init'd
        let egui_windows = self
            .try_state::<EguiWindowMap>()
            .ok_or(Error::msg("TauriPluginEgui is not initialized"))?;

        // check if window exists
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

        // extract relevant window details
        let scale_factor = window.scale_factor().unwrap_or(1.0) as f32;
        let size = window.inner_size()?;
        let PhysicalSize { width, height } = size;

        // create egui context + renderer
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

        // track in the plugin state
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
                pointer_passthrough_top: pointer_passthrough_top.max(0.0),
                initial_redraw_pending: true,
                repaint_callback_set: false,
                rendered_while_active: false,
                last_active: initial_active,
                redraw_requested_at: Some(Instant::now()),
                last_frame_at: None,
            },
        );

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
        window.initial_redraw_pending = true;
        if window.redraw_requested_at.is_none() {
            window.redraw_requested_at = Some(Instant::now());
        }
        log::debug!("Felrax egui redraw requested label={label}");
        Ok(())
    }
}
