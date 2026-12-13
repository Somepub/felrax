//! Plugin integration for Tauri window integration.

use super::window::{EguiWindow, EguiWindowMap};
use crate::egui_plugin::{get_id_from_tao_id, get_label_from_tao_id};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, TryLockError, atomic::Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
use tauri_runtime::UserEvent;
use tauri_runtime::window::WindowId;
use tauri_runtime_wry::tao::event::{Event, WindowEvent as TaoWindowEvent};
use tauri_runtime_wry::tao::event_loop::{ControlFlow, EventLoopProxy, EventLoopWindowTarget};
use tauri_runtime_wry::{Context, PluginBuilder, WindowMessage};
use tauri_runtime_wry::{EventLoopIterationContext, Message, Plugin, WebContextStore};

pub(crate) type EguiInitializeFn = Box<dyn FnOnce(&egui::Context, &egui_wgpu::RenderState)>;
pub(crate) type EguiUiFn = Box<dyn FnMut(&mut egui::Ui, &egui_wgpu::RenderState)>;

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

        if !active && !egui_win.first_frame_pending {
            egui_win.redraw_requested_at = None;
            egui_win.redraw_signal.cancel_timer();
            self.reinsert_window(label, egui_win);
            return;
        }

        let gpu_access = egui_win.render_worker.gpu_access();
        let gpu_guard = match gpu_access.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::WouldBlock) => {
                egui_win
                    .redraw_signal
                    .request_after(Duration::from_millis(2));
                self.reinsert_window(label, egui_win);
                return;
            }
            Err(TryLockError::Poisoned(_)) => {
                log::error!("Felrax GPU access lock is poisoned label={label}");
                self.reinsert_window(label, egui_win);
                return;
            }
        };

        let frame_started = Instant::now();
        let redraw_wait = egui_win
            .redraw_requested_at
            .map(|requested_at| requested_at.elapsed());
        let first_frame = egui_win.first_frame_pending;
        let activation_frame = egui_win.activation_frame_pending;
        if !egui_win.repaint_callback_set {
            let redraw_signal = egui_win.redraw_signal.clone();
            let active = egui_win.active.clone();
            egui_win
                .context
                .set_request_repaint_callback(move |request| {
                    if !active.load(Ordering::Acquire) {
                        return;
                    }
                    redraw_signal.request_after(request.delay);
                });
            egui_win.repaint_callback_set = true;
        }

        let raw_input = egui_win.take_egui_input();
        let render_state = egui_win.render_state.clone();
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

        let tessellate_started = Instant::now();
        let paint_jobs = egui_win.context.tessellate(shapes, pixels_per_point);
        let tessellate_elapsed = tessellate_started.elapsed();
        let screen_descriptor = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [egui_win.size.width, egui_win.size.height],
            pixels_per_point,
        };
        egui_win
            .render_worker
            .submit(screen_descriptor, paint_jobs, textures_delta);
        drop(gpu_guard);
        egui_win.first_frame_pending = false;
        egui_win.activation_frame_pending = false;
        egui_win.redraw_requested_at = None;

        let frame_elapsed = frame_started.elapsed();
        if first_frame || activation_frame {
            log::info!(
                "Felrax egui frame submitted label={} first_frame={} activation={} redraw_wait_ms={} queue_wait_ms={} ui_ms={} tessellate_ms={} total_ms={}",
                label,
                first_frame,
                activation_frame,
                redraw_wait.map_or(0, |wait| wait.as_millis()),
                queue_wait.map_or(0, |wait| wait.as_millis()),
                ui_elapsed.as_millis(),
                tessellate_elapsed.as_millis(),
                frame_elapsed.as_millis()
            );
        }
        if (ui_elapsed >= Duration::from_millis(17)
            || tessellate_elapsed >= Duration::from_millis(8)
            || frame_elapsed >= Duration::from_millis(17)
            || redraw_wait.is_some_and(|wait| wait >= Duration::from_millis(50))
            || queue_wait.is_some_and(|wait| wait >= Duration::from_millis(50)))
            && egui_win.last_perf_log_at.elapsed() >= Duration::from_secs(5)
        {
            log::warn!(
                "Felrax egui slow UI frame label={} redraw_wait_ms={} queue_wait_ms={} ui_ms={} tessellate_ms={} total_ms={}",
                label,
                redraw_wait.map_or(0, |wait| wait.as_millis()),
                queue_wait.map_or(0, |wait| wait.as_millis()),
                ui_elapsed.as_millis(),
                tessellate_elapsed.as_millis(),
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

pub(super) struct RedrawSignal {
    state: Mutex<RedrawState>,
}

struct RedrawState {
    dispatcher: Option<Arc<dyn Fn() + Send + Sync>>,
    queued_at: Option<Instant>,
    pending: bool,
    deadline: Option<Instant>,
    timer: Option<tauri::async_runtime::JoinHandle<()>>,
}

impl RedrawSignal {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(RedrawState {
                dispatcher: None,
                queued_at: None,
                pending: false,
                deadline: None,
                timer: None,
            }),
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

    pub(super) fn request_now(&self) {
        let send = if let Ok(mut state) = self.state.lock() {
            if let Some(timer) = state.timer.take() {
                timer.abort();
            }
            state.deadline = None;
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

    pub(super) fn request_after(self: &Arc<Self>, delay: Duration) {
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
                                    egui_win.request_input_redraw();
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
