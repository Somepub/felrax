//! Editing of military graphics that are already on the map.

use crate::ui::app::FelraxUi;
use crate::ui::components::{ComponentIcons, UiIcon, UiTheme};
use crate::ui::widgets::{MenuToolbar, MilGraphicEditAction, MilGraphicEditPanel};
use eframe::egui::{
    Context, CursorIcon, Event, Key, LayerId, Modifiers, PointerButton, Pos2, Rect, Shape, Stroke,
    TouchId, TouchPhase, Ui, Vec2, emath::Rot2, pos2, vec2,
};
use felrax_core::{
    dispatcher::DispatcherHandle,
    felrax_message::{Feature, Point, feature::Geom},
    map::{
        DrawMode, FeatureInput, GraphicMode, InteractionInput, MapObjectPayload, MapSymbolSize,
        MarkerMode, MarkerSizes, MilGraphicRenderSource, lat_lon_to_web_mercator,
        milgraphic_resolution, web_mercator_to_lat_lon,
    },
    milgraphics::{
        Cp, EditableGraphic, GraphicSidc, MilGraphicOptions, VectorLabel, VectorTextAnchor,
        VectorTextBaseline,
    },
    ui_profile::compact_ui,
};
use galileo::MapView;
use galileo_types::cartesian::{CartesianPoint2d as _, Point2};

const BOX_PADDING: f32 = 14.0;
const BUTTON_GAP: f32 = 4.0;
const BUTTON_INSET: f32 = 8.0;
const SIDE_WIDGETS: f32 = 58.0;
const DRAG_THRESHOLD: f32 = 3.0;
const GRIP_RADIUS: f32 = 5.0;
const ICON_SIDE_POINTS: f32 = 50.0;
const LETTER_WIDTH: f32 = 0.65;
const LINE_HEIGHT: f32 = 1.2;
const WORLD_EDGE: f64 = 20_037_508.342_789_244;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Handle {
    Move,
    Rotate,
    Resize,
    Grip(usize),
    Insert(usize, Cp),
}

#[derive(Debug, Clone)]
struct Drag {
    handle: Handle,
    pressed: Pos2,
    from: Cp,
    start: EditableGraphic,
    moved: bool,
}

pub(crate) struct GraphicEditor {
    uid: String,
    sidc: String,
    current: EditableGraphic,
    history: Vec<EditableGraphic>,
    drag: Option<Drag>,
    selected: Option<usize>,
    hovered: Option<Handle>,
    claimed_touches: Vec<TouchId>,
    map_touches: Vec<TouchId>,
    source: Option<(EditableGraphic, MilGraphicRenderSource)>,
    icon_scale: f32,
    panel: Rect,
    shown: bool,
}

#[derive(Clone, Copy)]
struct Viewport<'a> {
    view: &'a MapView,
    rect: Rect,
}

impl Viewport<'_> {
    fn on_map(&self, pos: Pos2) -> Option<Cp> {
        let offset = pos - self.rect.min;
        let point = self
            .view
            .screen_to_map(Point2::new(f64::from(offset.x), f64::from(offset.y)))?;
        Some(Cp::new(point.x(), -point.y()))
    }

    fn on_screen(&self, at: Cp) -> Option<Pos2> {
        let point = self.view.map_to_screen(Point2::new(at.x, -at.y))?;
        Some(self.rect.min + vec2(point.x() as f32, point.y() as f32))
    }

    fn map_units(&self, points: f32) -> f64 {
        let center = self.rect.center();
        self.on_map(center)
            .zip(self.on_map(center + vec2(points, 0.0)))
            .map_or(0.0, |(from, to)| from.dist(&to))
    }

    fn resolution(&self) -> f64 {
        milgraphic_resolution(self.view)
    }
}

pub(crate) fn editable_graphic(feature: &Feature) -> Option<EditableGraphic> {
    let Some(Geom::Milgraphic(graphic)) = &feature.geom else {
        return None;
    };
    let points: Vec<_> = graphic
        .control_points
        .iter()
        .map(|point| {
            let projected = lat_lon_to_web_mercator(point.lat, point.lon);
            Cp::new(projected.x(), -projected.y())
        })
        .collect();
    EditableGraphic::new(
        GraphicSidc::from_code(&graphic.sidc)?,
        &points,
        graphic.drawing_resolution,
        graphic.width,
    )
}

fn with_graphic(mut feature: Feature, edited: &EditableGraphic) -> Option<Feature> {
    let Some(Geom::Milgraphic(graphic)) = &mut feature.geom else {
        return None;
    };
    graphic.control_points = edited
        .control_points()
        .iter()
        .map(|point| {
            let (lat, lon) = web_mercator_to_lat_lon(Point2::new(point.x, -point.y));
            Point { lat, lon }
        })
        .collect();
    graphic.drawing_resolution = edited.drawing_resolution();
    graphic.width = edited.width();
    feature.pos = graphic.control_points.first().cloned();
    Some(feature)
}

