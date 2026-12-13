use super::{
    EguiAppHandleExt, EguiInitializeFn, EguiUiFn, FelraxRuntime, NativeSession,
    schedule_overlay_geometry_recheck, schedule_overlay_geometry_sync, set_overlay_visibility,
    sync_overlay_geometry,
};
use anyhow::{Result, anyhow};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};
use tauri::{AppHandle, Manager, Window, WindowEvent, Wry};

#[cfg(target_os = "linux")]
use super::EmbeddedMapView;

#[derive(Clone)]
pub(super) struct FelraxSurface {
    pub(super) visible: Arc<AtomicBool>,
    renderer_active: Arc<AtomicBool>,
    overlay_window: Option<Window<Wry>>,
    host_window: Option<Window<Wry>>,
    #[cfg(target_os = "linux")]
    embedded_view_label: Option<String>,
    pub(super) overlay_inset: f32,
    overlay_sync_pending: Arc<AtomicBool>,
    app: AppHandle<Wry>,
    window_label: String,
}

pub(super) struct FelraxSurfaceConfig<'a> {
    pub(super) label: &'a str,
    pub(super) runtime: Arc<FelraxRuntime>,
    pub(super) overlay_inset: f32,
    pub(super) ui_top_inset: f32,
    pub(super) overlay_host_label: Option<&'a str>,
    #[cfg(target_os = "linux")]
    pub(super) embedded_in_host: bool,
    pub(super) visible: bool,
}

