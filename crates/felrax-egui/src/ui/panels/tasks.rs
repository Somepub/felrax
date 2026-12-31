//! Map task browser and editor, shared by standalone and hosted maps.

use crate::{
    ui::{
        components::{
            ActionButtonSpec, ActionRow, ButtonContent, ButtonSize, ButtonVariant,
            ComponentButtons, ComponentDisplay, ComponentIcons, ComponentInputs, ComponentLayout,
            ComponentRows, ComponentSelect, EmptyStateContent, PanelShell, PillState,
            SectionHeader, TextInputSpec, UiIcon, UiTheme, default_footer_h, fit_label,
        },
        panels::feature_tools::{paint_task_symbol, paint_task_symbol_on_map, task_symbol_picker},
        state::{Panel, UiStateHandle},
    },
    ui_runtime::UiRuntime,
};
use eframe::egui::{
    Align, Align2, Area, FontId, Frame, Id, Layout, Pos2, Rect, RichText, Sense, Shape, Stroke,
    TextEdit, Ui, pos2, vec2,
};
use felrax_core::{
    felrax_message::{MapTask, MilGraphic, MilSymbol, Point, feature::Geom, map_task::Location},
    group::display_group_id,
    map::{
        MapObjectInfo, MapObjectInfoStore, MapObjectPayload, MapTaskUiRequest,
        lat_lon_to_web_mercator,
    },
    tasks::{self, Change, TaskSymbol},
};
use galileo::MapView;
use galileo_types::cartesian::CartesianPoint2d as _;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

#[derive(Clone, Default)]
struct TaskRenderSnapshot {
    marker_scale: f32,
    tasks: Vec<MapTask>,
    own_uid: String,
    local_fix: Option<((f64, f64), Option<f64>)>,
    object_revision: u64,
    objects: Arc<HashMap<String, TaskObjectPosition>>,
}

#[derive(Clone, Copy)]
struct TaskObjectPosition {
    position: Option<(f64, f64)>,
    speed: Option<f64>,
}

fn resolve_task_snapshot(
    ctx: &eframe::egui::Context,
    id: Id,
    updated: Option<Arc<TaskRenderSnapshot>>,
) -> Option<Arc<TaskRenderSnapshot>> {
    if let Some(snapshot) = updated {
        ctx.data_mut(|data| data.insert_temp(id, snapshot.clone()));
        Some(snapshot)
    } else {
        ctx.request_repaint_after(web_time::Duration::from_millis(16));
        ctx.data(|data| data.get_temp(id))
    }
}

#[derive(Default)]
pub(crate) struct TasksPanel {
    scope: Option<String>,
    draft: Option<MapTask>,
    added: BTreeSet<String>,
    unshared: BTreeSet<String>,
    picking: bool,
    error: Option<String>,
    confirm_delete: bool,
    filter: TaskFilter,
    viewing: Option<String>,
    source: Option<TaskSource>,
    notice: Option<(String, f64)>,
    watched: Option<(String, u64)>,
}

struct TaskSource {
    object_uid: Option<String>,
    label: Option<String>,
    planned_speed_kmh: u32,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum TaskFilter {
    #[default]
    Active,
    Completed,
    All,
}

impl TasksPanel {
    fn create(&mut self, location: Option<Location>) {
        self.viewing = None;
        self.draft = Some(MapTask {
            location,
            status: "open".into(),
            title: self
                .source
                .as_ref()
                .and_then(|source| source.label.as_ref())
                .map_or_else(|| "Survey".into(), |label| format!("{label} task")),
            assignee_feature_uid: self
                .source
                .as_ref()
                .and_then(|source| source.object_uid.clone())
                .unwrap_or_default(),
            kind: "Survey".into(),
            external_reference: self.scope.clone().unwrap_or_default(),
            planned_speed_mps: self
                .source
                .as_ref()
                .map_or(0., |source| f64::from(source.planned_speed_kmh) / 3.6),
            ..Default::default()
        });
        self.added.clear();
        self.unshared.clear();
        self.error = None;
        self.confirm_delete = false;
    }
    pub(crate) fn start_at(&mut self, lat: f64, lon: f64) {
        if self.draft.is_none() {
            self.scope = None;
            self.create(Some(Location::Position(Point { lat, lon })));
        } else {
            self.error = Some("Finish the current task first".into());
        }
    }
    pub(crate) fn open(
        &mut self,
        request: MapTaskUiRequest,
        menu: &UiStateHandle,
    ) -> Result<(), &'static str> {
        if self.draft.is_some() || self.picking {
            return Err("A task is already being edited");
        }
        self.error = None;
        self.viewing = None;
        self.source = None;
        self.notice = None;
        self.filter = TaskFilter::Active;
        match request {
            MapTaskUiRequest::Browse { external_reference } => self.scope = external_reference,
            MapTaskUiRequest::Create { external_reference } => {
                self.scope = external_reference;
                self.create(None);
            }
            MapTaskUiRequest::SelectLocation { external_reference } => {
                self.scope = external_reference;
                self.create(None);
                self.picking = true;
            }
        }
        if self.picking {
            menu.write().close_all();
        } else {
            menu.write().open_panel(Panel::Tasks);
        }
        Ok(())
    }