fn label_corners(label: &VectorLabel) -> [Vec2; 4] {
    let size = MapSymbolSize::FeatureMilGraphicLabel.points() * label.size_ratio as f32;
    let letters = label.text.lines().map(|line| line.chars().count()).max();
    let width = letters.unwrap_or(0) as f32 * size * LETTER_WIDTH;
    let height = label.text.lines().count() as f32 * size * LINE_HEIGHT;
    let left = match label.anchor {
        VectorTextAnchor::Start => 0.0,
        VectorTextAnchor::Middle => -width / 2.0,
        VectorTextAnchor::End => -width,
    };
    let top = match label.baseline {
        VectorTextBaseline::Central | VectorTextBaseline::Middle => -height / 2.0,
        VectorTextBaseline::Hanging | VectorTextBaseline::TextBeforeEdge => 0.0,
        _ => -height,
    };
    let turn = Rot2::from_angle(label.rotation);
    let offset = vec2(label.offset.0, label.offset.1);
    [(0.0, 0.0), (width, 0.0), (width, height), (0.0, height)]
        .map(|(x, y)| offset + turn * vec2(left + x, top + y))
}

fn button_radius() -> f32 {
    if compact_ui() { 20.0 } else { 14.0 }
}

impl GraphicEditor {
    pub(crate) fn open(feature: &Feature, sizes: MarkerSizes) -> Option<Self> {
        let Some(Geom::Milgraphic(graphic)) = &feature.geom else {
            return None;
        };
        Some(Self {
            uid: feature.uid.clone(),
            sidc: graphic.sidc.clone(),
            current: editable_graphic(feature)?,
            history: Vec::new(),
            drag: None,
            selected: None,
            hovered: None,
            claimed_touches: Vec::new(),
            map_touches: Vec::new(),
            source: None,
            icon_scale: sizes.scale(sizes.tactical),
            panel: Rect::NOTHING,
            shown: true,
        })
    }

    fn is_changed(&self) -> bool {
        !self.history.is_empty()
    }

    fn bounds(&mut self, viewport: Viewport<'_>) -> Option<Rect> {
        if self.current.is_icon() {
            let at = *self.current.control_points().first()?;
            let side = MapSymbolSize::render_points_at_points(ICON_SIDE_POINTS) * self.icon_scale;
            let icon = Rect::from_center_size(viewport.on_screen(at)?, Vec2::splat(side));
            return Some(icon.expand(BOX_PADDING));
        }
        let resolution = viewport.resolution();
        if self
            .source
            .as_ref()
            .is_none_or(|(drawn, _)| *drawn != self.current)
        {
            let source = self.drawn(&self.current, resolution)?;
            self.source = Some((self.current.clone(), source));
        }
        let (_, source) = self.source.as_ref()?;
        source.set_resolution(resolution);
        let mut bounds = Rect::NOTHING;
        let drawn = source.drawn();
        for corner in drawn.corners() {
            bounds.extend_with(viewport.on_screen(Cp::new(corner.x(), -corner.y()))?);
        }
        for label in &drawn.graphic.labels {
            let at = viewport.on_screen(Cp::new(label.position.0, label.position.1))?;
            for corner in label_corners(label) {
                bounds.extend_with(at + corner);
            }
        }
        bounds.is_finite().then(|| bounds.expand(BOX_PADDING))
    }

    fn drawn(&self, graphic: &EditableGraphic, resolution: f64) -> Option<MilGraphicRenderSource> {
        MilGraphicRenderSource::new(
            self.sidc.clone(),
            graphic.control_points(),
            MilGraphicOptions {
                drawing_resolution: Some(graphic.drawing_resolution()),
                width: Some(graphic.width()),
                ..Default::default()
            },
            resolution,
        )
    }

    fn buttons(&self, bounds: Rect, map_rect: Rect) -> Vec<(Handle, UiIcon, Pos2)> {
        if !bounds.intersects(map_rect) {
            return Vec::new();
        }
        let radius = button_radius();
        let mut area = map_rect;
        if self.panel.is_finite() {
            area.min.y = area.min.y.max(self.panel.bottom());
        }
        let area = area.shrink2(vec2(SIDE_WIDGETS, BUTTON_INSET) + Vec2::splat(radius));
        if area.width() <= 0.0 || area.height() <= 0.0 {
            return Vec::new();
        }
        let corners = bounds.expand(BUTTON_GAP + radius);
        let apart = radius * 2.0 + BUTTON_GAP;
        let pinned = |low: f32, high: f32, first: f32, last: f32| {
            let low = low.clamp(first, (last - apart).max(first));
            (low, high.clamp((low + apart).min(last), last))
        };
        let (left, right) = pinned(corners.left(), corners.right(), area.left(), area.right());
        let (top, bottom) = pinned(corners.top(), corners.bottom(), area.top(), area.bottom());
        let mut buttons = vec![(Handle::Move, UiIcon::Move, pos2(left, top))];
        if self.current.can_rotate() {
            buttons.push((Handle::Rotate, UiIcon::Rotate, pos2(right, top)));
        }
        if self.current.can_resize() {
            buttons.push((Handle::Resize, UiIcon::Resize, pos2(right, bottom)));
        }
        buttons
    }

    fn handle_at(&mut self, pos: Pos2, touch: bool, viewport: Viewport<'_>) -> Option<Handle> {
        if let Some(bounds) = self.bounds(viewport) {
            let button = self
                .buttons(bounds, viewport.rect)
                .into_iter()
                .find(|(_, _, center)| center.distance(pos) <= button_radius());
            if let Some((handle, _, _)) = button {
                return Some(handle);
            }
        }
        let (grip_reach, line_reach) = if touch { (22.0, 16.0) } else { (10.0, 8.0) };
        let grip = self
            .current
            .grips()
            .iter()
            .enumerate()
            .filter(|(_, grip)| !grip.is_fixed())
            .filter_map(|(index, grip)| Some((index, viewport.on_screen(grip.at)?.distance(pos))))
            .filter(|(_, distance)| *distance <= grip_reach)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((index, _)) = grip {
            return Some(Handle::Grip(index));
        }
        let at = viewport.on_map(pos)?;
        let reach = viewport.map_units(line_reach);
        if let Some((index, at)) = self.current.insertion_at(at, reach, viewport.resolution()) {
            return Some(Handle::Insert(index, at));
        }
        (self.current.stretches_from_its_lines() && self.is_on_line(at, reach))
            .then_some(Handle::Resize)
    }

