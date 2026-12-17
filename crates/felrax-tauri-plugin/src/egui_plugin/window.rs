use super::EguiUiFn;
use super::keyboard::{
    egui_cursor_to_tauri_cursor, is_copy_command, is_cut_command, is_paste_command, keyboard_text,
    translate_logical_key, translate_physical_key,
};
use super::plugin::RedrawSignal;
use crate::egui_plugin::renderer::RenderWorker;
use anyhow::Error;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, atomic::AtomicBool},
    time::Instant,
};
use tauri::PhysicalSize;
use tauri_runtime::UserEvent;
use tauri_runtime_wry::Message;
use tauri_runtime_wry::WindowMessage;
use tauri_runtime_wry::tao::event::{
    ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent as TaoWindowEvent,
};
use tauri_runtime_wry::tao::event_loop::EventLoopProxy;
use tauri_runtime_wry::tao::keyboard::Key;

#[cfg(target_os = "linux")]
use std::hash::{Hash, Hasher};

#[cfg(target_os = "linux")]
use std::sync::atomic::Ordering;

pub(super) type EguiWindowMap = Arc<Mutex<HashMap<String, EguiWindow>>>;

pub(super) struct EguiWindow {
    pub(super) context: egui::Context,
    pub(super) render_state: egui_wgpu::RenderState,
    pub(super) render_worker: RenderWorker,
    pub(super) clipboard: Option<arboard::Clipboard>,
    pub(super) size: PhysicalSize<u32>,
    pub(super) ui_fn: EguiUiFn,
    pub(super) start_time: Instant,
    pub(super) egui_input: egui::RawInput,
    pub(super) pointer_pos: Option<egui::Pos2>,
    pub(super) scale_factor: f32,
    pub(super) modifiers: egui::Modifiers,
    pub(super) active: Arc<AtomicBool>,
    #[cfg(target_os = "linux")]
    pub(super) gtk_primary_touch: Option<u64>,
    pub(super) pointer_passthrough_top: f32,
    pub(super) render_top_inset: f32,
    pub(super) redraw_signal: Arc<RedrawSignal>,
    pub(super) initial_redraw_pending: bool,
    pub(super) repaint_callback_set: bool,
    pub(super) last_active: bool,
    pub(super) first_frame_pending: bool,
    pub(super) activation_frame_pending: bool,
    pub(super) redraw_requested_at: Option<Instant>,
    pub(super) last_perf_log_at: Instant,
    pub(super) last_cursor_icon: Option<egui::CursorIcon>,
}

unsafe impl Send for EguiWindow {}
unsafe impl Sync for EguiWindow {}

impl EguiWindow {
    pub(super) fn render_size(&self, host_size: PhysicalSize<u32>) -> PhysicalSize<u32> {
        let inset = (self.render_top_inset * self.scale_factor).ceil().max(0.0) as u32;
        PhysicalSize::new(
            host_size.width.max(1),
            host_size.height.saturating_sub(inset).max(1),
        )
    }

    pub(super) fn push_pointer_moved(&mut self, position: egui::Pos2) {
        if let Some(egui::Event::PointerMoved(last_position)) = self.egui_input.events.last_mut() {
            *last_position = position;
        } else {
            self.egui_input
                .events
                .push(egui::Event::PointerMoved(position));
        }
    }

    pub(super) fn request_input_redraw(&self) {
        self.redraw_signal.request_now();
    }

    pub(super) fn handle_event(&mut self, event: &TaoWindowEvent) -> bool {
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
                self.push_pointer_moved(pos);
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
                self.egui_input
                    .events
                    .push(egui::Event::ModifiersChanged(self.modifiers));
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
                    source: egui::MouseWheelSource::Unknown,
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

    pub(super) fn handle_keyboard_event(&mut self, event: &KeyEvent) -> bool {
        let pressed = event.state == ElementState::Pressed;
        let mut handled = false;

        if matches!(event.logical_key, Key::Shift) {
            self.modifiers.shift = pressed;
            self.egui_input
                .events
                .push(egui::Event::ModifiersChanged(self.modifiers));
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

        if pressed && let Some(key) = active_key {
            if is_cut_command(self.modifiers, key) {
                self.egui_input.events.push(egui::Event::Cut);
                return true;
            }
            if is_copy_command(self.modifiers, key) {
                self.egui_input.events.push(egui::Event::Copy);
                return true;
            }
            if is_paste_command(self.modifiers, key) {
                if let Some(text) = self.clipboard_text()
                    && !text.is_empty()
                {
                    self.egui_input.events.push(egui::Event::Paste(text));
                }
                return true;
            }
        }

        if pressed && let Some(text) = keyboard_text(event, self.modifiers) {
            self.egui_input.events.push(egui::Event::Text(text));
            handled = true;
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

    pub(super) fn clipboard_text(&mut self) -> Option<String> {
        let clipboard = self.clipboard.as_mut()?;
        match clipboard.get_text() {
            Ok(text) => Some(text.replace("\r\n", "\n")),
            Err(error) => {
                log::warn!("Felrax egui clipboard paste failed: {error}");
                None
            }
        }
    }

    pub(super) fn handle_platform_output(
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
                    if let Some(clipboard) = self.clipboard.as_mut()
                        && let Err(error) = clipboard.set_text(text.clone())
                    {
                        log::warn!("Felrax egui clipboard copy failed: {error}");
                    }
                }
                egui::output::OutputCommand::TextSelectionSettled(_) => {}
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

    pub(super) fn take_egui_input(&mut self) -> egui::RawInput {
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
pub(super) fn with_gtk_egui_window(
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
pub(super) fn gtk_modifiers(state: gtk::gdk::ModifierType) -> egui::Modifiers {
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
pub(super) fn gtk_pointer_button(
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
        window
            .egui_input
            .events
            .push(egui::Event::ModifiersChanged(modifiers));
        window.push_pointer_moved(pos);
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
pub(super) fn gtk_touch_event(windows: &EguiWindowMap, label: &str, event: &gtk::gdk::EventTouch) {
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
        window
            .egui_input
            .events
            .push(egui::Event::ModifiersChanged(modifiers));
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
            window.push_pointer_moved(pos);
            window.egui_input.events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers,
            });
        } else if !pointer_emulated && window.gtk_primary_touch == Some(touch_id) {
            window.pointer_pos = Some(pos);
            window.push_pointer_moved(pos);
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
