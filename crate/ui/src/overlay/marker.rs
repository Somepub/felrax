use eframe::egui::Color32;
use felrax_core::device::Device;
use felrax_core::felrax_message::feature::Geom as ProtoGeom;
use felrax_core::felrax_message::{
    Dot, Envelope, Event, Feature, FeatureAdded, MilSymbol as ProtoMilSymbol, Point as ProtoPoint,
    Rgba as ProtoRgba, Style, Version, envelope, event,
};
use felrax_core::plugin::bus::PluginBus;
use galileo::decoded_image::DecodedImage;
use galileo_types::cartesian::{CartesianPoint2d, Size, Vector2};
use log::warn;
use parking_lot::RwLock;
use short_uuid::short;
use std::fmt::Debug;
use std::sync::Arc;

use galileo::control::{EventPropagation, UserEvent, UserEventHandler};
use galileo::{Color, Map};
use galileo_types::geometry::Geom;

use crate::components::sidc_builder::SidcBuilderState;
use crate::overlay::layer::LayerManager;
use crate::overlay::{ShapeFeature, ShapeStyle, screen_points_to_symbol_diameter_px};
use crate::symbols::milsymbol::{MilSymbol, MilSymbolOptions};
use crate::util::now_ts;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MarkerMode {
    #[default]
    None,
    Dot,
    Text,
    MilSymbol,
}

impl MarkerMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            MarkerMode::None => "None",
            MarkerMode::Dot => "Dot",
            MarkerMode::Text => "Text",
            MarkerMode::MilSymbol => "MilSymbol",
        }
    }
}

pub struct MarkerMeta {
    pub mode: MarkerMode,
    pub color: Color32,
    pub size: f32,
    pub sidc: Option<String>,
    pub sidc_state: Option<SidcBuilderState>,
}

pub type MarkerMetaHandle = Arc<RwLock<MarkerMeta>>;

pub fn rasterize_svg(svg: &str, width: u32, height: u32) -> Option<Arc<DecodedImage>> {
    let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()).ok()?;

    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)?;

    let svg_size = tree.size();
    let sx = width as f32 / svg_size.width();
    let sy = height as f32 / svg_size.height();
    let transform = resvg::tiny_skia::Transform::from_scale(sx, sy);

    resvg::render(&tree, transform, &mut pixmap.as_mut());

    let rgba: Vec<u8> = pixmap
        .pixels()
        .iter()
        .flat_map(|px| {
            let a = px.alpha();
            if a == 0 {
                [0, 0, 0, 0]
            } else {
                let r = ((px.red() as u16 * 255) / a as u16) as u8;
                let g = ((px.green() as u16 * 255) / a as u16) as u8;
                let b = ((px.blue() as u16 * 255) / a as u16) as u8;
                [r, g, b, a]
            }
        })
        .collect();

    let img = DecodedImage::from_raw(rgba, Size::new(width, height)).ok()?;
    Some(Arc::new(img))
}