    fn is_on_line(&self, at: Cp, reach: f64) -> bool {
        let Some((_, source)) = &self.source else {
            return false;
        };
        let near = |from: Cp, to: Cp| {
            let (dx, dy) = (to.x - from.x, to.y - from.y);
            let length = dx * dx + dy * dy;
            let along = ((at.x - from.x) * dx + (at.y - from.y) * dy) / length;
            let along = if length > 0.0 {
                along.clamp(0.0, 1.0)
            } else {
                0.0
            };
            from.lerp(&to, along).dist(&at) <= reach
        };
        source.drawn().graphic.paths.iter().any(|path| {
            path.contours.iter().any(|contour| {
                let points = &contour.points;
                let ends = points.windows(2).map(|pair| (pair[0], pair[1]));
                let closing = points
                    .last()
                    .zip(points.first())
                    .filter(|_| contour.closed)
                    .map(|(last, first)| (*last, *first));
                ends.chain(closing)
                    .any(|(from, to)| near(Cp::new(from.0, from.1), Cp::new(to.0, to.1)))
            })
        })
    }

    fn begin(&mut self, pos: Pos2, touch: bool, viewport: Viewport<'_>) -> bool {
        let Some((handle, from)) = self
            .handle_at(pos, touch, viewport)
            .zip(viewport.on_map(pos))
        else {
            return false;
        };
        self.hovered = None;
        self.drag = Some(Drag {
            handle,
            pressed: pos,
            from,
            start: self.current.clone(),
            moved: false,
        });
        true
    }

    fn drag_to(&mut self, pos: Pos2, viewport: Viewport<'_>) {
        let Some(mut drag) = self.drag.take() else {
            return;
        };
        drag.moved |= drag.pressed.distance(pos) >= DRAG_THRESHOLD;
        if drag.moved
            && let Some(to) = viewport.on_map(pos)
        {
            let (start, from) = (&drag.start, drag.from);
            let resolution = viewport.resolution();
            let next = match drag.handle {
                Handle::Move => start.translated(from, to),
                Handle::Rotate => start.rotated(from, to),
                Handle::Resize => start.resized(from, to),
                Handle::Grip(grip) => start.with_grip_moved(grip, from, to, resolution),
                Handle::Insert(index, at) => start
                    .with_point_inserted(index, at)
                    .with_grip_moved(index, from, to, resolution),
            };
            self.show(next, resolution);
        }
        self.drag = Some(drag);
    }

    fn show(&mut self, next: EditableGraphic, resolution: f64) -> bool {
        let on_map = next
            .control_points()
            .iter()
            .all(|point| point.x.abs() <= WORLD_EDGE && point.y.abs() <= WORLD_EDGE);
        if !on_map || next == self.current {
            return false;
        }
        if !next.is_icon() && self.drawn(&next, resolution).is_none() {
            return false;
        }
        self.current = next;
        self.shown = false;
        true
    }

