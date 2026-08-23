use crate::{
    dispatcher::DispatcherHandle,
    envelope::EnvelopeBuilder,
    felrax_message::{Circle, Rectangle, Rgba, Style, feature::Geom},
    map::{
        controller::{FeatureInput, InteractionInput},
        web_mercator_to_lat_lon,
    },
};
use egui::Color32;
use galileo::{
    Map,
    control::{EventPropagation, UserEvent, UserEventHandler},
};
use galileo_types::cartesian::{CartesianPoint2d as _, Point2};
use parking_lot::RwLock;
use std::sync::Arc;

#[cfg(not(any(target_os = "android", feature = "android-preview")))]
use galileo::control::MouseButton;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DrawMode {
    #[default]
    None,
    Rectangle,
    Circle,
}

impl DrawMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            DrawMode::None => "None",
            DrawMode::Rectangle => "Rectangle",
            DrawMode::Circle => "Circle",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DrawStyle {
    pub color: Color32,
    pub fill: bool,
    pub stroke_width: f32,
}

impl Default for DrawStyle {
    fn default() -> Self {
        Self {
            color: Color32::BLACK,
            fill: false,
            stroke_width: 2.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct DrawingState {
    pub mode: DrawMode,
    pub first_point: Option<Point2>,
    pub style: DrawStyle,
}

impl Default for DrawingState {
    fn default() -> Self {
        Self {
            mode: DrawMode::None,
            first_point: None,
            style: DrawStyle::default(),
        }
    }
}

impl DrawingState {
    pub fn start(&mut self, mode: DrawMode) {
        self.mode = mode;
        self.first_point = None;
    }

    pub fn cancel(&mut self) {
        self.mode = DrawMode::None;
        self.first_point = None;
    }

    pub fn clear_progress(&mut self) {
        self.first_point = None;
    }

    pub fn is_active(&self) -> bool {
        self.mode != DrawMode::None
    }
}

pub type DrawingStateHandle = Arc<RwLock<DrawingState>>;

pub struct DrawingHandler {
    dispatcher: DispatcherHandle,
    drawing: DrawingStateHandle,
}

impl DrawingHandler {
    pub fn new(dispatcher: DispatcherHandle, drawing: DrawingStateHandle) -> Self {
        Self {
            dispatcher,
            drawing,
        }
    }
}

impl UserEventHandler for DrawingHandler {
    fn handle(&self, event: &UserEvent, map: &mut Map) -> EventPropagation {
        let UserEvent::Click(_button, click) = event else {
            return EventPropagation::Propagate;
        };

        #[cfg(not(any(target_os = "android", feature = "android-preview")))]
        if *_button != MouseButton::Left {
            return EventPropagation::Propagate;
        }

        let Some(map_point) = map.view().screen_to_map(click.screen_pointer_position) else {
            return EventPropagation::Stop;
        };

        let (mode, first_point, style) = {
            let mut drawing = self.drawing.write();

            if drawing.mode == DrawMode::None {
                return EventPropagation::Propagate;
            }

            let mode = drawing.mode;

            let Some(first_point) = drawing.first_point else {
                drawing.first_point = Some(map_point);

                self.dispatcher
                    .dispatch_interaction(InteractionInput::SetDraftPoints {
                        points: vec![map_point],
                        graphic_sidc: None,
                        graphic_label: None,
                        graphic_stroke: None,
                        graphic_fill: None,
                        graphic_stroke_width: None,
                    });

                return EventPropagation::Stop;
            };

            let style = drawing.style;
            drawing.clear_progress();

            self.dispatcher
                .dispatch_interaction(InteractionInput::ClearDraftPoints);

            (mode, first_point, style)
        };

        let feature_style = Some(draw_style(style));

        let feature = match mode {
            DrawMode::Rectangle => {
                let width = (map_point.x() - first_point.x()).abs();
                let height = (map_point.y() - first_point.y()).abs();
                let center_x = (map_point.x() + first_point.x()) * 0.5;
                let center_y = (map_point.y() + first_point.y()) * 0.5;

                let center = Point2::new(center_x, center_y);
                let (lat, lon) = web_mercator_to_lat_lon(center);

                EnvelopeBuilder::feature_build(
                    (lat, lon),
                    Geom::Rectangle(Rectangle {
                        width_m: width,
                        height_m: height,
                    }),
                    feature_style,
                )
            }

            DrawMode::Circle => {
                let dx = map_point.x() - first_point.x();
                let dy = map_point.y() - first_point.y();
                let radius = (dx * dx + dy * dy).sqrt();

                let (lat, lon) = web_mercator_to_lat_lon(first_point);

                EnvelopeBuilder::feature_build(
                    (lat, lon),
                    Geom::Circle(Circle { radius_m: radius }),
                    feature_style,
                )
            }

            DrawMode::None => {
                return EventPropagation::Propagate;
            }
        };

        self.dispatcher
            .dispatch_feature(FeatureInput::Add { feature });

        EventPropagation::Stop
    }
}

fn draw_style(style: DrawStyle) -> Style {
    Style {
        rgba: Some(color_to_rgba(style.color)),
        stroke: style.stroke_width,
        size: 1.0,
        fill: style.fill,
        fill_rgba: Some(fill_rgba(style.color)),
    }
}

fn color_to_rgba(color: Color32) -> Rgba {
    Rgba {
        r: color.r().into(),
        g: color.g().into(),
        b: color.b().into(),
        a: color.a().into(),
    }
}

fn fill_rgba(color: Color32) -> Rgba {
    Rgba {
        r: color.r().into(),
        g: color.g().into(),
        b: color.b().into(),
        a: 40,
    }
}

pub fn create_draw_handler(
    dispatcher: DispatcherHandle,
    drawing: DrawingStateHandle,
) -> DrawingHandler {
    DrawingHandler::new(dispatcher, drawing)
}