    pub(crate) fn open_object(
        &mut self,
        reference: Option<String>,
        object_uid: Option<String>,
        label: Option<String>,
        planned_speed_kmh: Option<u32>,
        menu: &UiStateHandle,
    ) -> Result<(), &'static str> {
        self.open(
            MapTaskUiRequest::Browse {
                external_reference: reference,
            },
            menu,
        )?;
        self.source = Some(TaskSource {
            object_uid,
            label,
            planned_speed_kmh: planned_speed_kmh.unwrap_or(40).clamp(1, 1000),
        });
        Ok(())
    }

    pub(crate) fn picking_location(&self) -> bool {
        self.picking
    }

    pub(crate) fn set_location(&mut self, lat: f64, lon: f64, runtime: &UiRuntime) {
        self.picking = false;
        if let Some(task) = &mut self.draft {
            let location = Some(Location::Position(Point { lat, lon }));
            let map_state = runtime.map_state();
            move_task(task, location, &map_state.read().object_info.read());
        }
    }

    pub(crate) fn paint(&self, ui: &mut Ui, runtime: &UiRuntime, view: &MapView, rect: Rect) {
        let snapshot_id = ui.make_persistent_id("task_render_snapshot");
        let cached = ui
            .ctx()
            .data(|data| data.get_temp::<Arc<TaskRenderSnapshot>>(snapshot_id));
        let updated = (|| {
            let profile_handle = runtime.profile();
            let profile = profile_handle.try_read()?;
            let sizes = profile.settings.marker_sizes;
            let own_uid = profile.identity.uid.clone();
            let tasks = profile
                .tasks
                .records
                .values()
                .map(|record| record.task.clone())
                .collect::<Vec<_>>();
            drop(profile);
            if tasks.is_empty() && self.draft.is_none() {
                return Some(Arc::new(TaskRenderSnapshot::default()));
            }
            let state_handle = runtime.map_state();
            let state = state_handle.try_read()?;
            let gps = state.current_gps.try_read()?;
            let local_fix = gps
                .as_ref()
                .map(|gps| ((gps.latitude, gps.longitude), gps.speed));
            let object_store = state.object_info.try_read()?;
            let object_revision = object_store.revision();
            let objects = cached
                .as_ref()
                .filter(|snapshot| snapshot.object_revision == object_revision)
                .map(|snapshot| snapshot.objects.clone())
                .unwrap_or_else(|| {
                    Arc::new(
                        object_store
                            .all()
                            .map(|object| {
                                let speed = match &object.payload {
                                    MapObjectPayload::Pli(pli)
                                    | MapObjectPayload::SelfMarker(pli) => pli.speed_mps,
                                    MapObjectPayload::Feature(_) => None,
                                };
                                (
                                    object.object_id.clone(),
                                    TaskObjectPosition {
                                        position: object.position(),
                                        speed,
                                    },
                                )
                            })
                            .collect(),
                    )
                });
            Some(Arc::new(TaskRenderSnapshot {
                marker_scale: sizes.scale(sizes.tasks),
                tasks,
                own_uid,
                local_fix,
                object_revision,
                objects,
            }))
        })();
        let Some(snapshot) = resolve_task_snapshot(ui.ctx(), snapshot_id, updated) else {
            return;
        };
        let scale = snapshot.marker_scale;
        let objects = &snapshot.objects;
        let painter = ui.painter().with_clip_rect(rect);
        let screen_position = |(lat, lon): (f64, f64)| {
            if !lat.is_finite() || !lon.is_finite() || lat.abs() > 90. || lon.abs() > 180. {
                return None;
            }
            let screen = view.map_to_screen(lat_lon_to_web_mercator(lat, lon))?;
            let point = rect.min + vec2(screen.x() as f32, screen.y() as f32);
            (point.x.is_finite() && point.y.is_finite()).then_some(point)
        };
        let mut occupied = objects
            .values()
            .filter_map(|object| {
                let point = screen_position(object.position?)?;
                rect.contains(point)
                    .then(|| Rect::from_center_size(point, vec2(34., 34.)))
            })
            .collect::<Vec<_>>();
        let mut labels = Vec::new();
        let mut travel_badges = Vec::new();
        for task in &snapshot.tasks {
            if task.status == "done"
                || self
                    .draft
                    .as_ref()
                    .is_some_and(|draft| draft.uid == task.uid)
            {
                continue;
            }
            let pos = match &task.location {
                Some(Location::Position(p)) => Some((p.lat, p.lon)),
                Some(Location::FeatureUid(id)) => objects.get(id).and_then(|o| o.position),
                None => None,
            };
            let Some(center) = pos.and_then(screen_position) else {
                continue;
            };
            let assignee_object = objects.get(&task.assignee_feature_uid);
            let assigned_to_me = !task.assignee_feature_uid.is_empty()
                && task.assignee_feature_uid == snapshot.own_uid;
            let local_fix = snapshot
                .local_fix
                .filter(|(pos, _)| assigned_to_me && valid_task_position(pos.0, pos.1));
            let assignee = assignee_object
                .and_then(|o| o.position)
                .or_else(|| local_fix.map(|(pos, _)| pos));
            let distance = assignee.zip(pos).map(|(a, b)| distance_meters(a, b));
            let speed = assignee_object
                .and_then(|object| object.speed)
                .or_else(|| local_fix.and_then(|(_, speed)| speed))
                .filter(|speed| speed.is_finite() && *speed > 0.1)
                .or_else(|| (task.planned_speed_mps > 0.1).then_some(task.planned_speed_mps));
            let measurement = distance.map(|meters| travel_badge(meters, speed));
            let color = task_color(&task.kind);
            if let Some(start) = assignee.and_then(screen_position) {
                let delta = center - start;
                let length = delta.length();
                if length > 40. * scale {
                    let direction = delta / length;
                    let end = center - direction * 19. * scale;
                    if let Some((a, b)) = clip_segment(start, end, rect) {
                        painter.extend(Shape::dashed_line(
                            &[a, b],
                            Stroke::new(4.5, eframe::egui::Color32::from_rgb(15, 20, 27)),
                            6.,
                            5.,
                        ));
                        painter.extend(Shape::dashed_line(
                            &[a, b],
                            Stroke::new(2.2, color),
                            6.,
                            5.,
                        ));
                        if let Some(badge) = &measurement {
                            travel_badges.push((task.uid.clone(), a, b, badge.clone(), color));
                        }
                    }
                    if rect.contains(end) {
                        let side = vec2(-direction.y, direction.x);
                        painter.add(Shape::convex_polygon(
                            vec![
                                end,
                                end - direction * 11. + side * 5.,
                                end - direction * 11. - side * 5.,
                            ],
                            color,
                            Stroke::new(1.5, eframe::egui::Color32::from_rgb(15, 20, 27)),
                        ));
                    }
                }
            }
            if !rect.contains(center) {
                continue;
            }
            occupied.push(Rect::from_center_size(center, vec2(36., 36.) * scale));
            let symbol = TaskSymbol::for_task(task);
            occupied.push(paint_task_symbol_on_map(ui, center, symbol, color, scale));
            labels.push((center, task, measurement, color));
        }
        let mut badged_tasks = BTreeSet::new();
        for (uid, a, b, badge, color) in travel_badges {
            let galley = painter.layout_no_wrap(
                badge,
                FontId::proportional(12.),
                eframe::egui::Color32::WHITE,
            );
            let size = galley.size() + vec2(12., 6.);
            if let Some(bounds) = place_travel_badge(a, b, size, rect, &occupied) {
                badged_tasks.insert(uid);
                occupied.push(bounds.expand(2.));
                painter.rect_filled(bounds, 4., eframe::egui::Color32::from_rgb(15, 20, 27));
                painter.rect_stroke(
                    bounds,
                    4.,
                    Stroke::new(1., color),
                    eframe::egui::StrokeKind::Inside,
                );
                painter.galley(
                    bounds.min + vec2(6., 3.),
                    galley,
                    eframe::egui::Color32::WHITE,
                );
            }
        }
        for (center, task, measurement, color) in labels {
            let colors = ui.visuals();
            let title = fit_label(ui, &task.title, 180., 14.);
            let label =
                painter.layout_no_wrap(title, FontId::proportional(14.), colors.text_color());
            let measurement = if badged_tasks.contains(&task.uid) {
                None
            } else {
                measurement
            };
            let measurement = match (measurement, task.estimated_duration_minutes) {
                (Some(text), minutes) if minutes > 0 => {
                    Some(format!("{text} · Task {}", duration_label(minutes)))
                }
                (None, minutes) if minutes > 0 => Some(format!("Task {}", duration_label(minutes))),
                (text, _) => text,
            };
            let badge = measurement
                .map(|text| painter.layout_no_wrap(text, FontId::proportional(11.), color));
            let size = vec2(
                label
                    .size()
                    .x
                    .max(badge.as_ref().map_or(0., |b| b.size().x))
                    + 8.,
                label.size().y + badge.as_ref().map_or(0., |b| b.size().y + 2.) + 6.,
            );
            if let Some(bounds) = place_task_label(center, size, rect, &occupied, scale) {
                occupied.push(bounds.expand(2.));
                painter.rect_filled(bounds, 3., colors.panel_fill);
                painter.galley(bounds.min + vec2(4., 3.), label, colors.text_color());
                if let Some(badge) = badge {
                    let y = bounds.bottom() - badge.size().y - 3.;
                    painter.galley(pos2(bounds.left() + 4., y), badge, color);
                }
            }
        }
        if let Some(task) = &self.draft {
            let position = match &task.location {
                Some(Location::Position(p)) => Some((p.lat, p.lon)),
                Some(Location::FeatureUid(id)) => objects.get(id).and_then(|o| o.position),
                None => None,
            };
            if let Some(center) = position
                .and_then(screen_position)
                .filter(|p| rect.contains(*p))
            {
                let color = task_color(&task.kind);
                painter.circle_stroke(center, 20. * scale, Stroke::new(1.5, color));
                let symbol = TaskSymbol::for_task(task);
                paint_task_symbol_on_map(ui, center, symbol, color, scale);
            }
        }
    }
    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        runtime: &UiRuntime,
        menu: &UiStateHandle,
        focus: &mut Option<(f64, f64)>,
        compact: bool,
    ) {
        let map_state = runtime.map_state();
        let fill = compact && ui.ctx().content_rect().width() < 800.;
        if let Some((uid, previous)) = &self.watched {
            let profile = runtime.profile();
            if let Some(profile) = profile.try_read()
                && let Some(record) = profile.tasks.records.get(uid)
                && record.task.arrived_at != *previous
            {
                let task = &record.task;
                if task.arrived_at != 0 {
                    self.notice = Some((
                        format!("{} / {}", task_status_label(task), task.title),
                        ui.input(|input| input.time) + 4.,
                    ));
                }
                self.watched = Some((task.uid.clone(), task.arrived_at));
            }
        }
        if compact && let Some((text, until)) = &self.notice {
            if ui.input(|input| input.time) < *until {
                Area::new(Id::unique("task_result"))
                    .anchor(Align2::CENTER_BOTTOM, [0., -8.])
                    .interactable(false)
                    .show(ui.ctx(), |ui| {
                        Frame::popup(ui.style()).show(ui, |ui| {
                            ui.label(text);
                        });
                    });
            } else {
                self.notice = None;
            }
        }
        if !compact && self.draft.is_none() && !self.picking {
            let request = map_state.read().task_ui_request.write().take();
            if let Some(request) = request
                && let Err(error) = self.open(request, menu)
            {
                log::warn!("Unable to open map tasks: {error}");
            }
        }
        if self.picking {
            Area::new(Id::unique("task_location_picker"))
                .anchor(Align2::CENTER_TOP, [0.0, 12.0])
                .show(ui.ctx(), |ui| {
                    let theme = UiTheme::tactical_dark();
                    Frame::new()
                        .fill(theme.card)
                        .corner_radius(10.)
                        .inner_margin(10.)
                        .stroke(Stroke::new(1., theme.border))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Select task location").color(theme.text));
                                if action(
                                    ui,
                                    theme,
                                    "Cancel",
                                    ButtonVariant::Secondary,
                                    UiIcon::ArrowLeft,
                                ) {
                                    self.picking = false;
                                    menu.write().open_panel(Panel::Tasks);
                                }
                            })
                        });
                });
        }
        if !menu.read().is_open(Panel::Tasks) {
            return;
        }

        let profile = runtime.profile();
        let (records, groups, me) = {
            let Some(profile) = profile.try_read() else {
                ui.ctx().request_repaint();
                return;
            };
            let groups = profile
                .groups
                .entries
                .values()
                .filter(|g| g.enabled)
                .map(|g| (display_group_id(g.id), g.name.clone()))
                .collect::<Vec<_>>();
            (
                profile.tasks.records.clone(),
                groups,
                profile.identity.uid.clone(),
            )
        };
        if self.draft.is_none()
            && let Some(id) = self.viewing.clone()
        {
            if let Some(record) = records.get(&id) {
                let task = &record.task;
                let location = match &task.location {
                    Some(Location::Position(p)) => Some((p.lat, p.lon)),
                    Some(Location::FeatureUid(id)) => map_state
                        .read()
                        .object_info
                        .read()
                        .get(id)
                        .and_then(|o| o.position()),
                    None => None,
                };
                let mut back = false;
                let mut edit = false;
                let mut complete = false;
                let mut pick_destination = false;
                let mut remove = false;
                let response = PanelShell::new("task_details")
                    .fill_viewport(fill)
                    .header_height(if compact {
                        48.
                    } else {
                        crate::ui::components::default_header_h()
                    })
                    .title(&task.title)
                    .subtitle(task_status_label(task))
                    .icon(UiIcon::Check)
                    .show_with_footer(
                        ui,
                        |ui, theme| {
                            if compact {
                                ui.horizontal_wrapped(|ui| {
                                    ui.strong(task_status_label(task));
                                    if task.status != "done" {
                                        complete = action(
                                            ui,
                                            theme,
                                            "Mark complete",
                                            ButtonVariant::Primary,
                                            UiIcon::Check,
                                        );
                                    }
                                    edit = action(
                                        ui,
                                        theme,
                                        "Edit",
                                        ButtonVariant::Secondary,
                                        UiIcon::Map,
                                    );
                                });
                            }
                            if !task.kind.is_empty() {
                                ui.label(&task.kind);
                            }
                            if task.arrived_at != 0 {
                                ui.colored_label(theme.text_muted, "Arrival recorded");
                            }
                            if !task.assignee_feature_uid.is_empty() {
                                let state = map_state.read();
                                let objects = state.object_info.read();
                                let name = if task.assignee_feature_uid == me {
                                    "Me".into()
                                } else {
                                    objects
                                        .get(&task.assignee_feature_uid)
                                        .map(object_name)
                                        .unwrap_or_else(|| "Object unavailable".into())
                                };
                                ui.label(format!("Assignee · {name}"));
                            }
                            if !task.description.is_empty() {
                                ui.label(&task.description);
                            }
                            if action(
                                ui,
                                theme,
                                "Show on map",
                                ButtonVariant::Secondary,
                                UiIcon::MapPin,
                            ) && let Some(position) = location
                            {
                                *focus = Some(position);
                                menu.write().close_panel(Panel::Tasks);
                            }
                            if location.is_none() {
                                ui.colored_label(theme.text_muted, "No destination available");
                            }
                            for (label, icon) in [
                                ("Edit", UiIcon::Check),
                                ("Change destination", UiIcon::MapPin),
                                ("Change symbol", UiIcon::Map),
                                ("Change status", UiIcon::Check),
                                ("Manage sharing", UiIcon::Users),
                            ] {
                                if !compact
                                    && action(ui, theme, label, ButtonVariant::Secondary, icon)
                                {
                                    if label == "Change destination" {
                                        pick_destination = true;
                                    } else {
                                        edit = true;
                                    }
                                }
                            }
                            if task.owner_uid == me {
                                if self.confirm_delete {
                                    ui.colored_label(
                                        theme.danger,
                                        "Delete this task for everyone?",
                                    );
                                }
                                if action(
                                    ui,
                                    theme,
                                    if self.confirm_delete {
                                        "Confirm delete"
                                    } else {
                                        "Delete task"
                                    },
                                    ButtonVariant::Danger,
                                    UiIcon::Trash,
                                ) {
                                    if self.confirm_delete {
                                        remove = true;
                                    } else {
                                        self.confirm_delete = true;
                                    }
                                }
                            }
                            if let Some(error) = &self.error {
                                ui.colored_label(theme.danger, error);
                            }
                        },
                        |ui, theme| {
                            back = action(
                                ui,
                                theme,
                                "Back to tasks",
                                ButtonVariant::Ghost,
                                UiIcon::ArrowLeft,
                            );
                        },
                    );
                if back || response.close_clicked {
                    self.viewing = None;
                }
                if edit || pick_destination {
                    let mut draft = task.clone();
                    if TaskSymbol::chosen_in(&draft).is_none() {
                        draft.destination_symbol.clear();
                    }
                    self.draft = Some(draft);
                    self.added.clear();
                    self.unshared.clear();
                    self.confirm_delete = false;
                    self.error = None;
                    if pick_destination {
                        self.picking = true;
                        menu.write().close_all();
                    }
                }
                if complete || remove {
                    let change = if complete {
                        let mut updated = task.clone();
                        updated.status = "done".into();
                        Change::Update(updated)
                    } else {
                        Change::Remove(task.uid.clone(), task.revision)
                    };
                    match tasks::apply(
                        &profile,
                        &map_state,
                        &runtime.dispatcher(),
                        change,
                        &BTreeSet::new(),
                        None,
                    ) {
                        Ok(_) => {
                            if complete {
                                self.filter = TaskFilter::Completed;
                                self.viewing = Some(task.uid.clone());
                            } else {
                                self.viewing = None;
                            }
                            self.confirm_delete = false;
                            self.error = None;
                        }
                        Err(error) => {
                            log::warn!("Task change rejected: {error}");
                            self.error = Some(error.into());
                        }
                    }
                }
                if response.close_clicked {
                    menu.write().close_panel(Panel::Tasks);
                }
                return;
            }
            self.viewing = None;
        }
        let Some(task) = &mut self.draft else {
            let mut visible = records
                .values()
                .filter(|r| {
                    (match self.filter {
                        TaskFilter::Active => r.task.status != "done",
                        TaskFilter::Completed => r.task.status == "done",
                        TaskFilter::All => true,
                    }) && self
                        .scope
                        .as_ref()
                        .is_none_or(|s| s == &r.task.external_reference)
                })
                .collect::<Vec<_>>();
            visible.sort_by_cached_key(|r| (r.task.status == "done", r.task.title.to_lowercase()));
            let mut create = false;
            let response = PanelShell::new("map_tasks_panel")
                .fill_viewport(fill)
                .header_height(if compact {
                    48.
                } else {
                    crate::ui::components::default_header_h()
                })
                .title("Tasks")
                .title_badge(
                    self.source
                        .as_ref()
                        .and_then(|source| source.label.as_deref())
                        .unwrap_or_default(),
                )
                .icon(UiIcon::Check)
                .subtitle(format!(
                    "{} open / {} total",
                    visible.iter().filter(|r| r.task.status == "open").count(),
                    visible.len()
                ))
                .show_with_footer(
                    ui,
                    |ui, theme| {
                        ui.spacing_mut().item_spacing.y = 8.;
                        ui.horizontal_wrapped(|ui| {
                            for (filter, label) in [
                                (TaskFilter::Active, "Active"),
                                (TaskFilter::Completed, "Completed"),
                                (TaskFilter::All, "All"),
                            ] {
                                if ui.selectable_label(self.filter == filter, label).clicked() {
                                    self.filter = filter;
                                }
                            }
                        });
                        if self.scope.is_some()
                            && action(
                                ui,
                                theme,
                                "All tasks",
                                ButtonVariant::Ghost,
                                UiIcon::ArrowLeft,
                            )
                        {
                            self.scope = None;
                            self.source = None;
                        }
                        if visible.is_empty() {
                            ComponentDisplay::framed_empty_state(
                                ui,
                                theme,
                                EmptyStateContent {
                                    icon: UiIcon::Check,
                                    title: "No tasks yet",
                                    body: "Create a task here or pick a point on the map.",
                                },
                            );
                        }
                        for record in visible {
                            let task = &record.task;
                            let sharing = if record.groups.is_empty() {
                                "Private"
                            } else {
                                "Shared"
                            };
                            let mut parts = vec![sharing.to_owned()];
                            if !task.kind.is_empty() {
                                parts.push(task.kind.clone());
                            }
                            if !task.assignee_feature_uid.is_empty()
                                && task.assignee_feature_uid == me
                            {
                                parts.push("Me".into());
                            } else if !task.assignee_feature_uid.is_empty() {
                                let state = map_state.read();
                                let objects = state.object_info.read();
                                if let Some(object) = objects.get(&task.assignee_feature_uid) {
                                    parts.push(object_name(object));
                                }
                            } else if !task.assignee.is_empty() {
                                parts.push(task.assignee.clone());
                            }
                            let narrow = compact && ui.available_width() < 340.;
                            if narrow {
                                parts.insert(0, task_status_label(task).to_owned());
                            }
                            let width =
                                (ui.available_width() - if narrow { 76. } else { 166. }).max(24.);
                            let title = fit_label(ui, &task.title, width, 14.);
                            let subtitle = fit_label(ui, &parts.join(" / "), width, 11.);
                            if ComponentRows::action_row_with_leading(
                                ui,
                                theme,
                                &task.uid,
                                ActionRow::new(&title)
                                    .subtitle(&subtitle)
                                    .icon(UiIcon::MapPin),
                                |ui, rect| {
                                    let symbol = TaskSymbol::for_task(task);
                                    paint_task_symbol(ui, rect, symbol, task_color(&task.kind));
                                },
                                |ui| {
                                    if narrow {
                                        return;
                                    }
                                    let (rect, _) =
                                        ui.allocate_exact_size(vec2(90., 24.), Sense::hover());
                                    let label = fit_label(ui, task_status_label(task), 76., 12.);
                                    ComponentDisplay::status_pill(
                                        ui,
                                        rect,
                                        theme,
                                        &label,
                                        if task.status == "done" {
                                            PillState::Active
                                        } else {
                                            PillState::Inactive
                                        },
                                    );
                                },
                            ) {
                                self.viewing = Some(task.uid.clone());
                                self.added.clear();
                                self.unshared.clear();
                                self.confirm_delete = false;
                                self.error = None;
                            }
                        }
                    },
                    |ui, theme| {
                        create =
                            action(ui, theme, "New task", ButtonVariant::Primary, UiIcon::Plus);
                    },
                );
            if create {
                self.viewing = None;
                self.create(None);
            }
            if response.close_clicked {
                menu.write().close_panel(Panel::Tasks);
            }
            return;
        };
        let current = records.get(&task.uid);
        let new = task.uid.is_empty();
        let owner = new || current.is_some_and(|r| r.task.owner_uid == me);
        let editable = owner
            || current.is_some_and(|r| {
                r.groups
                    .iter()
                    .any(|id| groups.iter().any(|(key, _)| key == id))
            });
        let mut save = false;
        let mut cancel = false;
        let mut remove = false;
        let mut confirm = self.confirm_delete;
        let shared = current.is_some_and(|r| !r.groups.is_empty());
        let response = PanelShell::new("map_task_editor")
            .fill_viewport(fill)
            .header_height(if compact {
                48.
            } else {
                crate::ui::components::default_header_h()
            })
            .footer_height(
                (if compact { 44. } else { default_footer_h() })
                    + if self.error.is_some() { 46. } else { 0. },
            )
            .title(if new { "New task" } else { "Edit task" })
            .title_badge(
                self.source
                    .as_ref()
                    .and_then(|source| source.label.as_deref())
                    .unwrap_or_default(),
            )
            .subtitle(if shared {
                "Shared with groups"
            } else if self.added.is_empty() {
                "Private"
            } else {
                "Share on save"
            })
            .icon(UiIcon::Check)
            .show_with_footer(
                ui,
                |ui, theme| {
                    ui.spacing_mut().item_spacing.y = 8.;
                    if !editable {
                        ui.colored_label(theme.danger, "Task unavailable or group disabled");
                    }
                    ui.add_enabled_ui(editable, |ui| {
                        if compact && task.location.is_some() {
                            show_travel_estimate(ui, theme, task, runtime);
                        }
                        task_fields(ui, theme, task, &map_state, &me, compact);
                        location_fields(ui, theme, task, runtime, &mut self.picking, menu, compact);

                        if compact && !task.assignee_feature_uid.is_empty() {
                            ui.checkbox(&mut task.auto_complete_on_arrival, "Complete on arrival");
                        }
                        if compact {
                            ui.collapsing(
                                RichText::new("Destination symbol").color(theme.text),
                                |ui| {
                                    symbol_fields(ui, theme, task);
                                },
                            );
                        } else {
                            symbol_fields(ui, theme, task);
                        }
                        arrival_settings(ui, theme, task, compact);
                        ui.collapsing(RichText::new("Sharing").color(theme.text), |ui| {
                            if groups.is_empty() {
                                ComponentDisplay::info_line(
                                    ui,
                                    theme,
                                    UiIcon::Info,
                                    "No enabled groups",
                                );
                            }
                            for (id, name) in &groups {
                                let shared = current.is_some_and(|r| r.groups.contains(id));
                                let mut selected = (shared && !self.unshared.contains(id))
                                    || self.added.contains(id);
                                if !owner {
                                    if shared {
                                        ComponentRows::status_row(ui, theme, name, "Shared", true);
                                    }
                                } else if ui
                                    .push_id(id, |ui| {
                                        ComponentRows::toggle_card(
                                            ui,
                                            theme,
                                            name,
                                            "",
                                            &mut selected,
                                            46.,
                                            true,
                                        )
                                    })
                                    .inner
                                {
                                    if shared {
                                        if selected {
                                            self.unshared.remove(id);
                                        } else {
                                            self.unshared.insert(id.clone());
                                        }
                                    } else if selected {
                                        self.added.insert(id.clone());
                                    } else {
                                        self.added.remove(id);
                                    }
                                }
                            }
                        });
                        details(ui, theme, task);
                        if owner && !new {
                            if self.confirm_delete {
                                ui.colored_label(theme.danger, "Delete this task for everyone?");
                            }
                            ui.horizontal_wrapped(|ui| {
                                if action(
                                    ui,
                                    theme,
                                    if self.confirm_delete {
                                        "Confirm delete"
                                    } else {
                                        "Delete task"
                                    },
                                    ButtonVariant::Danger,
                                    UiIcon::Trash,
                                ) {
                                    if self.confirm_delete {
                                        remove = true;
                                    } else {
                                        confirm = true;
                                    }
                                }
                                if self.confirm_delete
                                    && action(
                                        ui,
                                        theme,
                                        "Keep",
                                        ButtonVariant::Ghost,
                                        UiIcon::ArrowLeft,
                                    )
                                {
                                    confirm = false;
                                }
                            });
                        }
                    });
                },
                |ui, theme| {
                    if let Some(error) = &self.error {
                        ui.colored_label(theme.danger, error);
                    }
                    ui.horizontal(|ui| {
                        cancel =
                            action(ui, theme, "Cancel", ButtonVariant::Ghost, UiIcon::ArrowLeft);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            save = ui
                                .add_enabled_ui(editable, |ui| {
                                    action(
                                        ui,
                                        theme,
                                        if new { "Create" } else { "Save" },
                                        ButtonVariant::Primary,
                                        UiIcon::Check,
                                    )
                                })
                                .inner;
                        });
                    });
                },
            );
        self.confirm_delete = confirm;
        if cancel || response.close_clicked {
            self.draft = None;
            self.error = None;
            self.picking = false;
            if response.close_clicked {
                menu.write().close_panel(Panel::Tasks);
            }
        } else if save || remove {
            if save
                && new
                && compact
                && task.location.is_none()
                && !task.assignee_feature_uid.is_empty()
                && task.status != "done"
            {
                self.error = Some("Pick a destination or choose an object".into());
                return;
            }
            if new && task.title.trim().is_empty() {
                task.title = if task.kind.is_empty() {
                    "Task".into()
                } else {
                    task.kind.clone()
                };
            }
            let change = if remove {
                self.added.clear();
                Change::Remove(task.uid.clone(), task.revision)
            } else if new {
                Change::Create(task.clone())
            } else if owner {
                let mut sharing = current.map_or_else(BTreeSet::new, |r| r.groups.clone());
                sharing.retain(|id| !self.unshared.contains(id));
                sharing.extend(self.added.iter().cloned());
                Change::UpdateSharing(task.clone(), sharing)
            } else {
                Change::Update(task.clone())
            };
            match tasks::apply(
                &profile,
                &map_state,
                &runtime.dispatcher(),
                change,
                &self.added,
                None,
            ) {
                Ok(record) => {
                    if compact {
                        self.watched = (!remove && record.task.status != "done")
                            .then(|| (record.task.uid.clone(), record.task.arrived_at));
                        let result = if remove {
                            "Deleted"
                        } else if record.task.status == "done" {
                            "Completed"
                        } else {
                            "Saved"
                        };
                        self.notice = Some((
                            format!("{result} / {}", record.task.title),
                            ui.input(|input| input.time) + 2.5,
                        ));
                        self.filter = if record.task.status == "done" {
                            TaskFilter::Completed
                        } else {
                            TaskFilter::Active
                        };
                        menu.write().close_panel(Panel::Tasks);
                        ui.ctx().request_repaint();
                    }
                    self.draft = None;
                    self.viewing = None;
                    self.error = None;
                }
                Err(error) => {
                    log::warn!("Task change rejected: {error}");
                    self.error = Some(error.into());
                }
            }
        }
    }
}