impl FelraxSurface {
    pub(super) fn start(app: &AppHandle<Wry>, config: FelraxSurfaceConfig<'_>) -> Result<Self> {
        let FelraxSurfaceConfig {
            label,
            runtime,
            overlay_inset,
            ui_top_inset,
            overlay_host_label,
            #[cfg(target_os = "linux")]
            embedded_in_host,
            visible,
        } = config;
        let visibility = Arc::new(AtomicBool::new(visible));
        let renderer_active = Arc::new(AtomicBool::new(true));
        let warmup_pending = Arc::new(AtomicBool::new(!visible));
        let overlay_sync_pending = Arc::new(AtomicBool::new(false));
        #[cfg(target_os = "linux")]
        let embedded_view = if embedded_in_host {
            let host = app
                .get_window(label)
                .ok_or_else(|| anyhow!("No host window found with label {label}"))?;
            Some(EmbeddedMapView::install(&host, label, overlay_inset)?)
        } else {
            None
        };
        #[cfg(target_os = "linux")]
        if embedded_in_host {
            EmbeddedMapView::set_visible(label, visible);
        }
        #[cfg(target_os = "linux")]
        let overlay_window = if embedded_in_host {
            None
        } else {
            overlay_host_label
                .map(|_| {
                    app.get_window(label)
                        .ok_or_else(|| anyhow!("No overlay window found with label {label}"))
                })
                .transpose()?
        };
        #[cfg(not(target_os = "linux"))]
        let overlay_window = overlay_host_label
            .map(|_| {
                app.get_window(label)
                    .ok_or_else(|| anyhow!("No overlay window found with label {label}"))
            })
            .transpose()?;
        #[cfg(target_os = "linux")]
        let host_window = if embedded_in_host {
            Some(
                app.get_window(label)
                    .ok_or_else(|| anyhow!("No host window found with label {label}"))?,
            )
        } else {
            overlay_host_label
                .map(|host_label| {
                    app.get_window(host_label)
                        .ok_or_else(|| anyhow!("No host window found with label {host_label}"))
                })
                .transpose()?
        };
        #[cfg(not(target_os = "linux"))]
        let host_window = overlay_host_label
            .map(|host_label| {
                app.get_window(host_label)
                    .ok_or_else(|| anyhow!("No host window found with label {host_label}"))
            })
            .transpose()?;
        if let (Some(host), Some(overlay)) = (host_window.as_ref(), overlay_window.as_ref()) {
            let overlay_for_events = overlay.clone();
            let host_for_events = host.clone();
            let visibility_for_events = visibility.clone();
            let overlay_sync_pending_for_events = overlay_sync_pending.clone();
            host.on_window_event(move |event| {
                let recheck_geometry = matches!(
                    event,
                    WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }
                );
                if recheck_geometry || matches!(event, WindowEvent::Moved(_)) {
                    if let Err(error) = sync_overlay_geometry(
                        &host_for_events,
                        &overlay_for_events,
                        overlay_inset,
                        visibility_for_events.load(Ordering::Acquire),
                    ) {
                        log::debug!("Unable to synchronize Felrax overlay geometry: {error}");
                    }
                    if recheck_geometry {
                        schedule_overlay_geometry_recheck(
                            &host_for_events,
                            &overlay_for_events,
                            overlay_inset,
                            visibility_for_events.clone(),
                            overlay_sync_pending_for_events.clone(),
                            0,
                        );
                    }
                }
            });
        }
        let surface = Self {
            visible: visibility.clone(),
            renderer_active: renderer_active.clone(),
            overlay_window: overlay_window.clone(),
            host_window: host_window.clone(),
            #[cfg(target_os = "linux")]
            embedded_view_label: embedded_in_host.then(|| label.to_owned()),
            overlay_inset,
            overlay_sync_pending: overlay_sync_pending.clone(),
            app: app.clone(),
            window_label: label.to_owned(),
        };
        let session = Rc::new(RefCell::new(NativeSession {
            ui: None,
            runtime,
            top_inset: ui_top_inset,
            async_runtime: tauri::async_runtime::handle(),
            first_native_render_pending: true,
            last_native_perf_log_at: Instant::now(),
        }));
        let session_for_init = session.clone();
        let session_for_render = session.clone();
        let renderer_active_for_render = renderer_active.clone();
        let warmup_pending_for_render = warmup_pending.clone();
        let visibility_for_render = visibility.clone();
        let initialize: Option<EguiInitializeFn> = Some(Box::new(
            move |egui_context: &egui::Context, render_state: &egui_wgpu::RenderState| {
                session_for_init
                    .borrow_mut()
                    .initialize(egui_context, render_state);
            },
        ));
        let ui_fn: EguiUiFn = Box::new(
            move |egui_ui: &mut egui::Ui, render_state: &egui_wgpu::RenderState| {
                if visibility_for_render.load(Ordering::Acquire) {
                    warmup_pending_for_render.store(false, Ordering::Release);
                    session_for_render
                        .borrow_mut()
                        .render(egui_ui, render_state);
                } else if warmup_pending_for_render.swap(false, Ordering::AcqRel) {
                    let clip_rect = egui_ui.clip_rect();
                    egui_ui.set_clip_rect(egui::Rect::NOTHING);
                    session_for_render
                        .borrow_mut()
                        .render(egui_ui, render_state);
                    egui_ui.set_clip_rect(clip_rect);
                    renderer_active_for_render.store(false, Ordering::Release);
                }
            },
        );
        #[cfg(target_os = "linux")]
        let renderer_start = if let Some(view) = embedded_view {
            app.start_controlled_egui_for_gtk_area_with_render_state_and_init(
                label,
                view.area,
                renderer_active,
                overlay_inset,
                initialize,
                ui_fn,
            )
        } else {
            app.start_controlled_egui_for_window_with_render_state_and_init(
                label,
                renderer_active,
                ui_top_inset,
                initialize,
                ui_fn,
            )
        };
        #[cfg(not(target_os = "linux"))]
        let renderer_start = app.start_controlled_egui_for_window_with_render_state_and_init(
            label,
            renderer_active,
            ui_top_inset,
            initialize,
            ui_fn,
        );
        renderer_start?;
        if let Some(overlay) = overlay_window {
            if let Some(host) = host_window.as_ref() {
                let geometry_ready = sync_overlay_geometry(host, &overlay, overlay_inset, visible)?;
                if visible && !geometry_ready {
                    schedule_overlay_geometry_recheck(
                        host,
                        &overlay,
                        overlay_inset,
                        visibility.clone(),
                        overlay_sync_pending.clone(),
                        0,
                    );
                }
            } else {
                set_overlay_visibility(&overlay, visible)?;
            }
        }
        Ok(surface)
    }

    pub(super) fn set_visible(&self, visible: bool) {
        let previous = self.visible.swap(visible, Ordering::AcqRel);
        self.renderer_active.store(visible, Ordering::Release);
        log::trace!(
            "Felrax visibility changed label={} previous={} requested={}",
            self.window_label,
            previous,
            visible
        );
        #[cfg(target_os = "linux")]
        if let Some(label) = self.embedded_view_label.as_ref() {
            let label_for_task = label.clone();
            if let Err(error) = self.app.run_on_main_thread(move || {
                EmbeddedMapView::set_visible(&label_for_task, visible);
            }) {
                log::error!("Unable to schedule Felrax embedded view visibility: {error}");
            }
        } else if let Some(overlay) = self.overlay_window.as_ref() {
            if let Some(host) = self.host_window.as_ref() {
                schedule_overlay_geometry_sync(
                    host,
                    overlay,
                    self.overlay_inset,
                    self.visible.clone(),
                    self.overlay_sync_pending.clone(),
                );
            } else {
                let overlay_for_call = overlay.clone();
                let overlay_for_task = overlay.clone();
                if let Err(error) = overlay_for_call.run_on_main_thread(move || {
                    if let Err(error) = set_overlay_visibility(&overlay_for_task, visible) {
                        log::error!("Unable to update Felrax overlay visibility: {error}");
                    }
                }) {
                    log::error!("Unable to schedule Felrax overlay visibility: {error}");
                }
            }
        }
        #[cfg(not(target_os = "linux"))]
        if let Some(overlay) = self.overlay_window.as_ref() {
            if let Some(host) = self.host_window.as_ref() {
                schedule_overlay_geometry_sync(
                    host,
                    overlay,
                    self.overlay_inset,
                    self.visible.clone(),
                    self.overlay_sync_pending.clone(),
                );
            } else {
                let overlay_for_call = overlay.clone();
                let overlay_for_task = overlay.clone();
                if let Err(error) = overlay_for_call.run_on_main_thread(move || {
                    if let Err(error) = set_overlay_visibility(&overlay_for_task, visible) {
                        log::error!("Unable to update Felrax overlay visibility: {error}");
                    }
                }) {
                    log::error!("Unable to schedule Felrax overlay visibility: {error}");
                }
            }
        }
        if let Err(error) = self.app.request_egui_redraw(&self.window_label) {
            log::error!("Unable to request Felrax redraw: {error}");
        }
    }

    pub(super) fn is_visible(&self) -> bool {
        self.visible.load(Ordering::Acquire)
    }
}
