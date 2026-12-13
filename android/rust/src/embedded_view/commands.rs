use super::renderer::SurfaceRenderer;
use super::ui::NativeMapUi;
use super::{
    Command, FrameDiagnostics, MAP_STATUS_FAILED, MAP_STATUS_STARTING, MAP_STATUS_SURFACE_READY,
};
use crate::init_ime_for_embedded_activity;
use eframe::egui;
use felrax_core::runtime::RuntimeHandle;
use jni::objects::{Global, JObject};
use std::{
    collections::HashMap,
    path::Path,
    sync::{
        atomic::{AtomicU8, Ordering},
        mpsc, Arc,
    },
    time::Instant,
};

pub(super) fn coalesce_commands(
    commands: Vec<Command>,
    diagnostics: &mut FrameDiagnostics,
) -> Vec<Command> {
    let mut output = Vec::with_capacity(commands.len());
    let mut pending = HashMap::new();
    let mut repaint = None;
    for command in commands {
        match &command {
            Command::Touch { action: 2, id, .. } => {
                if pending.insert(*id, command).is_some() {
                    diagnostics.coalesced_moves += 1;
                }
            }
            Command::Repaint(at) => {
                repaint = Some(repaint.map_or(*at, |current: Instant| current.min(*at)));
            }
            _ => {
                // Flush moves before presses, releases, or surface changes alter touch state.
                output.extend(pending.drain().map(|(_, command)| command));
                output.push(command);
            }
        }
    }
    output.extend(pending.into_values());
    if let Some(at) = repaint {
        output.push(Command::Repaint(at));
    }
    output
}

pub(super) struct CommandContext<'a> {
    pub(super) runtime: &'a RuntimeHandle,
    pub(super) data_dir: &'a Path,
    pub(super) renderer: &'a mut Option<SurfaceRenderer>,
    pub(super) ui: &'a mut Option<NativeMapUi>,
    pub(super) events: &'a mut Vec<egui::Event>,
    pub(super) primary_touch_id: &'a mut Option<i32>,
    pub(super) active_touches: &'a mut HashMap<i32, egui::Pos2>,
    pub(super) size: &'a mut [u32; 2],
    pub(super) pixels_per_point: f32,
    pub(super) activity: Option<&'a Global<JObject<'static>>>,
    pub(super) repaint_sender: mpsc::Sender<Command>,
    pub(super) status: &'a Arc<AtomicU8>,
    pub(super) diagnostics: &'a mut FrameDiagnostics,
}