fn section(ui: &mut Ui, theme: UiTheme, icon: UiIcon, title: &'static str) {
    ComponentLayout::section_header(ui, theme, SectionHeader { icon, title });
}

fn object_name(info: &MapObjectInfo) -> String {
    let name = match &info.payload {
        MapObjectPayload::Pli(p) | MapObjectPayload::SelfMarker(p) => Some(p.callsign.as_str()),
        MapObjectPayload::Feature(f) => match f.geom.as_ref() {
            Some(Geom::Text(text)) => Some(text.value.as_str()),
            Some(Geom::PhosphorIcon(icon)) => Some(icon.label.as_str()),
            Some(Geom::Image(image)) => Some(image.title.as_str()),
            _ => None,
        },
    };
    if let Some(name) = name.filter(|s| !s.trim().is_empty()) {
        return name.to_owned();
    }
    match info.position() {
        Some((lat, lon)) => format!("Map object · {lat:.4}, {lon:.4}"),
        None => "Map object".into(),
    }
}

fn action(ui: &mut Ui, theme: UiTheme, label: &str, variant: ButtonVariant, icon: UiIcon) -> bool {
    ComponentButtons::action_button(
        ui,
        ActionButtonSpec {
            theme,
            label,
            id: ui.make_persistent_id(("task", label)),
            variant,
            content: ButtonContent::IconLeading(icon),
            size: ButtonSize::Compact,
            enabled: ui.is_enabled(),
        },
    )
}

