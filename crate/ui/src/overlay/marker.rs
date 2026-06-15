use eframe::egui::Color32;
use felrax_core::device::Device;
use felrax_core::felrax_message::feature::Geom as ProtoGeom;
use felrax_core::felrax_message::{
    Dot, Envelope, Event, Feature, FeatureAdded, MilSymbol as ProtoMilSymbol, Point as ProtoPoint,
    Rgba as ProtoRgba, Style, Version, envelope, event,
};
use felrax_core::group;
use felrax_core::milsymbol::{MilSymbol, MilSymbolOptions, TextFields};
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

use crate::components::milsymbol::milsymbol_builder::MilSymbolBuilderState;
use crate::overlay::layer::LayerManager;
use crate::overlay::{ShapeFeature, ShapeStyle, screen_points_to_symbol_diameter_px};
use crate::util::{time::now_ts, usvg_fontdb};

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
    pub sidc: Option<String>,
    pub milsymbol_builder: Option<MilSymbolBuilderState>,
}

pub type MarkerMetaHandle = Arc<RwLock<MarkerMeta>>;

pub fn rasterize_svg(svg: &str, width: u32, height: u32) -> Option<Arc<DecodedImage>> {
    let mut opt = resvg::usvg::Options::default();
    opt.fontdb = usvg_fontdb();

    let tree = resvg::usvg::Tree::from_str(svg, &opt).ok()?;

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

fn opt(s: &str) -> Option<String> {
    if s.is_empty() {
        None
    } else {
        Some(s.to_string())
    }
}

fn text_fields_from_builder(b: &MilSymbolBuilderState) -> TextFields {
    TextFields {
        quantity: opt(&b.text.quantity),
        reinforced_reduced: opt(&b.text.reinforced_reduced),
        staff_comments: opt(&b.text.staff_comments),
        additional_information: opt(&b.text.additional_information),
        evaluation_rating: opt(&b.text.evaluation_rating),
        combat_effectiveness: opt(&b.text.combat_effectiveness),
        signature_equipment: opt(&b.text.signature_equipment),
        higher_formation: opt(&b.text.higher_formation),
        hostile: opt(&b.text.hostile),
        iff_sif: opt(&b.text.iff_sif),
        sigint: opt(&b.text.sigint),
        unique_designation: opt(&b.text.unique_designation),
        type_: opt(&b.text.type_),
        dtg: opt(&b.text.dtg),
        altitude_depth: opt(&b.text.altitude_depth),
        location: opt(&b.text.location),
        speed: opt(&b.text.speed),
        special_headquarters: opt(&b.text.special_headquarters),
        platform_type: opt(&b.text.platform_type),
        equipment_teardown_time: opt(&b.text.equipment_teardown_time),
        common_identifier: opt(&b.text.common_identifier),
        auxiliary_equipment_indicator: opt(&b.text.auxiliary_equipment_indicator),
        headquarters_element: opt(&b.text.headquarters_element),
        installation_composition: opt(&b.text.installation_composition),
        guarded_unit: opt(&b.text.guarded_unit),
        special_designator: opt(&b.text.special_designator),
    }
}

pub fn create_marker_handler(
    marker_meta: Arc<RwLock<MarkerMeta>>,
    layer_manager: LayerManager,
    plugin_bus: Option<Arc<PluginBus>>,
    self_placed: Option<crate::overlay::SelfPlacedHandle>,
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
                let size = screen_points_to_symbol_diameter_px(map, 10.0);
                let radius_px = size * 0.5;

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
                    let device = bus.device();

                    let groups = device.active_send_groups();
                    if !groups.is_empty() {
                        let uid = dot_id.uuid_string();
                        if let Some(ref sp) = self_placed {
                            sp.write().insert(dot_id, uid.clone());
                        }
                        for group_id in groups {
                            let env = feature_added_point(
                                &device.uid,
                                &uid,
                                position.x(),
                                position.y(),
                                size,
                                meta.color,
                                group_id,
                            );
                            bus.publish_event(env);
                        }
                    }
                }

                map.redraw();

                EventPropagation::Stop
            }

            MarkerMode::MilSymbol => {
                let Some(ref sidc) = meta.sidc else {
                    return EventPropagation::Stop;
                };

                let size = screen_points_to_symbol_diameter_px(map, 19.0) as f64;
                let text_fields = meta
                    .milsymbol_builder
                    .as_ref()
                    .map(text_fields_from_builder)
                    .unwrap_or_default();

                let (text_outline_color, text_outline_width) = ("white".to_string(), 12.0_f64);
                #[cfg(target_os = "android")]
                let (text_outline_color, text_outline_width) = ("white".to_string(), 6.0_f64);

                let opts = MilSymbolOptions {
                    size,
                    text_fields,
                    text_outline_color: text_outline_color,
                    text_outline_width: text_outline_width,
                    ..Default::default()
                };
                let sym = MilSymbol::with_options(sidc, opts);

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
                    let device = bus.device();

                    let groups = device.active_send_groups();
                    if !groups.is_empty() {
                        let uid = marker_id.uuid_string();
                        if let Some(ref sp) = self_placed {
                            sp.write().insert(marker_id, uid.clone());
                        }
                        for group_id in groups {
                            let env = feature_added_milsymbol(
                                &device.uid,
                                &uid,
                                position.x(),
                                position.y(),
                                19.0f32,
                                sidc,
                                group_id,
                            );
                            bus.publish_event(env);
                        }
                    }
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
    group_uid: u32,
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
        group: group_uid,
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
    group_uid: u32,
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
        group: group_uid,
        body: Some(envelope::Body::Event(Event {
            ev: Some(event::Ev::FeatureAdded(FeatureAdded {
                feature: Some(feature),
            })),
        })),
    }
}
