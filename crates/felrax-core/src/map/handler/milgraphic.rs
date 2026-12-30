//! Milgraphic handling for map handler.

use crate::{
    dispatcher::DispatcherHandle,
    envelope::random_object_id,
    felrax_message::{Feature, MilGraphic, Point, feature::Geom},
    map::{
        controller::{FeatureInput, InteractionInput},
        handler::double_click::DoubleClickTracker,
        renderer::DraftGraphic,
        web_mercator_to_lat_lon,
    },
    milgraphics::{Cp, GraphicKind, MilGraphicBuilderState},
    ui_profile::{compact_ui, map_render_target_scale},
};
use galileo::control::MouseButton;
use galileo::{
    Map, MapView,
    control::{EventPropagation, UserEvent, UserEventHandler},
};
use galileo_types::cartesian::{CartesianPoint2d as _, Point2};
use parking_lot::{Mutex, RwLock};
use std::sync::Arc;

const SAME_POINT_PX: f64 = 8.0;
const DOUBLE_CLICK_TIME: web_time::Duration = web_time::Duration::from_millis(500);

fn drawing_resolution(view: &MapView) -> f64 {
    view.resolution() / f64::from(view.dpi_scale_factor().max(f32::EPSILON))
        * f64::from(map_render_target_scale())
}