fn option(
    ui: &mut Ui,
    theme: UiTheme,
    id: &str,
    label: &str,
    selected: bool,
    icon: UiIcon,
) -> bool {
    let clicked = ComponentSelect::option_row(ui, id, selected, label, |ui, rect| {
        ComponentIcons::paint(
            ui,
            rect.center(),
            if selected { UiIcon::Check } else { icon },
            theme.text,
            16.,
        );
    });
    if clicked {
        ui.close();
    }
    clicked
}

fn status_label(status: &str) -> &str {
    match status {
        "open" => "Open",
        "in_progress" => "In progress",
        "done" => "Done",
        "" => "Unset",
        other => other,
    }
}

fn task_status_label(task: &MapTask) -> &str {
    if task.arrived_at != 0 && matches!(task.status.as_str(), "" | "open" | "in_progress") {
        "Arrived"
    } else {
        status_label(&task.status)
    }
}

fn choice(ui: &mut Ui, theme: UiTheme, label: &str, value: &mut String, choices: &[(&str, &str)]) {
    ui.colored_label(theme.text_muted, label);
    let selected = choices
        .iter()
        .find(|(key, _)| key == value)
        .map_or(value.as_str(), |(_, text)| *text);
    let caption = fit_label(ui, selected, ui.available_width() - 36., 13.);
    ComponentSelect::combo(ui, theme, label, &caption, 220., |ui| {
        for &(key, text) in choices {
            if option(ui, theme, key, text, key == value, UiIcon::CaretRight) {
                *value = key.to_owned();
            }
        }
    });
}