    fn finish_drag(&mut self) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        if self.current != drag.start {
            self.history.push(drag.start);
            self.selected = match drag.handle {
                Handle::Grip(grip) => Some(grip),
                Handle::Insert(index, _) => Some(index),
                _ => self.selected,
            };
        } else if !drag.moved
            && let Handle::Grip(grip) = drag.handle
        {
            self.selected = (self.selected != Some(grip)).then_some(grip);
        }
    }

    fn revert_drag(&mut self) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        self.shown &= self.current == drag.start;
        self.current = drag.start;
        true
    }

    fn undo(&mut self) {
        if self.revert_drag() {
            return;
        }
        if let Some(previous) = self.history.pop() {
            self.current = previous;
            self.selected = None;
            self.shown = false;
        }
    }

    fn can_remove(&self) -> bool {
        self.selected
            .is_some_and(|grip| self.current.can_remove(grip))
    }

    fn remove_point(&mut self, grip: usize, resolution: f64) {
        if self.drag.is_some() || !self.current.can_remove(grip) {
            return;
        }
        let before = self.current.clone();
        if self.show(before.with_point_removed(grip), resolution) {
            self.history.push(before);
            self.selected = None;
        }
    }

    fn take_input(&mut self, ctx: &Context, layer: LayerId, viewport: Viewport<'_>) {
        let over_map = |pos| {
            viewport.rect.contains(pos) && ctx.layer_id_at(pos).is_none_or(|on_top| on_top == layer)
        };
        let events = ctx.input_mut(|input| std::mem::take(&mut input.events));
        let touched = events.iter().any(|event| {
            matches!(
                event,
                Event::Touch {
                    phase: TouchPhase::Start,
                    ..
                }
            )
        });
        let mut left = Vec::with_capacity(events.len());
        for event in events {
            let taken = match &event {
                Event::Touch { id, phase, pos, .. } => match phase {
                    TouchPhase::Start => {
                        let claimed = self.drag.is_some()
                            || (self.map_touches.is_empty()
                                && over_map(*pos)
                                && self.handle_at(*pos, true, viewport).is_some());
                        if claimed {
                            self.claimed_touches.push(*id);
                        } else {
                            self.map_touches.push(*id);
                        }
                        claimed
                    }
                    TouchPhase::Move => self.claimed_touches.contains(id),
                    TouchPhase::End | TouchPhase::Cancel => {
                        if *phase == TouchPhase::Cancel {
                            self.finish_drag();
                        }
                        let claimed = self.claimed_touches.contains(id);
                        self.claimed_touches.retain(|claimed| claimed != id);
                        self.map_touches.retain(|free| free != id);
                        claimed
                    }
                },
                Event::PointerMoved(pos) => {
                    self.drag_to(*pos, viewport);
                    if self.drag.is_none() {
                        self.hovered = over_map(*pos)
                            .then(|| self.handle_at(*pos, false, viewport))
                            .flatten();
                    }
                    self.drag.is_some()
                }
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers,
                } => {
                    let taken = self.drag.is_none()
                        && over_map(*pos)
                        && self.begin(*pos, touched, viewport);
                    if taken
                        && modifiers.alt
                        && let Some(Handle::Grip(grip)) = self.drag.as_ref().map(|drag| drag.handle)
                    {
                        self.revert_drag();
                        self.remove_point(grip, viewport.resolution());
                    }
                    if !taken && over_map(*pos) {
                        self.selected = None;
                    }
                    taken
                }
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: false,
                    ..
                } => {
                    let dragging = self.drag.is_some();
                    self.drag_to(*pos, viewport);
                    self.finish_drag();
                    dragging
                }
                Event::PointerButton { .. } | Event::MouseWheel { .. } => self.drag.is_some(),
                Event::PointerGone => {
                    self.hovered = None;
                    false
                }
                Event::WindowFocused(false) => {
                    self.finish_drag();
                    self.claimed_touches.clear();
                    self.map_touches.clear();
                    false
                }
                _ => false,
            };
            if !taken {
                left.push(event);
            }
        }
        ctx.input_mut(|input| input.events = left);
        self.set_cursor(ctx);
    }

    fn take_keys(&mut self, ctx: &Context, resolution: f64) -> bool {
        if ctx.egui_wants_keyboard_input() {
            return false;
        }
        let pressed = |modifiers, key| ctx.input_mut(|input| input.consume_key(modifiers, key));
        if pressed(Modifiers::COMMAND, Key::Z) {
            self.undo();
        }
        if (pressed(Modifiers::NONE, Key::Delete) || pressed(Modifiers::NONE, Key::Backspace))
            && let Some(grip) = self.selected
        {
            self.remove_point(grip, resolution);
        }
        pressed(Modifiers::NONE, Key::Escape) && !self.revert_drag() && !self.is_changed()
    }

    fn set_cursor(&self, ctx: &Context) {
        let held = self.drag.as_ref().map(|drag| drag.handle);
        let icon = match (held, self.hovered) {
            (Some(_), _) => CursorIcon::Grabbing,
            (None, Some(Handle::Insert(..))) => CursorIcon::Crosshair,
            (None, Some(_)) => CursorIcon::Grab,
            (None, None) => return,
        };
        ctx.set_cursor_icon(icon);
    }

    fn prompt(&self) -> &'static str {
        if self.current.is_icon() {
            "Drag the symbol to move it"
        } else if self.can_remove() {
            "Remove takes away the chosen point"
        } else if self.current.takes_new_points() {
            "Drag a point to move it, or a line to add a point"
        } else {
            "Drag a point to change the shape"
        }
    }

    fn paint(&mut self, ui: &mut Ui, viewport: Viewport<'_>) {
        let theme = UiTheme::tactical_dark();
        let Some(bounds) = self.bounds(viewport) else {
            return;
        };
        let buttons = self.buttons(bounds, viewport.rect);
        let clip = ui.clip_rect();
        ui.set_clip_rect(clip.intersect(viewport.rect));
        let outline = [
            bounds.left_top(),
            bounds.right_top(),
            bounds.right_bottom(),
            bounds.left_bottom(),
            bounds.left_top(),
        ];
        if bounds.width().max(bounds.height()) < viewport.rect.width().max(1.0) * 8.0 {
            ui.painter().extend(Shape::dashed_line(
                &outline,
                Stroke::new(1.0, theme.map.selection),
                4.0,
                4.0,
            ));
        }
        for (index, grip) in self.current.grips().into_iter().enumerate() {
            let Some(center) = viewport.on_screen(grip.at) else {
                continue;
            };
            let chosen = self.selected == Some(index)
                || self.hovered == Some(Handle::Grip(index))
                || matches!(&self.drag, Some(drag) if drag.handle == Handle::Grip(index));
            let fill = match (grip.is_fixed(), chosen) {
                (true, _) => theme.text_muted,
                (false, true) => theme.text,
                (false, false) => theme.map.selection,
            };
            let radius = GRIP_RADIUS + if chosen { 2.0 } else { 0.0 };
            ui.painter()
                .circle(center, radius, fill, Stroke::new(2.0, theme.bg));
        }
        if let Some(Handle::Insert(_, at)) = self.hovered
            && self.drag.is_none()
            && let Some(center) = viewport.on_screen(at)
        {
            ui.painter().circle(
                center,
                GRIP_RADIUS,
                theme.map.selection.gamma_multiply(0.6),
                Stroke::new(1.0, theme.bg),
            );
        }
        for (handle, icon, center) in buttons {
            let active = self.hovered == Some(handle)
                || matches!(&self.drag, Some(drag) if drag.handle == handle);
            let (fill, color) = if active {
                (theme.primary, theme.primary_text)
            } else {
                (theme.card, theme.text)
            };
            let radius = button_radius();
            ui.painter()
                .circle(center, radius, fill, Stroke::new(1.0, theme.border_active));
            ComponentIcons::paint(ui, center, icon, color, radius * 1.15);
        }
        ui.set_clip_rect(clip);
    }
}