fn within(a: Point2, b: Point2, distance: f64) -> bool {
    (a.x() - b.x()).hypot(a.y() - b.y()) <= distance
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GraphicMode {
    #[default]
    None,
    Placing,
}

#[derive(Debug, Clone, Default)]
pub struct GraphicMeta {
    pub mode: GraphicMode,
    pub state: MilGraphicBuilderState,
    pub pending: Vec<Point2>,
    pub resolution: f64,
}

pub type GraphicMetaHandle = Arc<RwLock<GraphicMeta>>;

impl GraphicMeta {
    pub fn new() -> Self {
        Self {
            mode: GraphicMode::None,
            state: MilGraphicBuilderState::default(),
            pending: Vec::new(),
            resolution: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.pending.clear();
    }

    pub fn can_finish(&self) -> bool {
        self.pending.len() >= self.state.graphic.min_points()
    }

    pub fn prompt(&self) -> String {
        let graphic = self.state.graphic;
        let placement = graphic.placement();
        let placed = self.pending.len();
        let step = graphic.placement_step(placed);
        let finish = if compact_ui() {
            "or press Finish"
        } else {
            "or double-click to finish"
        };
        match placement.max_points.filter(|&count| count <= 4) {
            Some(1) => format!("Next: {step}"),
            Some(count) if self.can_finish() => {
                format!("Next: {step}, {finish} · {placed}/{count} points")
            }
            Some(count) => format!("Next: {step} · {placed}/{count} points"),
            None if self.can_finish() => format!("Next: {step}, {finish} · {placed} points"),
            None => format!(
                "Next: {step} · {placed} of at least {} points",
                placement.min_points
            ),
        }
    }

    fn accepts_more_points(&self) -> bool {
        self.state
            .graphic
            .placement()
            .accepts_more_points(self.pending.len())
    }

    pub fn draft_input(&self) -> InteractionInput {
        self.draft_input_with(self.pending.clone())
    }

    fn control_points(&self, clicks: &[Point2]) -> Vec<Point2> {
        let clicks: Vec<_> = clicks
            .iter()
            .map(|point| Cp::new(point.x(), -point.y()))
            .collect();
        self.state
            .graphic
            .control_points(&clicks, self.resolution)
            .into_iter()
            .map(|point| Point2::new(point.x, -point.y))
            .collect()
    }

    fn repeats_last_point(&self, point: Point2, distance: f64) -> bool {
        self.pending
            .last()
            .is_some_and(|last| within(*last, point, distance))
    }

    fn drop_repeated_point(&mut self, distance: f64) {
        if let [.., previous, last] = self.pending[..]
            && within(previous, last, distance)
        {
            self.pending.pop();
        }
    }

    fn cursor_draft_input(&self, cursor: Point2, distance: f64) -> Option<InteractionInput> {
        let previews_first_point = self.state.graphic.kind() == GraphicKind::Point;
        if self.mode == GraphicMode::None
            || !self.accepts_more_points()
            || (self.pending.is_empty() && !previews_first_point)
        {
            return None;
        }
        let mut points = self.pending.clone();
        if !self.repeats_last_point(cursor, distance) {
            points.push(cursor);
        }
        Some(self.draft_input_with(points))
    }

    fn draft_input_with(&self, points: Vec<Point2>) -> InteractionInput {
        let graphic = DraftGraphic {
            sidc: self.state.graphic.sidc().to_owned(),
            control_points: self.control_points(&points),
            drawing_resolution: self.resolution,
        };
        InteractionInput::SetDraftPoints {
            points,
            connect_draft_points: true,
            graphic: Some(graphic),
        }
    }
}

pub struct MilGraphicHandler {
    dispatcher: DispatcherHandle,
    graphic_meta: GraphicMetaHandle,
    double_click: DoubleClickTracker,
    completed: Mutex<Option<(web_time::Instant, Point2)>>,
}

impl MilGraphicHandler {
    pub fn new(dispatcher: DispatcherHandle, graphic_meta: GraphicMetaHandle) -> Self {
        Self {
            dispatcher,
            graphic_meta,
            double_click: DoubleClickTracker::default(),
            completed: Mutex::new(None),
        }
    }

    fn belongs_to_last_placement(&self, event: &UserEvent) -> bool {
        let (UserEvent::Click(_, mouse) | UserEvent::DoubleClick(_, mouse)) = event else {
            return false;
        };
        self.completed.lock().is_some_and(|(at, position)| {
            at.elapsed() < DOUBLE_CLICK_TIME
                && within(
                    position,
                    mouse.screen_pointer_position,
                    self.double_click.reach_px(),
                )
        })
    }
}

impl UserEventHandler for MilGraphicHandler {
    fn handle(&self, event: &UserEvent, map: &mut Map) -> EventPropagation {
        let finishes_placement = self.double_click.finishes_placement(event);
        if self.graphic_meta.read().mode == GraphicMode::None {
            return if self.belongs_to_last_placement(event) {
                EventPropagation::Stop
            } else {
                EventPropagation::Propagate
            };
        }
        if matches!(event, UserEvent::DoubleClick(_, _)) {
            if finishes_placement {
                let draft = {
                    let mut meta = self.graphic_meta.write();
                    if self.double_click.added_point() {
                        let reach = self.double_click.reach_px();
                        meta.drop_repeated_point(reach * map.view().resolution());
                    }
                    meta.draft_input()
                };
                if !finish_graphic_placement(&self.dispatcher, &self.graphic_meta) {
                    self.dispatcher.dispatch_interaction(draft);
                }
            }
            return EventPropagation::Stop;
        }

        if let UserEvent::PointerMoved(pointer) = event {
            if !compact_ui()
                && let Some(cursor) = map.view().screen_to_map(pointer.screen_pointer_position)
            {
                let mut meta = self.graphic_meta.write();
                meta.resolution = drawing_resolution(map.view());
                let distance = SAME_POINT_PX * map.view().resolution();
                let draft = meta.cursor_draft_input(cursor, distance);
                drop(meta);
                if let Some(draft) = draft {
                    self.dispatcher.dispatch_interaction(draft);
                }
            }
            return EventPropagation::Propagate;
        }

        let UserEvent::Click(_button, click) = event else {
            return EventPropagation::Propagate;
        };

        if !compact_ui() && *_button != MouseButton::Left {
            return EventPropagation::Propagate;
        }

        let Some(map_point) = map.view().screen_to_map(click.screen_pointer_position) else {
            return EventPropagation::Stop;
        };

        let auto_finish = {
            let mut meta = self.graphic_meta.write();

            let distance = SAME_POINT_PX * map.view().resolution();
            if !meta.accepts_more_points() || meta.repeats_last_point(map_point, distance) {
                return EventPropagation::Stop;
            }
            meta.resolution = drawing_resolution(map.view());
            meta.pending.push(map_point);
            self.double_click.point_added();
            let draft = meta.draft_input();
            let auto_finish = meta
                .state
                .graphic
                .placement()
                .completes_automatically(meta.pending.len());
            drop(meta);
            self.dispatcher.dispatch_interaction(draft);
            auto_finish
        };

        if auto_finish {
            *self.completed.lock() =
                Some((web_time::Instant::now(), click.screen_pointer_position));
            finish_graphic_placement(&self.dispatcher, &self.graphic_meta);
        }

        EventPropagation::Stop
    }
}

pub fn finish_graphic_placement(
    dispatcher: &DispatcherHandle,
    graphic_meta: &GraphicMetaHandle,
) -> bool {
    let (sidc, map_points, drawing_resolution) = {
        let mut meta = graphic_meta.write();
        if meta.mode == GraphicMode::None || !meta.can_finish() {
            return false;
        }
        let clicks = std::mem::take(&mut meta.pending);
        let result = (
            meta.state.graphic.sidc().to_owned(),
            meta.control_points(&clicks),
            meta.resolution,
        );
        meta.mode = GraphicMode::None;
        result
    };

    dispatcher.dispatch_interaction(InteractionInput::ClearDraftPoints);
    let control_points = map_points
        .iter()
        .map(|point| {
            let (lat, lon) = web_mercator_to_lat_lon(*point);
            Point { lat, lon }
        })
        .collect::<Vec<_>>();
    let Some(first_point) = control_points.first().cloned() else {
        return false;
    };
    dispatcher.dispatch_feature(FeatureInput::Add {
        feature: Feature {
            uid: random_object_id(),
            pos: Some(first_point),
            geom: Some(Geom::Milgraphic(MilGraphic {
                route: None,
                sidc,
                control_points,
                drawing_resolution,
                width: 0.0,
            })),
            ..Default::default()
        },
    });
    true
}

pub fn create_graphic_handler(
    dispatcher: DispatcherHandle,
    graphic_meta: GraphicMetaHandle,
) -> MilGraphicHandler {
    MilGraphicHandler::new(dispatcher, graphic_meta)
}

#[cfg(test)]
mod tests {
    use crate::{
        dispatcher::{DispatcherEvent, DispatcherHandle},
        felrax_message::feature::Geom,
        map::{
            InputEvent,
            controller::{FeatureInput, InteractionInput},
            handler::milgraphic::{GraphicMetaHandle, GraphicMode, create_graphic_handler},
            lat_lon_to_web_mercator,
        },
        milgraphics::GraphicSidc,
    };
    use galileo::{
        Map,
        control::{
            EventProcessor, EventPropagation, MouseButton, RawUserEvent, TouchEvent, UserEvent,
        },
    };
    use galileo_types::cartesian::{CartesianPoint2d as _, Point2, Size};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    struct Placement {
        processor: EventProcessor,
        map: Map,
        meta: GraphicMetaHandle,
        events: crossbeam_channel::Receiver<DispatcherEvent>,
    }

    impl Placement {
        fn start(graphic: GraphicSidc) -> Self {
            let (dispatcher, events) = DispatcherHandle::recording();
            let meta = GraphicMetaHandle::default();
            {
                let mut meta = meta.write();
                meta.state.graphic = graphic;
                meta.mode = GraphicMode::Placing;
            }
            let mut processor = EventProcessor::default();
            processor.add_handler(create_graphic_handler(dispatcher, meta.clone()));
            let mut map = galileo::MapBuilder::default()
                .with_latlon(59.4, 24.7)
                .with_resolution(10.0)
                .build();
            map.set_size(Size::new(800.0, 600.0));
            Self {
                processor,
                map,
                meta,
                events,
            }
        }

        fn hover(&mut self, x: f64, y: f64) -> Vec<(usize, Option<String>)> {
            self.processor
                .handle(RawUserEvent::PointerMoved(Point2::new(x, y)), &mut self.map);
            self.drafts()
        }

        fn click(&mut self, x: f64, y: f64) {
            self.processor.cancel_input();
            self.quick_click(x, y);
        }

        fn quick_click(&mut self, x: f64, y: f64) {
            self.quick_press(MouseButton::Left, x, y);
        }

        fn quick_press(&mut self, button: MouseButton, x: f64, y: f64) {
            for event in [
                RawUserEvent::PointerMoved(Point2::new(x, y)),
                RawUserEvent::ButtonPressed(button),
                RawUserEvent::ButtonReleased(button),
            ] {
                self.processor.handle(event, &mut self.map);
            }
        }

        fn tap(&mut self, x: f64, y: f64) {
            let touch = TouchEvent {
                touch_id: 1,
                position: Point2::new(x, y),
            };
            for event in [
                RawUserEvent::TouchStart(touch.clone()),
                RawUserEvent::TouchEnd(touch),
            ] {
                self.processor.handle(event, &mut self.map);
            }
        }

        fn drafts(&self) -> Vec<(usize, Option<String>)> {
            self.events
                .try_iter()
                .filter_map(|event| match event {
                    DispatcherEvent::Input(InputEvent::Interaction(
                        InteractionInput::SetDraftPoints {
                            points, graphic, ..
                        },
                    )) => Some((points.len(), graphic.map(|graphic| graphic.sidc))),
                    _ => None,
                })
                .collect()
        }
    }

    #[test]
    fn moving_the_cursor_previews_the_next_point() {
        let graphic = GraphicSidc::PhaseLine;
        let sidc = Some(graphic.sidc().to_owned());
        let mut placement = Placement::start(graphic);

        assert!(placement.hover(100.0, 100.0).is_empty());

        placement.click(100.0, 100.0);
        assert_eq!(placement.drafts(), [(1, sidc.clone())]);
        assert_eq!(placement.hover(300.0, 200.0), [(2, sidc.clone())]);
        assert_eq!(placement.hover(400.0, 250.0), [(2, sidc.clone())]);
        assert_eq!(placement.meta.read().pending.len(), 1);

        placement.click(500.0, 300.0);
        placement.drafts();
        assert_eq!(placement.hover(600.0, 200.0), [(3, sidc)]);
        assert_eq!(placement.meta.read().pending.len(), 2);
    }

    #[test]
    fn point_symbols_follow_the_cursor_until_placed() {
        let graphic = GraphicSidc::SurveyPoint;
        let mut placement = Placement::start(graphic);

        assert_eq!(
            placement.hover(100.0, 100.0),
            [(1, Some(graphic.sidc().to_owned()))]
        );
        placement.click(100.0, 100.0);

        let added = placement
            .events
            .try_iter()
            .filter(|event| {
                matches!(
                    event,
                    DispatcherEvent::Input(InputEvent::Feature(FeatureInput::Add { .. }))
                )
            })
            .count();
        assert_eq!(added, 1);
        assert!(placement.hover(300.0, 200.0).is_empty());
    }

    fn added_point_counts(placement: &Placement) -> Vec<usize> {
        placement
            .events
            .try_iter()
            .filter_map(|event| match event {
                DispatcherEvent::Input(InputEvent::Feature(FeatureInput::Add { feature })) => {
                    match feature.geom {
                        Some(Geom::Milgraphic(graphic)) => Some(graphic.control_points.len()),
                        _ => None,
                    }
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn quick_clicks_in_different_places_keep_adding_points() {
        let mut placement = Placement::start(GraphicSidc::PhaseLine);

        for (x, y) in [(100.0, 100.0), (300.0, 200.0), (500.0, 100.0)] {
            placement.quick_click(x, y);
        }

        assert_eq!(placement.meta.read().mode, GraphicMode::Placing);
        assert_eq!(placement.meta.read().pending.len(), 3);
        assert!(added_point_counts(&placement).is_empty());
    }

    #[test]
    fn double_click_finishes_without_repeating_the_last_point() {
        let mut placement = Placement::start(GraphicSidc::PhaseLine);

        for (x, y) in [
            (100.0, 100.0),
            (300.0, 200.0),
            (500.0, 100.0),
            (503.0, 101.0),
        ] {
            placement.quick_click(x, y);
        }

        assert_eq!(placement.meta.read().mode, GraphicMode::None);
        assert_eq!(added_point_counts(&placement), [3]);
    }

    #[test]
    fn double_click_keeps_a_last_corner_close_to_the_one_before() {
        let mut placement = Placement::start(GraphicSidc::PhaseLine);
        placement.click(100.0, 100.0);
        placement.click(300.0, 100.0);
        placement.click(300.0, 115.0);
        placement.quick_click(301.0, 115.0);
        assert_eq!(placement.meta.read().mode, GraphicMode::None);
        assert_eq!(added_point_counts(&placement), [3]);

        let mut placement = Placement::start(GraphicSidc::AssemblyArea);
        placement.click(300.0, 100.0);
        placement.click(300.0, 115.0);
        placement.click(315.0, 115.0);
        placement.quick_click(315.0, 115.0);
        assert_eq!(placement.meta.read().mode, GraphicMode::None);
        assert_eq!(added_point_counts(&placement), [3]);
    }

    #[test]
    fn double_tap_finishes_even_when_the_taps_are_apart() {
        let mut placement = Placement::start(GraphicSidc::PhaseLine);
        placement.tap(100.0, 100.0);
        placement.tap(300.0, 200.0);
        placement.tap(500.0, 100.0);
        assert_eq!(placement.meta.read().mode, GraphicMode::Placing);
        placement.tap(530.0, 100.0);
        assert_eq!(placement.meta.read().mode, GraphicMode::None);
        assert_eq!(added_point_counts(&placement), [3]);
    }

    #[test]
    fn double_click_with_too_few_points_keeps_placing() {
        let mut placement = Placement::start(GraphicSidc::AssemblyArea);

        placement.quick_click(100.0, 100.0);
        placement.quick_click(300.0, 200.0);
        placement.quick_click(300.0, 200.0);

        assert_eq!(placement.meta.read().mode, GraphicMode::Placing);
        assert_eq!(placement.meta.read().pending.len(), 2);
        assert!(added_point_counts(&placement).is_empty());
    }

    #[test]
    fn right_click_beside_a_placed_point_does_not_finish() {
        let mut placement = Placement::start(GraphicSidc::PhaseLine);

        placement.quick_click(100.0, 100.0);
        placement.quick_click(300.0, 200.0);
        placement.quick_press(MouseButton::Right, 300.0, 200.0);

        assert_eq!(placement.meta.read().mode, GraphicMode::Placing);
        assert_eq!(placement.meta.read().pending.len(), 2);
    }

    fn graphic(name: &str) -> GraphicSidc {
        GraphicSidc::from_code(&format!("TG:{name}")).unwrap_or_else(|| panic!("{name}"))
    }

    fn drawn_control_points(placement: &Placement) -> (Vec<Point2>, Vec<Point2>) {
        let (mut draft, mut added) = (Vec::new(), Vec::new());
        for event in placement.events.try_iter() {
            match event {
                DispatcherEvent::Input(InputEvent::Interaction(
                    InteractionInput::SetDraftPoints {
                        graphic: Some(graphic),
                        ..
                    },
                )) => draft = graphic.control_points,
                DispatcherEvent::Input(InputEvent::Feature(FeatureInput::Add { feature })) => {
                    let Some(Geom::Milgraphic(graphic)) = feature.geom else {
                        panic!("not a graphic");
                    };
                    added = graphic
                        .control_points
                        .iter()
                        .map(|point| lat_lon_to_web_mercator(point.lat, point.lon))
                        .collect();
                }
                _ => {}
            }
        }
        (draft, added)
    }

    const SPOTS: [(f64, f64); 5] = [
        (100.0, 300.0),
        (400.0, 260.0),
        (600.0, 420.0),
        (250.0, 480.0),
        (700.0, 100.0),
    ];

    #[test]
    fn graphics_with_a_set_number_of_points_finish_by_themselves() {
        for &graphic in GraphicSidc::all() {
            let Some(count) = graphic.placement().max_points.filter(|&count| count <= 4) else {
                continue;
            };
            let mut placement = Placement::start(graphic);
            for (placed, &(x, y)) in SPOTS.iter().enumerate() {
                let active = placement.meta.read().mode == GraphicMode::Placing;
                assert_eq!(active, placed < count, "{} at {placed}", graphic.name());
                placement.click(x, y);
            }
            assert_eq!(
                added_point_counts(&placement).len(),
                1,
                "{}",
                graphic.name()
            );
        }
    }

    #[test]
    fn the_preview_before_the_last_click_is_what_gets_added() {
        for name in [
            "AttackHelicopterAxisOfAdvance",
            "FreeFireAreaRectangular",
            "Bridge",
            "Turn",
            "SupportByFire",
            "PhaseLine",
        ] {
            let graphic = graphic(name);
            let count = graphic.placement().max_points.unwrap_or(3);
            let mut placement = Placement::start(graphic);
            for &(x, y) in &SPOTS[..count - 1] {
                placement.click(x, y);
            }
            let (x, y) = SPOTS[count - 1];
            placement.processor.handle(
                RawUserEvent::PointerMoved(Point2::new(x, y)),
                &mut placement.map,
            );
            let (draft, _) = drawn_control_points(&placement);
            placement.click(x, y);
            if graphic.placement().max_points.is_none() {
                placement.quick_click(x, y);
            }
            let (_, added) = drawn_control_points(&placement);
            assert!(!added.is_empty(), "{name}");
            assert_eq!(draft.len(), added.len(), "{name}");
            for (a, b) in draft.iter().zip(&added) {
                assert!((a.x() - b.x()).hypot(a.y() - b.y()) < 0.01, "{name}");
            }
        }
    }

    #[test]
    fn helicopter_arrow_points_at_the_first_click_and_reaches_the_last() {
        let mut placement = Placement::start(graphic("AttackHelicopterAxisOfAdvance"));
        for (x, y) in [
            (100.0, 300.0),
            (400.0, 200.0),
            (700.0, 300.0),
            (701.0, 300.0),
        ] {
            placement.quick_click(x, y);
        }
        let (_, added) = drawn_control_points(&placement);
        assert_eq!(added.len(), 4);
        let at = |x, y| {
            let view = placement.map.view();
            view.screen_to_map(Point2::new(x, y)).unwrap()
        };
        for (point, click) in
            added
                .iter()
                .zip([at(100.0, 300.0), at(400.0, 200.0), at(700.0, 300.0)])
        {
            assert!((point.x() - click.x()).hypot(point.y() - click.y()) < 0.01);
        }
        let width = (added[3].x() - added[0].x()).hypot(added[3].y() - added[0].y());
        assert!(width < 100.0 * 10.0, "{width}");
    }

    #[test]
    fn repeated_clicks_on_one_spot_add_one_point() {
        let mut placement = Placement::start(graphic("Bridge"));
        placement.quick_click(100.0, 100.0);
        placement.quick_click(103.0, 101.0);
        assert_eq!(placement.meta.read().pending.len(), 1);
        placement.quick_click(400.0, 100.0);
        placement.quick_click(402.0, 100.0);
        assert_eq!(placement.meta.read().pending.len(), 2);
        assert_eq!(placement.meta.read().mode, GraphicMode::Placing);
    }

    #[test]
    fn double_click_ends_a_rectangle_with_the_usual_width() {
        let mut placement = Placement::start(graphic("FreeFireAreaRectangular"));
        for (x, y) in [(100.0, 100.0), (400.0, 100.0), (401.0, 100.0)] {
            placement.quick_click(x, y);
        }
        let (_, added) = drawn_control_points(&placement);
        assert_eq!(added.len(), 4);
        let width = (added[1].x() - added[2].x()).hypot(added[1].y() - added[2].y());
        assert!((width / 10.0 - 110.0).abs() < 1.0, "{width}");
    }

    #[test]
    fn second_half_of_a_double_click_does_not_reach_the_map() {
        let mut placement = Placement::start(graphic("Fix"));
        let clicks = Arc::new(AtomicUsize::new(0));
        let counted = clicks.clone();
        placement
            .processor
            .add_handler(move |event: &UserEvent, _: &mut Map| {
                if matches!(event, UserEvent::Click(..) | UserEvent::DoubleClick(..)) {
                    counted.fetch_add(1, Ordering::Relaxed);
                }
                EventPropagation::Propagate
            });
        for (x, y) in [(100.0, 100.0), (400.0, 100.0), (401.0, 100.0)] {
            placement.quick_click(x, y);
        }
        assert_eq!(placement.meta.read().mode, GraphicMode::None);
        assert_eq!(clicks.load(Ordering::Relaxed), 0);
        placement.click(600.0, 400.0);
        assert_eq!(clicks.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn the_prompt_names_the_next_click() {
        let mut placement = Placement::start(graphic("Bridge"));
        let prompt = |placement: &Placement| placement.meta.read().prompt();
        assert_eq!(
            prompt(&placement),
            "Next: one end of the first side · 0/3 points"
        );
        placement.click(100.0, 100.0);
        placement.click(400.0, 100.0);
        assert_eq!(prompt(&placement), "Next: opposite side · 2/3 points");

        let mut placement = Placement::start(graphic("AttackHelicopterAxisOfAdvance"));
        assert!(prompt(&placement).starts_with("Next: arrowhead tip"));
        placement.click(100.0, 100.0);
        placement.click(400.0, 100.0);
        assert!(prompt(&placement).contains("to finish"));
    }
}