fn task_travel_estimate(task: &MapTask, runtime: &UiRuntime) -> Option<(f64, u32, bool)> {
    if task.assignee_feature_uid.is_empty() {
        return None;
    }
    let map = runtime.map_state();
    let state = map.try_read()?;
    let objects = state.object_info.try_read()?;
    let object = objects.get(&task.assignee_feature_uid)?;
    let start = object.position()?;
    let destination = match task.location.as_ref()? {
        Location::Position(point) => (point.lat, point.lon),
        Location::FeatureUid(id) => objects.get(id)?.position()?,
    };
    if !valid_task_position(start.0, start.1) || !valid_task_position(destination.0, destination.1)
    {
        return None;
    }
    let measured_speed = match &object.payload {
        MapObjectPayload::Pli(pli) | MapObjectPayload::SelfMarker(pli) => pli.speed_mps,
        MapObjectPayload::Feature(_) => None,
    }
    .filter(|speed| speed.is_finite() && *speed > 0.1);
    let speed = measured_speed.or_else(|| {
        (task.planned_speed_mps.is_finite() && task.planned_speed_mps > 0.1)
            .then_some(task.planned_speed_mps)
    })?;
    let distance = distance_meters(start, destination);
    let minutes = (distance / speed / 60.).ceil().clamp(0., u32::MAX as f64) as u32;
    Some((distance, minutes, measured_speed.is_none()))
}

