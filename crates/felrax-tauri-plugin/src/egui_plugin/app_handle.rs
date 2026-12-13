use super::plugin::RedrawSignal;
use super::renderer::Renderer;
use super::window::{EguiWindow, EguiWindowMap};
use super::{EguiInitializeFn, EguiUiFn};
use anyhow::Error;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Instant;
use tauri::{AppHandle, Manager, PhysicalSize};

#[cfg(target_os = "linux")]
use super::window::{gtk_modifiers, gtk_pointer_button, gtk_touch_event, with_gtk_egui_window};

pub trait AppHandleExt {
    fn start_controlled_egui_for_window_with_render_state_and_init(
        &self,
        label: &str,
        active: Arc<AtomicBool>,
        pointer_passthrough_top: f32,
        initialize: Option<EguiInitializeFn>,
        ui_fn: EguiUiFn,
    ) -> Result<(), Error>;

    #[cfg(target_os = "linux")]
    fn start_controlled_egui_for_gtk_area_with_render_state_and_init(
        &self,
        label: &str,
        area: gtk::DrawingArea,
        active: Arc<AtomicBool>,
        render_top_inset: f32,
        initialize: Option<EguiInitializeFn>,
        ui_fn: EguiUiFn,
    ) -> Result<(), Error>;

    fn request_egui_redraw(&self, label: &str) -> Result<(), Error>;
}

impl AppHandleExt for AppHandle {
    fn start_controlled_egui_for_window_with_render_state_and_init(
        &self,
        label: &str,
        active: Arc<AtomicBool>,
        pointer_passthrough_top: f32,
        initialize: Option<EguiInitializeFn>,
        ui_fn: EguiUiFn,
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
        let render_state = renderer.render_state();
        if let Some(initialize) = initialize {
            initialize(&context, &render_state);
        }
        let initial_active = active.load(Ordering::Acquire);
        let redraw_signal = RedrawSignal::new();
        let retry_signal = redraw_signal.clone();
        let render_worker = renderer.start_render_worker(
            label.to_owned(),
            active.clone(),
            Arc::new(move |delay| retry_signal.request_after(delay)),
        )?;

        let mut managed_windows = egui_windows
            .lock()
            .map_err(|_| Error::msg("Felrax egui window state is poisoned"))?;
        managed_windows.insert(
            label.to_string(),
            EguiWindow {
                context,
                render_state,
                render_worker,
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
                redraw_signal,
                initial_redraw_pending: true,
                repaint_callback_set: false,
                last_active: initial_active,
                first_frame_pending: true,
                activation_frame_pending: false,
                redraw_requested_at: Some(Instant::now()),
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
        initialize: Option<EguiInitializeFn>,
        ui_fn: EguiUiFn,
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
        if let Some(gdk_window) = area.window() {
            gdk_window.set_event_compression(true);
        }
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
        let render_state = renderer.render_state();
        if let Some(initialize) = initialize {
            initialize(&context, &render_state);
        }
        let initial_active = active.load(Ordering::Acquire);
        let redraw_signal = RedrawSignal::new();
        let retry_signal = redraw_signal.clone();
        let render_worker = renderer.start_render_worker(
            label.to_owned(),
            active.clone(),
            Arc::new(move |delay| retry_signal.request_after(delay)),
        )?;
        let mut managed_windows = egui_windows
            .lock()
            .map_err(|_| Error::msg("Felrax egui window state is poisoned"))?;
        managed_windows.insert(
            label.to_string(),
            EguiWindow {
                context,
                render_state,
                render_worker,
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
                redraw_signal,
                initial_redraw_pending: true,
                repaint_callback_set: false,
                last_active: initial_active,
                first_frame_pending: true,
                activation_frame_pending: false,
                redraw_requested_at: Some(Instant::now()),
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
                window
                    .egui_input
                    .events
                    .push(egui::Event::ModifiersChanged(modifiers));
                window.push_pointer_moved(pos);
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
                window
                    .egui_input
                    .events
                    .push(egui::Event::ModifiersChanged(modifiers));
                window.egui_input.events.push(egui::Event::MouseWheel {
                    source: egui::MouseWheelSource::Unknown,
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

        area_for_destroy.connect_key_press_event(|_, _| gtk::glib::Propagation::Stop);
        area_for_destroy.connect_key_release_event(|_, _| gtk::glib::Propagation::Stop);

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