impl FelraxUi {
    pub(crate) fn start_graphic_editor(
        &mut self,
        feature: &Feature,
        dispatcher: &DispatcherHandle,
    ) -> bool {
        self.finish_graphic_editor(dispatcher);
        let Some(editor) = GraphicEditor::open(feature, self.marker_sizes) else {
            return false;
        };
        self.graphic_editor = Some(editor);
        self.pending_feature_move = None;
        self.object_info.close();
        self.set_object_editing(true);
        true
    }

    pub(crate) fn finish_graphic_editor(&mut self, dispatcher: &DispatcherHandle) {
        let Some(mut editor) = self.graphic_editor.take() else {
            return;
        };
        self.set_object_editing(false);
        editor.finish_drag();
        if !editor.is_changed() {
            return;
        }
        let edited = self
            .stored_feature(&editor.uid)
            .and_then(|feature| with_graphic(feature, &editor.current));
        if let Some(feature) = edited {
            dispatcher.dispatch_feature(FeatureInput::Update { feature });
        }
    }

    fn cancel_graphic_editor(&mut self, dispatcher: &DispatcherHandle) {
        let Some(editor) = self.graphic_editor.take() else {
            return;
        };
        self.set_object_editing(false);
        if let Some(feature) = self.stored_feature(&editor.uid) {
            dispatcher.dispatch_interaction(InteractionInput::PreviewFeature {
                feature: Box::new(feature),
            });
        }
    }

    fn set_object_editing(&self, active: bool) {
        self.runtime.map_state().read().set_object_editing(active);
    }

    fn stored_feature(&self, uid: &str) -> Option<Feature> {
        match &self.selection_ui.object_info.read().get(uid)?.payload {
            MapObjectPayload::Feature(feature) => Some(feature.clone()),
            _ => None,
        }
    }

    fn another_map_tool_is_active(&self) -> bool {
        let state = self.runtime.map_state();
        let Some(state) = state.try_read() else {
            return false;
        };
        let placing = state
            .graphic_meta
            .try_read()
            .is_some_and(|meta| meta.mode != GraphicMode::None);
        let drawing = state
            .draw_meta
            .try_read()
            .is_some_and(|meta| meta.mode != DrawMode::None);
        let marking = state
            .marker_meta
            .try_read()
            .is_some_and(|meta| meta.mode != MarkerMode::None);
        placing || drawing || marking || state.is_manual_location_mode()
    }

    pub(crate) fn handle_graphic_editor_input(&mut self, ui: &Ui) {
        let dispatcher = self.runtime.dispatcher();
        let Some(uid) = self.graphic_editor.as_ref().map(|editor| &editor.uid) else {
            return;
        };
        let is_gone = self
            .selection_ui
            .object_info
            .try_read()
            .is_some_and(|objects| objects.get(uid).is_none());
        let is_hidden = self
            .runtime
            .map_state()
            .try_read()
            .and_then(|state| {
                let hidden = state.hidden_feature_uids.try_read()?;
                Some(hidden.contains(uid))
            })
            .unwrap_or(false);
        if is_gone || is_hidden {
            self.graphic_editor = None;
            self.set_object_editing(false);
            return;
        }
        if self.another_map_tool_is_active()
            || self.pending_feature_move.is_some()
            || self.tasks.picking_location()
        {
            self.finish_graphic_editor(&dispatcher);
            return;
        }
        let Some(view) = self.map_state.last_rendered_view().cloned() else {
            return;
        };
        let viewport = Viewport {
            view: &view,
            rect: self.map_rect,
        };
        let Some(editor) = &mut self.graphic_editor else {
            return;
        };
        editor.take_input(ui.ctx(), ui.layer_id(), viewport);
        if editor.take_keys(ui.ctx(), viewport.resolution()) {
            self.cancel_graphic_editor(&dispatcher);
            return;
        }
        self.preview_graphic_edit(&dispatcher);
    }

    fn preview_graphic_edit(&mut self, dispatcher: &DispatcherHandle) {
        let Some(editor) = self.graphic_editor.as_ref().filter(|editor| !editor.shown) else {
            return;
        };
        let edited = self
            .stored_feature(&editor.uid)
            .and_then(|feature| with_graphic(feature, &editor.current));
        if let Some(feature) = edited {
            dispatcher.dispatch_interaction(InteractionInput::PreviewFeature {
                feature: Box::new(feature),
            });
        }
        if let Some(editor) = &mut self.graphic_editor {
            editor.shown = true;
        }
    }

    pub(crate) fn paint_graphic_editor(&mut self, ui: &mut Ui) {
        if let Some(view) = self.map_state.last_rendered_view()
            && let Some(editor) = &mut self.graphic_editor
        {
            editor.paint(
                ui,
                Viewport {
                    view,
                    rect: self.map_rect,
                },
            );
        }
    }