fn show_travel_estimate(ui: &mut Ui, theme: UiTheme, task: &mut MapTask, runtime: &UiRuntime) {
    if let Some((distance, minutes, assumed)) = task_travel_estimate(task, runtime) {
        ComponentDisplay::info_line(
            ui,
            theme,
            UiIcon::Clock,
            &format!(
                "{}, {}",
                if distance >= 1000. {
                    format!("{:.1} km", distance / 1000.)
                } else {
                    format!("{distance:.0} m")
                },
                duration_label(minutes)
            ),
        );
        if assumed {
            ui.colored_label(
                theme.text_muted,
                format!("Estimate at {:.0} km/h", task.planned_speed_mps * 3.6),
            );
        }
    } else if task.location.is_some() {
        ui.colored_label(theme.text_muted, "Travel estimate unavailable");
    }
    ui.collapsing(RichText::new("Estimate settings").color(theme.text), |ui| {
        ui.horizontal(|ui| {
            ui.label("Planned speed");
            let mut speed_kmh = task.planned_speed_mps * 3.6;
            if ui
                .add(
                    eframe::egui::DragValue::new(&mut speed_kmh)
                        .range(1.0..=1000.0)
                        .suffix(" km/h"),
                )
                .changed()
            {
                task.planned_speed_mps = speed_kmh / 3.6;
            }
        });
    });
}

fn distance_meters(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (lat1, lat2) = (a.0.to_radians(), b.0.to_radians());
    let dlat = lat2 - lat1;
    let dlon = (b.1 - a.1).to_radians();
    let h = ((dlat / 2.).sin().powi(2) + lat1.cos() * lat2.cos() * (dlon / 2.).sin().powi(2))
        .clamp(0., 1.);
    6_371_000. * 2. * h.sqrt().asin()
}

fn duration_label(minutes: u32) -> String {
    match (minutes / 60, minutes % 60) {
        (0, _) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, rest) => format!("{hours} h {rest} min"),
    }
}

fn travel_badge(meters: f64, speed_mps: Option<f64>) -> String {
    let distance = if meters >= 1000. {
        format!("{:.1} km", meters / 1000.)
    } else {
        format!("{meters:.0} m")
    };
    let minutes = speed_mps
        .filter(|speed| speed.is_finite() && *speed > 0.1)
        .map(|speed| (meters / speed / 60.).ceil().clamp(1., u32::MAX as f64) as u32);
    match minutes {
        Some(minutes) => format!("{distance}, {}", duration_label(minutes)),
        None => distance,
    }
}

fn place_travel_badge(
    start: Pos2,
    end: Pos2,
    size: eframe::egui::Vec2,
    viewport: Rect,
    occupied: &[Rect],
) -> Option<Rect> {
    [0.5, 0.35, 0.65, 0.2, 0.8]
        .into_iter()
        .map(|fraction| Rect::from_center_size(start + (end - start) * fraction, size))
        .find(|candidate| {
            viewport.contains_rect(*candidate)
                && !occupied.iter().any(|other| other.intersects(*candidate))
        })
}

fn clip_segment(a: Pos2, b: Pos2, rect: Rect) -> Option<(Pos2, Pos2)> {
    let d = b - a;
    let (mut low, mut high) = (0_f32, 1_f32);
    for (p, q) in [
        (-d.x, a.x - rect.left()),
        (d.x, rect.right() - a.x),
        (-d.y, a.y - rect.top()),
        (d.y, rect.bottom() - a.y),
    ] {
        if p.abs() < f32::EPSILON {
            if q < 0. {
                return None;
            }
        } else {
            let t = q / p;
            if p < 0. {
                low = low.max(t);
            } else {
                high = high.min(t);
            }
            if low > high {
                return None;
            }
        }
    }
    Some((a + d * low, a + d * high))
}

fn place_task_label(
    center: Pos2,
    size: eframe::egui::Vec2,
    viewport: Rect,
    occupied: &[Rect],
    scale: f32,
) -> Option<Rect> {
    let gap = 18. * scale + 3.;
    [
        Rect::from_min_size(center + vec2(gap, -size.y / 2.), size),
        Rect::from_min_size(center + vec2(-gap - size.x, -size.y / 2.), size),
        Rect::from_min_size(center + vec2(-size.x / 2., gap), size),
        Rect::from_min_size(center + vec2(-size.x / 2., -gap - size.y), size),
    ]
    .into_iter()
    .find(|candidate| {
        viewport.contains_rect(*candidate)
            && !occupied.iter().any(|other| other.intersects(*candidate))
    })
}

fn task_color(kind: &str) -> eframe::egui::Color32 {
    use eframe::egui::Color32;
    match kind {
        "Survey" => Color32::from_rgb(74, 160, 224),
        "Delivery" => Color32::from_rgb(75, 181, 133),
        "Inspection" => Color32::from_rgb(171, 130, 224),
        "Emergency" => Color32::from_rgb(231, 139, 67),
        _ => Color32::from_rgb(125, 163, 205),
    }
}

fn task_fields(
    ui: &mut Ui,
    theme: UiTheme,
    task: &mut MapTask,
    map: &felrax_core::map::MapStateHandle,
    self_uid: &str,
    compact: bool,
) {
    ComponentLayout::card(ui, theme, |ui| {
        if !compact {
            ui.colored_label(theme.text_muted, "Task type");
        }
        ui.horizontal_wrapped(|ui| {
            for kind in ["Survey", "Delivery", "Inspection", "Emergency"] {
                if ui.selectable_label(task.kind == kind, kind).clicked() {
                    let old = task.kind.clone();
                    if task.title.is_empty() || task.title == old {
                        task.title = kind.into();
                    }
                    task.kind = kind.into();
                }
            }
        });
        let mut details = |ui: &mut Ui| {
            ComponentInputs::text_field(
                ui,
                theme,
                TextInputSpec::text("task_title", "Task title"),
                &mut task.title,
            );
            choice(
                ui,
                theme,
                "Status",
                &mut task.status,
                &[
                    ("open", "Open"),
                    ("in_progress", "In progress"),
                    ("done", "Completed"),
                ],
            );
            let state = map.read();
            let objects = state.object_info.read();
            let selected = if !self_uid.is_empty() && task.assignee_feature_uid == self_uid {
                "Me".into()
            } else {
                objects
                    .get(&task.assignee_feature_uid)
                    .map(object_name)
                    .unwrap_or_else(|| {
                        if task.assignee_feature_uid.is_empty() {
                            "Unassigned".into()
                        } else {
                            "Object unavailable".into()
                        }
                    })
            };
            ComponentSelect::combo(ui, theme, "task_assignee", &selected, 230., |ui| {
                if option(
                    ui,
                    theme,
                    "none",
                    "Unassigned",
                    task.assignee_feature_uid.is_empty(),
                    UiIcon::Check,
                ) {
                    task.assignee_feature_uid.clear();
                    task.assignee.clear();
                }
                if !self_uid.is_empty()
                    && option(
                        ui,
                        theme,
                        "self",
                        "Me",
                        task.assignee_feature_uid == self_uid,
                        UiIcon::Crosshair,
                    )
                {
                    task.assignee_feature_uid = self_uid.to_owned();
                    task.assignee.clear();
                }
                let mut available = objects
                    .all()
                    .filter(|o| o.object_id != self_uid && o.position().is_some())
                    .collect::<Vec<_>>();
                available.sort_by_cached_key(|o| object_name(o));
                for object in available {
                    if option(
                        ui,
                        theme,
                        &object.object_id,
                        &object_name(object),
                        task.assignee_feature_uid == object.object_id,
                        UiIcon::MapPin,
                    ) {
                        task.assignee_feature_uid = object.object_id.clone();
                        task.assignee.clear();
                    }
                }
            });
        };
        if compact {
            ui.collapsing(RichText::new("Task details").color(theme.text), |ui| {
                details(ui)
            });
        } else {
            details(ui);
        }
    });
}

