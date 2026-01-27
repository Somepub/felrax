use eframe::egui::Color32;
use parking_lot::RwLock;
use std::sync::Arc;

use galileo::control::{EventPropagation, UserEvent, UserEventHandler};
use galileo::{Color, Map};
use galileo_types::geometry::Geom;

use crate::overlay::layer::LayerManager;
use crate::overlay::{ShapeFeature, ShapeStyle, screen_px_to_symbol_diameter};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MarkerMode {
    #[default]
    None,
    Dot,
    Text,
}

impl MarkerMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            MarkerMode::None => "None",
            MarkerMode::Dot => "Dot",
            MarkerMode::Text => "Text",
        }
    }
}

pub struct MarkerMeta {
    pub mode: MarkerMode,
    pub color: Color32,
    pub size: f32,
}

pub type MarkerMetaHandle = Arc<RwLock<MarkerMeta>>;

pub fn create_marker_handler(
    marker_meta: Arc<RwLock<MarkerMeta>>,
    layer_manager: LayerManager,
) -> impl UserEventHandler {
    move |ev: &UserEvent, map: &mut Map| {
        let UserEvent::Click(_, event) = ev else {
            return EventPropagation::Propagate;
        };

        let meta = marker_meta.read();
        let mode = meta.mode;
        if mode == MarkerMode::None {
            return EventPropagation::Propagate;
        }

        let Some(position) = map.view().screen_to_map(event.screen_pointer_position) else {
            return EventPropagation::Stop;
        };

        let layer = layer_manager.set_marker_layer(map);

        match mode {
            MarkerMode::Dot => {
                let size = screen_px_to_symbol_diameter(map, meta.size);
                let outline = Color::rgba(
                    meta.color.r(),
                    meta.color.g(),
                    meta.color.b(),
                    meta.color.a(),
                );

                let dot_id = {
                    let mut l = layer.write();
                    l.features_mut().add(ShapeFeature {
                        geom: Geom::Point(position),
                        style: ShapeStyle::Point {
                            color: outline,
                            size: size as f64,
                        },
                    })
                };

                layer.read().update_feature(dot_id);

                EventPropagation::Stop
            }
            MarkerMode::Text => EventPropagation::Stop,
            MarkerMode::None => EventPropagation::Propagate,
        }
    }
}