    pub(crate) fn show_graphic_editor_panel(
        &mut self,
        ui: &mut Ui,
        dispatcher: &DispatcherHandle,
    ) -> bool {
        let Some(editor) = &mut self.graphic_editor else {
            return false;
        };
        let (action, panel) = MilGraphicEditPanel::show(
            ui,
            editor.current.name(),
            editor.prompt(),
            editor.is_changed(),
            editor.can_remove(),
            MenuToolbar::map_rect(ui.ctx()),
        );
        editor.panel = panel;
        match action {
            None => {}
            Some(MilGraphicEditAction::Done) => self.finish_graphic_editor(dispatcher),
            Some(MilGraphicEditAction::Cancel) => self.cancel_graphic_editor(dispatcher),
            Some(MilGraphicEditAction::Undo) => editor.undo(),
            Some(MilGraphicEditAction::RemovePoint) => {
                let resolution = self
                    .map_state
                    .last_rendered_view()
                    .map_or(1.0, milgraphic_resolution);
                if let Some(grip) = editor.selected {
                    editor.remove_point(grip, resolution);
                }
            }
        }
        self.preview_graphic_edit(dispatcher);
        true
    }
}

#[cfg(test)]
mod tests {
    use crate::ui::map_interaction::graphic_editor::{
        GraphicEditor, Handle, Viewport, editable_graphic, with_graphic,
    };
    use eframe::egui::{
        CentralPanel, Context, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect,
        TouchDeviceId, TouchId, TouchPhase, pos2, vec2,
    };
    use felrax_core::{
        felrax_message::{Feature, MilGraphic, Point, feature::Geom},
        map::{MarkerSizes, lat_lon_to_web_mercator, web_mercator_to_lat_lon},
        milgraphics::Cp,
    };
    use galileo::MapView;
    use galileo_types::cartesian::{CartesianPoint2d as _, Point2, Size};