fn symbol_fields(ui: &mut Ui, theme: UiTheme, task: &mut MapTask) {
    section(ui, theme, UiIcon::MapPin, "Destination symbol");
    let symbol = TaskSymbol::for_task(task);
    let (preview, _) = ui.allocate_exact_size(vec2(40., 40.), Sense::hover());
    paint_task_symbol(ui, preview, symbol, task_color(&task.kind));
    if let Some(selected) = task_symbol_picker(ui, theme, "task_symbol", symbol) {
        choose_task_symbol(task, selected);
    }
    if TaskSymbol::chosen_in(task).is_some()
        && action(
            ui,
            theme,
            "Use default symbol",
            ButtonVariant::Ghost,
            UiIcon::ArrowLeft,
        )
    {
        task.destination_symbol.clear();
    }
}

fn choose_task_symbol(task: &mut MapTask, symbol: TaskSymbol) {
    task.destination_symbol = if symbol == TaskSymbol::for_kind(&task.kind) {
        String::new()
    } else {
        symbol.code()
    };
}

fn object_symbol(object: &MapObjectInfo) -> Option<TaskSymbol> {
    let MapObjectPayload::Feature(feature) = &object.payload else {
        return None;
    };
    match feature.geom.as_ref()? {
        Geom::Milgraphic(MilGraphic { sidc, .. }) | Geom::Milsymbol(MilSymbol { sidc, .. }) => {
            TaskSymbol::from_code(sidc)
        }
        _ => None,
    }
}

fn move_task(task: &mut MapTask, location: Option<Location>, objects: &MapObjectInfoStore) {
    let symbol_at = |location: Option<&Location>| match location? {
        Location::FeatureUid(uid) => object_symbol(objects.get(uid)?),
        Location::Position(_) => None,
    };
    let chosen = TaskSymbol::chosen_in(task);
    if chosen.is_none() || chosen == symbol_at(task.location.as_ref()) {
        task.destination_symbol = symbol_at(location.as_ref())
            .map(TaskSymbol::code)
            .unwrap_or_default();
    }
    task.location = location;
}

fn location_fields(
    ui: &mut Ui,
    theme: UiTheme,
    task: &mut MapTask,
    runtime: &UiRuntime,
    picking: &mut bool,
    menu: &UiStateHandle,
    compact: bool,
) {
    let map_state = runtime.map_state();
    let my_position = {
        let state = map_state.read();
        let gps = state.current_gps.read();
        gps.as_ref()
            .filter(|gps| valid_task_position(gps.latitude, gps.longitude))
            .map(|gps| (gps.latitude, gps.longitude))
    };
    if !compact {
        section(ui, theme, UiIcon::MapPin, "Location");
    }
    ComponentLayout::card(ui, theme, |ui| {
        match &task.location {
            Some(Location::Position(p)) => ComponentDisplay::info_line(
                ui,
                theme,
                UiIcon::MapPin,
                &format!("{:.6}, {:.6}", p.lat, p.lon),
            ),
            Some(Location::FeatureUid(id)) => {
                let label = map_state
                    .read()
                    .object_info
                    .read()
                    .get(id)
                    .filter(|o| o.position().is_some())
                    .map(object_name)
                    .unwrap_or_else(|| "Object unavailable".into());
                ComponentDisplay::info_line(ui, theme, UiIcon::Map, &label);
            }
            None => {}
        }
        ui.horizontal_wrapped(|ui| {
            if !compact
                && ui
                    .add_enabled_ui(my_position.is_some(), |ui| {
                        action(
                            ui,
                            theme,
                            "Use my current location",
                            ButtonVariant::Secondary,
                            UiIcon::Crosshair,
                        )
                    })
                    .inner
                && let Some((lat, lon)) = my_position
            {
                let location = Some(Location::Position(Point { lat, lon }));
                move_task(task, location, &map_state.read().object_info.read());
            }
            if action(
                ui,
                theme,
                "Pick on map",
                ButtonVariant::Secondary,
                UiIcon::MapPin,
            ) {
                *picking = true;
                menu.write().close_all();
            }
            if task.location.is_some()
                && action(ui, theme, "Clear", ButtonVariant::Ghost, UiIcon::Trash)
            {
                move_task(task, None, &map_state.read().object_info.read());
            }
        });
        if !compact && my_position.is_none() {
            ui.colored_label(theme.text_muted, "My location is unavailable");
        }
        let popup_height = (ui.ctx().content_rect().height() * 0.5).clamp(60., 230.);
        ComponentSelect::combo(ui, theme, "task_object", "Use object", popup_height, |ui| {
            let state = map_state.read();
            let objects = state.object_info.read();
            let mut available = objects
                .all()
                .filter(|o| o.position().is_some())
                .collect::<Vec<_>>();
            available.sort_by_cached_key(|o| object_name(o));
            if available.is_empty() {
                ui.colored_label(theme.text_muted, "No located objects");
            }
            for info in available {
                let selected =
                    matches!(&task.location,Some(Location::FeatureUid(id)) if id==&info.object_id);
                if option(
                    ui,
                    theme,
                    &info.object_id,
                    &object_name(info),
                    selected,
                    UiIcon::MapPin,
                ) {
                    let location = Some(Location::FeatureUid(info.object_id.clone()));
                    move_task(task, location, &objects);
                }
            }
        });
    });
}

fn valid_task_position(lat: f64, lon: f64) -> bool {
    (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon)
}

fn arrival_settings(ui: &mut Ui, theme: UiTheme, task: &mut MapTask, compact: bool) {
    use felrax_core::tasks::{DEFAULT_ARRIVAL_DWELL_SECONDS, DEFAULT_ARRIVAL_RADIUS_METERS};

    ui.collapsing(RichText::new("Arrival").color(theme.text), |ui| {
        ComponentLayout::card(ui, theme, |ui| {
            let mut radius = if task.arrival_radius_meters == 0 {
                DEFAULT_ARRIVAL_RADIUS_METERS
            } else {
                task.arrival_radius_meters
            };
            let mut dwell = if task.arrival_dwell_seconds == 0 {
                DEFAULT_ARRIVAL_DWELL_SECONDS
            } else {
                task.arrival_dwell_seconds
            };
            ui.horizontal(|ui| {
                ui.label("Radius (m)");
                if ui
                    .add(eframe::egui::DragValue::new(&mut radius).range(1..=10_000))
                    .changed()
                {
                    task.arrival_radius_meters = radius;
                }
            });
            ui.horizontal(|ui| {
                ui.label("Time inside (s)");
                if ui
                    .add(eframe::egui::DragValue::new(&mut dwell).range(1..=3_600))
                    .changed()
                {
                    task.arrival_dwell_seconds = dwell;
                }
            });
            if !compact {
                ui.checkbox(
                    &mut task.auto_complete_on_arrival,
                    "Complete automatically on arrival",
                );
            }
            ui.colored_label(theme.text_muted, "Arrival requires fresh position reports.");
        });
    });
}