pub fn create_marker_handler(
    marker_meta: Arc<RwLock<MarkerMeta>>,
    layer_manager: LayerManager,
    plugin_bus: Option<Arc<PluginBus>>,
    device: Device,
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
                let diameter_px = screen_points_to_symbol_diameter_px(map, meta.size);
                let radius_px = diameter_px * 0.5;

                let outline = Color::rgba(
                    meta.color.r(),
                    meta.color.g(),
                    meta.color.b(),
                    meta.color.a(),
                );

                let dot_id = {
                    let mut l = layer.write();
                    let shape = ShapeFeature {
                        geom: Geom::Point(position),
                        style: ShapeStyle::ScreenCircle {
                            fill_rgba: [outline.r(), outline.g(), outline.b(), outline.a()],
                            radius_px,
                            outline: None,
                            hide_on_overlay: false,
                        },
                    };
                    l.features_mut().add(shape)
                };

                layer.read().update_feature(dot_id);

                if let Some(ref bus) = plugin_bus {
                    let env = feature_added_point(
                        &device.uid,
                        &dot_id.uuid_string(),
                        position.x(),
                        position.y(),
                        meta.size,
                        meta.color,
                    );
                    bus.publish_event(env);
                }

                map.redraw();

                EventPropagation::Stop
            }

            MarkerMode::MilSymbol => {
                let sidc = meta.sidc.clone().unwrap();
                let size_px = screen_points_to_symbol_diameter_px(map, meta.size);
                //drop(meta);

                let opts = MilSymbolOptions {
                    size: size_px as f64,
                    ..Default::default()
                };
                let sym = MilSymbol::with_options(&sidc, opts);

                let w = sym.width().ceil() as u32;
                let h = sym.height().ceil() as u32;
                if w == 0 || h == 0 {
                    return EventPropagation::Stop;
                }

                let Some(image) = rasterize_svg(sym.as_svg(), w, h) else {
                    warn!("Failed to rasterize MilSymbol SVG for SIDC: {sidc}");
                    return EventPropagation::Stop;
                };

                let (ax, ay) = sym.anchor();
                let anchor_x = ax as f32 / w as f32;
                let anchor_y = ay as f32 / h as f32;

                let marker_id = {
                    let mut l = layer.write();
                    let shape = ShapeFeature {
                        geom: Geom::Point(position),
                        style: ShapeStyle::ScreenImage {
                            image,
                            anchor: Vector2::new(anchor_x, anchor_y),
                            size: Size::new(w, h),
                        },
                    };
                    l.features_mut().add(shape)
                };

                if let Some(ref bus) = plugin_bus {
                    let env = feature_added_milsymbol(
                        &device.uid,
                        &marker_id.uuid_string(),
                        position.x(),
                        position.y(),
                        meta.size,
                        &sidc,
                    );
                    bus.publish_event(env);
                }

                layer.read().update_feature(marker_id);
                map.redraw();

                EventPropagation::Stop
            }

            MarkerMode::Text => EventPropagation::Stop,
            MarkerMode::None => EventPropagation::Propagate,
        }
    }
}

pub fn feature_added_point(
    sender_uid: &str,
    feature_uid: &str,
    lat: f64,
    lon: f64,
    size: f32,
    rgba: Color32,
) -> Envelope {
    let feature = Feature {
        uid: feature_uid.to_string(),
        style: Some(Style {
            rgba: Some(ProtoRgba {
                r: rgba.r() as u32,
                g: rgba.g() as u32,
                b: rgba.b() as u32,
                a: rgba.a() as u32,
            }),
            stroke: 0.0,
            size,
            fill: false,
            fill_rgba: None,
        }),
        pos: Some(ProtoPoint { lat, lon }),
        geom: Some(ProtoGeom::Dot(Dot::default())),
    };

    Envelope {
        version: Version::Version1 as i32,
        uid: short!().to_string(),
        ts: Some(now_ts()),
        sender_uid: sender_uid.to_string(),
        body: Some(envelope::Body::Event(Event {
            ev: Some(event::Ev::FeatureAdded(FeatureAdded {
                feature: Some(feature),
            })),
        })),
    }
}

pub fn feature_added_milsymbol(
    sender_uid: &str,
    feature_uid: &str,
    lat: f64,
    lon: f64,
    size: f32,
    sidc: &str,
) -> Envelope {
    let feature = Feature {
        uid: feature_uid.to_string(),
        style: Some(Style {
            rgba: None,
            stroke: 0.0,
            size,
            fill: false,
            fill_rgba: None,
        }),
        pos: Some(ProtoPoint { lat, lon }),
        geom: Some(ProtoGeom::Milsymbol(ProtoMilSymbol {
            sidc: sidc.to_string(),
        })),
    };

    Envelope {
        version: Version::Version1 as i32,
        uid: short!().to_string(),
        ts: Some(now_ts()),
        sender_uid: sender_uid.to_string(),
        body: Some(envelope::Body::Event(Event {
            ev: Some(event::Ev::FeatureAdded(FeatureAdded {
                feature: Some(feature),
            })),
        })),
    }
}