    const SCREEN: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1000.0, 700.0));
    const RESOLUTION: f64 = 20.0;

    struct Stage {
        ctx: Context,
        view: MapView,
        editor: GraphicEditor,
        original: Feature,
        left: Vec<Event>,
    }

    fn center() -> Point2 {
        lat_lon_to_web_mercator(58.4, 25.5)
    }

    fn feature(sidc: &str, screen: &[(f64, f64)]) -> Feature {
        let control_points: Vec<_> = screen
            .iter()
            .map(|(x, y)| {
                let (lat, lon) = web_mercator_to_lat_lon(Point2::new(
                    center().x() + (x - 500.0) * RESOLUTION,
                    center().y() - (y - 350.0) * RESOLUTION,
                ));
                Point { lat, lon }
            })
            .collect();
        Feature {
            uid: "graphic".into(),
            pos: control_points.first().cloned(),
            geom: Some(Geom::Milgraphic(MilGraphic {
                sidc: sidc.into(),
                control_points,
                drawing_resolution: RESOLUTION,
                ..Default::default()
            })),
            ..Default::default()
        }
    }

    impl Stage {
        fn new(sidc: &str, screen: &[(f64, f64)]) -> Self {
            let original = feature(sidc, screen);
            let view =
                MapView::new_projected(&center(), RESOLUTION).with_size(Size::new(1000.0, 700.0));
            let mut stage = Self {
                ctx: Context::default(),
                view,
                editor: GraphicEditor::open(&original, MarkerSizes::default()).unwrap(),
                original,
                left: Vec::new(),
            };
            stage.frame(vec![]);
            stage.frame(vec![]);
            stage
        }

        fn frame(&mut self, events: Vec<Event>) -> bool {
            let input = RawInput {
                screen_rect: Some(SCREEN),
                events,
                ..Default::default()
            };
            let mut close = false;
            let mut output = self.ctx.run_ui(input, |ui| {
                CentralPanel::no_frame().show(ui, |ui| {
                    let viewport = Viewport {
                        view: &self.view,
                        rect: SCREEN,
                    };
                    self.editor.take_input(ui.ctx(), ui.layer_id(), viewport);
                    close |= self.editor.take_keys(ui.ctx(), RESOLUTION);
                    self.left = ui.input(|input| input.events.clone());
                    self.editor.paint(ui, viewport);
                });
            });
            output.textures_delta.clear();
            close
        }

        fn press(&mut self, at: Pos2, modifiers: Modifiers) {
            self.frame(vec![Event::PointerMoved(at), button(at, true, modifiers)]);
        }

        fn drag(&mut self, from: Pos2, to: Pos2) {
            self.press(from, Modifiers::NONE);
            self.frame(vec![Event::PointerMoved(from.lerp(to, 0.5))]);
            self.frame(vec![
                Event::PointerMoved(to),
                button(to, false, Modifiers::NONE),
            ]);
        }

        fn key(&mut self, key: Key, modifiers: Modifiers) -> bool {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }])
        }

        fn viewport(&self) -> Viewport<'_> {
            Viewport {
                view: &self.view,
                rect: SCREEN,
            }
        }

        fn points(&self) -> Vec<Pos2> {
            let points = self.editor.current.control_points();
            points
                .into_iter()
                .map(|at: Cp| self.viewport().on_screen(at).unwrap())
                .collect()
        }

        fn button(&mut self, handle: Handle) -> Option<Pos2> {
            let view = self.view.clone();
            let bounds = self.editor.bounds(Viewport {
                view: &view,
                rect: SCREEN,
            })?;
            let buttons = self.editor.buttons(bounds, SCREEN);
            let found = buttons.into_iter().find(|button| button.0 == handle)?;
            Some(found.2)
        }

        fn pressed_through(&self) -> bool {
            self.left
                .iter()
                .any(|event| matches!(event, Event::PointerButton { .. } | Event::Touch { .. }))
        }
    }

    fn button(pos: Pos2, pressed: bool, modifiers: Modifiers) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers,
        }
    }

    fn touch(id: u64, phase: TouchPhase, pos: Pos2) -> Event {
        Event::Touch {
            device_id: TouchDeviceId(0),
            id: TouchId(id),
            phase,
            pos,
            force: None,
        }
    }

    fn close(a: Pos2, b: Pos2) -> bool {
        a.distance(b) < 1.0
    }

    const LINE: &str = "TG:PhaseLine";
    const AREA: &str = "TG:AssemblyArea";
    const BEND: [(f64, f64); 3] = [(300.0, 300.0), (500.0, 400.0), (700.0, 300.0)];

    #[test]
    fn a_point_is_dragged_and_brought_back() {
        let mut stage = Stage::new(LINE, &BEND);
        let before = stage.points();
        stage.drag(pos2(502.0, 401.0), pos2(552.0, 451.0));
        assert!(!stage.pressed_through());
        let after = stage.points();
        assert!(close(after[1], pos2(550.0, 450.0)));
        assert!(close(after[0], before[0]) && close(after[2], before[2]));
        assert!(!stage.editor.shown);

        assert!(!stage.key(Key::Z, Modifiers::COMMAND));
        assert!(
            stage
                .points()
                .iter()
                .zip(&before)
                .all(|(a, b)| close(*a, *b))
        );
        assert!(!stage.editor.is_changed());
        stage.key(Key::Z, Modifiers::COMMAND);
        assert!(!stage.editor.is_changed());
    }

    #[test]
    fn a_line_gains_a_point_where_it_is_pulled() {
        for (sidc, count) in [(LINE, 3), (AREA, 3)] {
            let mut stage = Stage::new(sidc, &BEND);
            stage.drag(pos2(400.0, 350.0), pos2(400.0, 250.0));
            let points = stage.points();
            assert_eq!(points.len(), count + 1, "{sidc}");
            assert!(close(points[1], pos2(400.0, 250.0)), "{sidc}");
            assert_eq!(stage.editor.selected, Some(1));

            assert!(stage.editor.can_remove());
            stage.key(Key::Delete, Modifiers::NONE);
            assert_eq!(stage.points().len(), count, "{sidc}");
            assert_eq!(stage.editor.history.len(), 2);
        }
    }

    #[test]
    fn alt_click_takes_a_point_away() {
        let mut stage = Stage::new(LINE, &BEND);
        let at = pos2(500.0, 400.0);
        stage.press(at, Modifiers::ALT);
        stage.frame(vec![button(at, false, Modifiers::ALT)]);
        assert_eq!(stage.points().len(), 2);
        stage.press(stage.points()[0], Modifiers::ALT);
        assert_eq!(stage.points().len(), 2);
    }

    #[test]
    fn a_click_on_a_line_adds_nothing() {
        let mut stage = Stage::new(LINE, &BEND);
        let at = pos2(400.0, 350.0);
        stage.press(at, Modifiers::NONE);
        stage.frame(vec![button(at, false, Modifiers::NONE)]);
        assert_eq!(stage.points().len(), 3);
        assert!(!stage.editor.is_changed());
    }

    #[test]
    fn the_buttons_move_turn_and_resize_the_whole_graphic() {
        let mut stage = Stage::new(LINE, &BEND);
        let before = stage.points();
        let from = stage.button(Handle::Move).unwrap();
        stage.drag(from, from + vec2(40.0, -30.0));
        for (old, new) in before.iter().zip(stage.points()) {
            assert!(close(*old + vec2(40.0, -30.0), new));
        }
        stage.editor.undo();

        let length = |points: &[Pos2]| points[0].distance(points[2]);
        let from = stage.button(Handle::Resize).unwrap();
        stage.drag(from, from + vec2(120.0, 60.0));
        assert!(length(&stage.points()) > length(&before) * 1.1);
        stage.editor.undo();

        let from = stage.button(Handle::Rotate).unwrap();
        stage.drag(from, from + vec2(20.0, 160.0));
        assert!((length(&stage.points()) - length(&before)).abs() < 2.0);
        assert!(!close(stage.points()[0], before[0]) || !close(stage.points()[2], before[2]));
        stage.editor.undo();
        assert!(
            stage
                .points()
                .iter()
                .zip(&before)
                .all(|(a, b)| close(*a, *b))
        );
    }

    #[test]
    fn a_press_beside_the_graphic_still_reaches_the_map() {
        let mut stage = Stage::new(LINE, &BEND);
        let at = pos2(500.0, 600.0);
        stage.press(at, Modifiers::NONE);
        assert!(stage.pressed_through());
        stage.frame(vec![button(at, false, Modifiers::NONE)]);
        assert!(stage.pressed_through());
        assert!(!stage.editor.is_changed());
    }

    #[test]
    fn escape_and_lost_focus_end_a_drag() {
        let mut stage = Stage::new(LINE, &BEND);
        let from = pos2(500.0, 400.0);
        stage.press(from, Modifiers::NONE);
        stage.frame(vec![Event::PointerMoved(pos2(560.0, 460.0))]);
        assert!(!stage.key(Key::Escape, Modifiers::NONE));
        assert!(close(stage.points()[1], from));
        stage.frame(vec![button(from, false, Modifiers::NONE)]);
        assert!(!stage.editor.is_changed());

        stage.press(from, Modifiers::NONE);
        stage.frame(vec![Event::PointerMoved(pos2(560.0, 460.0))]);
        stage.frame(vec![Event::WindowFocused(false)]);
        assert!(stage.editor.drag.is_none() && stage.editor.is_changed());

        let moved = stage.points()[1];
        stage.press(moved, Modifiers::NONE);
        stage.frame(vec![Event::PointerMoved(from)]);
        stage.key(Key::Z, Modifiers::COMMAND);
        assert!(close(stage.points()[1], moved));
        assert!(stage.editor.is_changed());
        assert!(!stage.key(Key::Escape, Modifiers::NONE));
        stage.editor.undo();
        assert!(stage.key(Key::Escape, Modifiers::NONE));
    }

    #[test]
    fn a_finger_drags_a_point_without_moving_the_map() {
        let mut stage = Stage::new(LINE, &BEND);
        let from = pos2(515.0, 408.0);
        let to = pos2(565.0, 458.0);
        stage.frame(vec![
            touch(1, TouchPhase::Start, from),
            Event::PointerMoved(from),
            button(from, true, Modifiers::NONE),
        ]);
        assert!(!stage.pressed_through());
        stage.frame(vec![
            touch(1, TouchPhase::Move, to),
            Event::PointerMoved(to),
        ]);
        stage.frame(vec![touch(2, TouchPhase::Start, pos2(100.0, 100.0))]);
        assert!(!stage.pressed_through());
        stage.frame(vec![
            touch(1, TouchPhase::End, to),
            button(to, false, Modifiers::NONE),
            Event::PointerGone,
        ]);
        assert!(!stage.pressed_through());
        assert!(close(stage.points()[1], pos2(550.0, 450.0)));
        stage.frame(vec![touch(2, TouchPhase::End, pos2(100.0, 100.0))]);
        assert!(!stage.pressed_through());

        stage.frame(vec![touch(3, TouchPhase::Start, pos2(100.0, 100.0))]);
        assert!(stage.pressed_through());
        let grip = stage.points()[1];
        stage.frame(vec![touch(4, TouchPhase::Start, grip)]);
        assert!(stage.pressed_through());
    }

    #[test]
    fn buttons_stay_in_view_and_apart() {
        for start in [
            (-200.0, -200.0),
            (985.0, 20.0),
            (700.0, 690.0),
            (-400.0, 300.0),
        ] {
            let line = [start, (start.0 + 600.0, start.1 + 30.0)];
            let mut stage = Stage::new(LINE, &line);
            let placed: Vec<_> = [Handle::Move, Handle::Rotate, Handle::Resize]
                .into_iter()
                .filter_map(|handle| stage.button(handle))
                .collect();
            for (index, center) in placed.iter().enumerate() {
                assert!(SCREEN.contains(*center), "{start:?}");
                for other in &placed[index + 1..] {
                    assert!(center.distance(*other) >= 28.0, "{start:?}");
                }
            }
        }
    }

    #[test]
    fn a_point_symbol_is_only_moved() {
        let mut stage = Stage::new("TG:Destroy", &[(500.0, 350.0)]);
        assert!(stage.button(Handle::Rotate).is_none());
        assert!(stage.button(Handle::Resize).is_none());
        stage.drag(pos2(500.0, 350.0), pos2(420.0, 300.0));
        assert!(close(stage.points()[0], pos2(420.0, 300.0)));
    }

    #[test]
    fn a_target_area_is_resized_from_any_of_its_edges() {
        let line = [(500.0, 350.0), (600.0, 350.0)];
        for edge in [0, 1, 2, 3] {
            let mut stage = Stage::new("TG:TargetAreaRectangular", &line);
            let width = stage.editor.current.width();
            let half = width as f32 / RESOLUTION as f32 / 0.524 / 2.0;
            let (from, out) = [
                (pos2(400.0, 370.0), vec2(-50.0, 10.0)),
                (pos2(600.0, 370.0), vec2(50.0, 10.0)),
                (pos2(520.0, 350.0 - half), vec2(10.0, -40.0)),
                (pos2(520.0, 350.0 + half), vec2(10.0, 40.0)),
            ][edge];
            stage.drag(from, from + out);
            assert!(!stage.pressed_through(), "{edge}");
            assert!(stage.editor.current.width() > width * 1.2, "{edge}");
        }
    }

    #[test]
    fn saving_changes_only_the_shape() {
        let mut stage = Stage::new(LINE, &BEND);
        stage.original.style = Some(Default::default());
        stage.drag(pos2(300.0, 300.0), pos2(200.0, 200.0));
        let saved = with_graphic(stage.original.clone(), &stage.editor.current).unwrap();
        assert_eq!(saved.uid, stage.original.uid);
        assert_eq!(saved.style, stage.original.style);
        let Some(Geom::Milgraphic(graphic)) = &saved.geom else {
            panic!();
        };
        assert_eq!(graphic.sidc, LINE);
        assert_eq!(saved.pos.as_ref(), graphic.control_points.first());
        let reopened = editable_graphic(&saved).unwrap();
        for (a, b) in reopened
            .control_points()
            .iter()
            .zip(stage.editor.current.control_points())
        {
            assert!(a.dist(&b) < 0.01);
        }
    }
}