fn details(ui: &mut Ui, theme: UiTheme, task: &mut MapTask) {
    ui.collapsing(RichText::new("More details").color(theme.text), |ui| {
        ComponentLayout::card(ui, theme, |ui| {
            ui.colored_label(theme.text_muted, "Description");
            ui.add(
                TextEdit::multiline(&mut task.description)
                    .desired_rows(3)
                    .desired_width(ui.available_width())
                    .background_color(theme.input)
                    .text_color(theme.text),
            );
            ui.horizontal(|ui| {
                ui.label("Task duration (min)");
                ui.add(
                    eframe::egui::DragValue::new(&mut task.estimated_duration_minutes)
                        .range(0..=10080)
                        .speed(1),
                );
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_overlay_keeps_last_frame_when_runtime_is_busy() {
        let ctx = eframe::egui::Context::default();
        let id = Id::unique("task_snapshot_test");
        let runtime = parking_lot::RwLock::new(TaskRenderSnapshot {
            tasks: vec![MapTask {
                uid: "task".into(),
                ..Default::default()
            }],
            ..Default::default()
        });
        let collect = || {
            runtime
                .try_read()
                .map(|snapshot| Arc::new(snapshot.clone()))
        };
        let first = resolve_task_snapshot(&ctx, id, collect()).unwrap();
        let _writer = runtime.write();
        for _ in 0..3 {
            let frame = resolve_task_snapshot(&ctx, id, collect()).unwrap();
            assert!(Arc::ptr_eq(&first, &frame));
            assert_eq!(frame.tasks[0].uid, "task");
        }
        let empty =
            resolve_task_snapshot(&ctx, id, Some(Arc::new(TaskRenderSnapshot::default()))).unwrap();
        assert!(empty.tasks.is_empty());
        assert!(
            resolve_task_snapshot(&ctx, id, None)
                .unwrap()
                .tasks
                .is_empty()
        );
    }

    #[test]
    fn task_labels_avoid_symbols_and_stay_in_view() {
        let viewport = Rect::from_min_size(pos2(0., 0.), vec2(300., 200.));
        let center = pos2(100., 100.);
        let occupied = [
            Rect::from_center_size(center, vec2(36., 36.)),
            Rect::from_min_max(pos2(120., 80.), pos2(220., 120.)),
        ];
        let label = place_task_label(center, vec2(70., 24.), viewport, &occupied, 1.0).unwrap();
        assert!(viewport.contains_rect(label));
        assert!(!occupied.iter().any(|other| other.intersects(label)));
        assert!(label.right() < center.x);
        assert!(place_task_label(center, vec2(500., 24.), viewport, &occupied, 1.0).is_none());
    }

    #[test]
    fn distance_and_clipping_handle_edges() {
        assert_eq!(distance_meters((0., 0.), (0., 0.)), 0.);
        assert!(distance_meters((0., 0.), (0., 1.)) > 111_000.);
        let viewport = Rect::from_min_size(pos2(0., 0.), vec2(100., 100.));
        let (a, b) = clip_segment(pos2(-100., 50.), pos2(200., 50.), viewport).unwrap();
        assert_eq!(a, pos2(0., 50.));
        assert_eq!(b, pos2(100., 50.));
        assert!(clip_segment(pos2(-10., 0.), pos2(-10., 100.), viewport).is_none());
    }

    #[test]
    fn travel_badges_show_distance_and_available_duration() {
        assert_eq!(travel_badge(820., Some(8.)), "820 m, 2 min");
        assert_eq!(travel_badge(4900., Some(17.)), "4.9 km, 5 min");
        assert_eq!(travel_badge(999., Some(0.)), "999 m");
        assert_eq!(travel_badge(1000., Some(f64::NAN)), "1.0 km");
        let viewport = Rect::from_min_size(pos2(0., 0.), vec2(200., 100.));
        let badge = place_travel_badge(
            pos2(10., 50.),
            pos2(190., 50.),
            vec2(40., 20.),
            viewport,
            &[],
        )
        .unwrap();
        assert_eq!(badge.center(), pos2(100., 50.));
    }

    #[test]
    fn symbol_follows_the_task_type_until_one_is_chosen() {
        let mut task = MapTask {
            kind: "Survey".into(),
            ..Default::default()
        };
        choose_task_symbol(&mut task, TaskSymbol::for_kind("Survey"));
        task.kind = "Emergency".into();
        assert_eq!(TaskSymbol::for_task(&task).label(), "Distress Call");

        let chosen = TaskSymbol::from_code("130325000013010000000000000000").unwrap();
        choose_task_symbol(&mut task, chosen);
        task.kind = "Delivery".into();
        assert_eq!(TaskSymbol::for_task(&task), chosen);
    }

    #[test]
    fn symbol_follows_the_object_the_task_is_moved_to() {
        use felrax_core::felrax_message::{Dot, Feature};

        const CHECKPOINT: &str = "130325000013030000000000000000";
        const ACTION_POINT: &str = "130325000013010000000000000000";
        const RELEASE_POINT: &str = "130325000032090000000000000000";
        let symbol = |sidc: &str| {
            Geom::Milsymbol(MilSymbol {
                sidc: sidc.into(),
                ..Default::default()
            })
        };
        let mut objects = MapObjectInfoStore::default();
        for (uid, geom) in [
            ("checkpoint", symbol(CHECKPOINT)),
            ("action", symbol(ACTION_POINT)),
            ("dot", Geom::Dot(Dot {})),
        ] {
            let feature = Feature {
                uid: uid.into(),
                pos: Some(Point { lat: 59., lon: 24. }),
                geom: Some(geom),
                ..Default::default()
            };
            objects.upsert(MapObjectInfo::feature(
                feature,
                1,
                String::new(),
                Vec::new(),
                false,
                0,
            ));
        }
        let at = |uid: &str| Some(Location::FeatureUid(uid.into()));
        let on_map = Some(Location::Position(Point { lat: 59., lon: 24. }));

        let mut task = MapTask {
            kind: "Survey".into(),
            ..Default::default()
        };
        for (location, expected) in [
            (at("checkpoint"), CHECKPOINT),
            (at("action"), ACTION_POINT),
            (at("dot"), ""),
            (at("checkpoint"), CHECKPOINT),
            (on_map.clone(), ""),
            (at("action"), ACTION_POINT),
            (None, ""),
        ] {
            move_task(&mut task, location.clone(), &objects);
            assert_eq!(task.location, location);
            let expected = TaskSymbol::from_code(expected);
            assert_eq!(TaskSymbol::chosen_in(&task), expected);
        }

        choose_task_symbol(&mut task, TaskSymbol::from_code(RELEASE_POINT).unwrap());
        for location in [at("checkpoint"), at("action"), on_map, None] {
            move_task(&mut task, location, &objects);
            assert_eq!(
                TaskSymbol::chosen_in(&task),
                TaskSymbol::from_code(RELEASE_POINT)
            );
        }
    }

    #[test]
    fn distance_remaining_changes_with_assignee_position() {
        let destination = (59.4, 24.7);
        let far = distance_meters((59.4, 24.68), destination);
        let near = distance_meters((59.4, 24.695), destination);
        assert!(far > near);
        assert!(travel_badge(far, None).ends_with("km"));
        assert!(travel_badge(near, None).ends_with("m"));
    }

    #[test]
    fn point_symbols_stand_on_their_destination() {
        use eframe::egui::{Color32, Context, RawInput};

        let context = Context::default();
        let mut output = context.run_ui(RawInput::default(), |ui| {
            let spot = ui.max_rect().center();
            for code in ["131300", "130100", "131003"] {
                let sidc = format!("1303250000{code}00000000000000");
                let symbol = TaskSymbol::from_code(&sidc).unwrap();
                let rect = paint_task_symbol_on_map(ui, spot, symbol, Color32::LIGHT_BLUE, 1.0);
                assert!((rect.center().x - spot.x).abs() < 1.5, "{code} {rect:?}");
                assert!((rect.bottom() - spot.y).abs() < 4., "{code} {rect:?}");
                assert!(
                    rect.height() > 25. && rect.height() < 60.,
                    "{code} {rect:?}"
                );
            }
        });
        assert_eq!(output.textures_delta.set.len(), 4);
        output.textures_delta.clear();
    }
}