pub(super) fn apply_command(command: Command, context: CommandContext<'_>) -> bool {
    let CommandContext {
        runtime,
        data_dir,
        renderer,
        ui,
        events,
        primary_touch_id,
        active_touches,
        size,
        pixels_per_point,
        activity,
        repaint_sender,
        status,
        diagnostics,
    } = context;
    match command {
        Command::SurfaceCreated(window) => {
            status.store(MAP_STATUS_STARTING, Ordering::Release);
            if let Some(value) = renderer.as_mut() {
                match value.attach_surface(window) {
                    Ok(()) => {
                        *size = [value.config.width, value.config.height];
                        status.store(MAP_STATUS_SURFACE_READY, Ordering::Release);
                    }
                    Err(error) => {
                        status.store(MAP_STATUS_FAILED, Ordering::Release);
                        log::error!("Unable to reattach embedded Felrax map: {error}");
                    }
                }
            } else {
                match SurfaceRenderer::new(window) {
                    Ok(value) => {
                        *size = [value.config.width, value.config.height];
                        let native_ui = NativeMapUi::new(
                            runtime.clone(),
                            &value,
                            data_dir.to_path_buf(),
                            pixels_per_point,
                            repaint_sender,
                        );
                        if let Some(activity) = activity {
                            if let Err(error) =
                                init_ime_for_embedded_activity(native_ui.context.clone(), activity)
                            {
                                log::error!("Unable to initialize embedded Android IME: {error}");
                            }
                        }
                        *ui = Some(native_ui);
                        *renderer = Some(value);
                        status.store(MAP_STATUS_SURFACE_READY, Ordering::Release);
                    }
                    Err(error) => {
                        status.store(MAP_STATUS_FAILED, Ordering::Release);
                        log::error!("Unable to initialize embedded Felrax map: {error}");
                    }
                }
            }
        }
        Command::SurfaceChanged(width, height) => {
            *size = [width.max(1), height.max(1)];
            if let Some(renderer) = renderer.as_mut() {
                renderer.resize(size[0], size[1]);
            }
        }
        Command::SurfaceDestroyed(acknowledgement) => {
            status.store(MAP_STATUS_STARTING, Ordering::Release);
            events.clear();
            let had_active_touches = !active_touches.is_empty();
            let primary_position = primary_touch_id
                .and_then(|id| active_touches.get(&id).copied())
                .unwrap_or(egui::Pos2::ZERO);
            for (id, position) in active_touches.drain() {
                events.push(egui::Event::Touch {
                    device_id: egui::TouchDeviceId(0),
                    id: egui::TouchId(id as u64),
                    phase: egui::TouchPhase::Cancel,
                    pos: position,
                    force: None,
                });
            }
            if had_active_touches {
                diagnostics.touch_resets += 1;
            }
            if primary_touch_id.is_some() {
                release_primary_touch(
                    events,
                    primary_touch_id,
                    primary_position,
                    pixels_per_point,
                    true,
                );
            }
            if let Some(renderer) = renderer.as_mut() {
                renderer.detach_surface();
            }
            let _ = acknowledgement.send(());
        }
        Command::Touch {
            action, id, x, y, ..
        } => {
            let position = egui::Pos2::new(x, y);
            if action == 0 && !active_touches.is_empty() {
                diagnostics.touch_resets += 1;
                let primary_position = primary_touch_id
                    .and_then(|primary_id| active_touches.get(&primary_id).copied())
                    .unwrap_or(position);
                for (stale_id, stale_position) in active_touches.drain() {
                    events.push(egui::Event::Touch {
                        device_id: egui::TouchDeviceId(0),
                        id: egui::TouchId(stale_id as u64),
                        phase: egui::TouchPhase::Cancel,
                        pos: stale_position,
                        force: None,
                    });
                }
                release_primary_touch(
                    events,
                    primary_touch_id,
                    primary_position,
                    pixels_per_point,
                    true,
                );
            }
            let phase = match action {
                0 => Some(egui::TouchPhase::Start),
                1 | 6 => Some(egui::TouchPhase::End),
                2 => Some(egui::TouchPhase::Move),
                3 => Some(egui::TouchPhase::Cancel),
                5 => Some(egui::TouchPhase::Start),
                _ => None,
            };
            if let Some(phase) = phase {
                match action {
                    0 | 5 => {
                        active_touches.insert(id, position);
                    }
                    2 => {
                        if let Some(active_position) = active_touches.get_mut(&id) {
                            *active_position = position;
                        }
                    }
                    1 | 3 | 6 => {
                        active_touches.remove(&id);
                    }
                    _ => {}
                }
                events.push(egui::Event::Touch {
                    device_id: egui::TouchDeviceId(0),
                    id: egui::TouchId(id as u64),
                    phase,
                    pos: position,
                    force: None,
                });

                match action {
                    0 if primary_touch_id.is_none() => {
                        *primary_touch_id = Some(id);
                        events.push(egui::Event::PointerMoved(position));
                        events.push(egui::Event::PointerButton {
                            pos: position,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: egui::Modifiers::default(),
                        });
                    }
                    2 if *primary_touch_id == Some(id) => {
                        events.push(egui::Event::PointerMoved(position));
                    }
                    1 | 6 if *primary_touch_id == Some(id) => {
                        let next_primary = if action == 6 {
                            active_touches
                                .iter()
                                .next()
                                .map(|(next_id, next_position)| (*next_id, *next_position))
                        } else {
                            None
                        };
                        release_primary_touch(
                            events,
                            primary_touch_id,
                            position,
                            pixels_per_point,
                            next_primary.is_some(),
                        );
                        if let Some((next_id, next_position)) = next_primary {
                            *primary_touch_id = Some(next_id);
                            events.push(egui::Event::PointerMoved(next_position));
                            events.push(egui::Event::PointerButton {
                                pos: next_position,
                                button: egui::PointerButton::Primary,
                                pressed: true,
                                modifiers: egui::Modifiers::default(),
                            });
                        }
                    }
                    3 if *primary_touch_id == Some(id) => {
                        diagnostics.touch_resets += 1;
                        release_primary_touch(
                            events,
                            primary_touch_id,
                            position,
                            pixels_per_point,
                            true,
                        );
                    }
                    _ => {}
                }
            }
        }
        Command::Repaint(_) => {}
        Command::TrimMemory(aggressive) => {
            if let Some(ui) = ui.as_mut() {
                ui.trim_memory(aggressive);
            }
        }
        Command::Stop => return true,
    }
    false
}

fn release_primary_touch(
    events: &mut Vec<egui::Event>,
    primary_touch_id: &mut Option<i32>,
    position: egui::Pos2,
    pixels_per_point: f32,
    cancelled: bool,
) {
    if primary_touch_id.take().is_some() {
        let position = if cancelled {
            let moved_position = position + egui::vec2(12.0 * pixels_per_point, 0.0);
            events.push(egui::Event::PointerMoved(moved_position));
            moved_position
        } else {
            position
        };
        events.push(egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::default(),
        });
        events.push(egui::Event::PointerGone);
    }
}
