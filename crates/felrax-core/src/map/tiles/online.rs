use super::BaseTile;
use crate::profile::{OnlineMapSource, TileCacheLimit};
use galileo::{
    Color, Messenger,
    error::GalileoError,
    layer::{
        RasterTileLayer,
        raster_tile_layer::RasterTileLayerBuilder,
        vector_tile_layer::{
            VectorTileLayer, VectorTileLayerBuilder,
            style::{
                StyleRule, VectorTileLabelSymbol, VectorTileLineSymbol, VectorTilePolygonSymbol,
                VectorTileStyle, VectorTileSymbol, VtTextStyle,
            },
        },
    },
    render::text::{FontStyle, FontWeight, HorizontalAlignment, VerticalAlignment},
    tile_schema::TileSchemaBuilder,
};
use std::path::Path;

#[cfg(not(target_arch = "wasm32"))]
use super::{decoded_image_cache_limit, http};

#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;

#[cfg(target_arch = "wasm32")]
use galileo::tile_schema::TileIndex;

fn build_raster_tile_layer(
    tile: BaseTile,
    messenger: Option<impl Messenger + 'static>,
    tile_cache_dir: Option<&Path>,
    tile_cache_limit: TileCacheLimit,
) -> Result<RasterTileLayer, GalileoError> {
    #[cfg(target_arch = "wasm32")]
    let _ = (tile_cache_dir, tile_cache_limit);

    #[cfg(not(target_arch = "wasm32"))]
    let mut builder = RasterTileLayerBuilder::new_with_loader(http::HttpTileLoader::new(
        tile,
        tile_cache_dir,
        tile_cache_limit,
    )?);
    #[cfg(target_arch = "wasm32")]
    let mut builder = RasterTileLayerBuilder::new_rest(move |index: &TileIndex| {
        tile.tile_url(index.z as u8, index.x as u32, index.y as u32)
    });

    if matches!(tile, BaseTile::NasaGibsTrueColor | BaseTile::NasaGibsHybrid) {
        let tile_schema = TileSchemaBuilder::web_mercator(0..=9)
            .build()
            .map_err(|error| galileo::error::GalileoError::Configuration(error.to_string()))?;
        builder = builder.with_tile_schema(tile_schema);
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        builder = builder.with_image_cache_limit_bytes(decoded_image_cache_limit());
    }

    if let Some(messenger) = messenger {
        builder = builder.with_messenger(messenger);
    }

    let mut layer = builder.build()?;
    layer.set_fade_in_duration(web_time::Duration::ZERO);

    Ok(layer)
}

fn build_openfreemap_layer(
    messenger: Option<impl Messenger + 'static>,
    tile_cache_dir: Option<&Path>,
    tile_cache_limit: TileCacheLimit,
    transparent_background: bool,
) -> Result<VectorTileLayer, GalileoError> {
    crate::text::init_fonts();

    #[cfg(target_arch = "wasm32")]
    let _ = (tile_cache_dir, tile_cache_limit);

    let tile_schema = TileSchemaBuilder::web_mercator(0..=14)
        .rect_tile_size(512)
        .build()
        .map_err(|error| galileo::error::GalileoError::Configuration(error.to_string()))?;
    #[cfg(not(target_arch = "wasm32"))]
    let builder = {
        use crate::map::vector_tiles::MapTileProcessor;
        use galileo::layer::vector_tile_layer::tile_provider::VectorTileProvider;
        let loader =
            http::HttpTileLoader::new(BaseTile::OpenFreeMap, tile_cache_dir, tile_cache_limit)?;
        let provider = VectorTileProvider::new(
            Arc::new(loader),
            Arc::new(MapTileProcessor::new(tile_schema.clone())),
        );
        VectorTileLayerBuilder::new_with_provider(provider)
    };
    #[cfg(target_arch = "wasm32")]
    let builder = VectorTileLayerBuilder::new_rest(|index: &TileIndex| {
        BaseTile::OpenFreeMap.tile_url(index.z as u8, index.x as u32, index.y as u32)
    });
    let mut builder = builder
        .with_tile_schema(tile_schema)
        .with_style(openfreemap_style(transparent_background))
        .with_fade_in_duration(web_time::Duration::ZERO);

    if let Some(messenger) = messenger {
        builder = builder.with_messenger(messenger);
    }

    builder.build()
}

pub(in crate::map) fn openfreemap_style(transparent_background: bool) -> VectorTileStyle {
    let mut rules = Vec::new();

    if !transparent_background {
        rules.extend([
            polygon_rule("landcover", "#FFFFFF"),
            polygon_rule("landuse", "#FFFFFF"),
            polygon_rule("water", "#FBFCFE"),
            polygon_rule("building", "#F1F3F6"),
            line_rule("boundary", "#929BA6", 1.0),
            line_rule("waterway", "#CDD5DE", 1.2),
            line_rule("transportation", "#ABB4BF", 3.0),
            line_rule("transportation", "#FFFFFF", 1.8),
        ]);
    } else {
        rules.extend([
            line_rule("boundary", "#191C20", 3.0),
            line_rule("boundary", "#FFFFFF", 1.4),
            line_rule("waterway", "#14212B", 3.0),
            line_rule("waterway", "#94D9F1", 1.6),
            line_rule("transportation", "#151719", 4.0),
            line_rule("transportation", "#FFFDF3", 2.1),
        ]);
    }

    rules.push(place_label_rule(transparent_background));

    VectorTileStyle {
        rules,
        background: if transparent_background {
            Color::TRANSPARENT.into()
        } else {
            Color::from_hex("#FFFFFF").into()
        },
    }
}

pub(super) fn polygon_rule(layer: &str, color: &'static str) -> StyleRule {
    StyleRule {
        layer_name: Some(layer.to_owned()),
        max_resolution: None,
        min_resolution: None,
        filter: None,
        symbol: VectorTileSymbol::Polygon(VectorTilePolygonSymbol {
            fill_color: Color::from_hex(color).into(),
        }),
    }
}

pub(super) fn line_rule(layer: &str, color: &'static str, width: f64) -> StyleRule {
    StyleRule {
        layer_name: Some(layer.to_owned()),
        max_resolution: None,
        min_resolution: None,
        filter: None,
        symbol: VectorTileSymbol::Line(VectorTileLineSymbol {
            width: width.into(),
            stroke_color: Color::from_hex(color).into(),
            dasharray: None,
        }),
    }
}

fn place_label_rule(transparent_background: bool) -> StyleRule {
    StyleRule {
        layer_name: Some("place".to_owned()),
        max_resolution: None,
        min_resolution: None,
        filter: None,
        symbol: VectorTileSymbol::Label(VectorTileLabelSymbol {
            pattern: "{name}".to_owned(),
            text_style: VtTextStyle {
                font_family: vec!["Noto Sans".to_owned()],
                font_size: 12.0.into(),
                font_color: if transparent_background {
                    Color::WHITE.into()
                } else {
                    Color::from_hex("#30343A").into()
                },
                horizontal_alignment: HorizontalAlignment::Center,
                vertical_alignment: VerticalAlignment::Middle,
                weight: FontWeight::default(),
                style: FontStyle::default(),
                outline_width: 1.5.into(),
                outline_color: if transparent_background {
                    Color::from_hex("#101418").into()
                } else {
                    Color::WHITE.into()
                },
            },
        }),
    }
}

pub fn switch_base_layer(
    map_state: &mut galileo_egui::EguiMapState,
    tile: BaseTile,
    previous_layer_count: usize,
    tile_cache_dir: Option<&std::path::Path>,
    tile_cache_limit: TileCacheLimit,
    custom: Option<&OnlineMapSource>,
) -> Result<BaseTile, GalileoError> {
    enum NewBaseLayers {
        Raster(RasterTileLayer),
        Vector(VectorTileLayer),
        Hybrid(RasterTileLayer, VectorTileLayer),
        #[cfg(not(target_arch = "wasm32"))]
        Overlay(VectorTileLayer, RasterTileLayer),
    }

    let new_layers = match tile {
        BaseTile::Custom(id) | BaseTile::CustomOverlay(id) => {
            let source = custom.filter(|source| source.id == id).ok_or_else(|| {
                galileo::error::GalileoError::Configuration(
                    "The saved server map is missing. Select another source.".into(),
                )
            })?;
            source
                .validate()
                .map_err(galileo::error::GalileoError::Configuration)?;
            if source.needs_configuration() {
                return Err(galileo::error::GalileoError::Configuration(
                    "Add your API key in the map source editor before using this source.".into(),
                ));
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                let min = source.layers.iter().map(|l| l.min_zoom).min().unwrap_or(0);
                let max = source.layers.iter().map(|l| l.max_zoom).max().unwrap_or(18);
                let size = source.layers[0].tile_size;
                let schema = TileSchemaBuilder::web_mercator(min as u32..=max as u32)
                    .rect_tile_size(size)
                    .build()
                    .map_err(|e| galileo::error::GalileoError::Configuration(e.to_string()))?;
                let mut layer = RasterTileLayerBuilder::new_with_loader(
                    http::HttpTileLoader::custom(source.clone(), tile_cache_dir, tile_cache_limit)?,
                )
                .with_tile_schema(schema)
                .with_image_cache_limit_bytes(decoded_image_cache_limit())
                .with_messenger(map_state.messenger())
                .build()?;
                layer.set_fade_in_duration(web_time::Duration::ZERO);
                if matches!(tile, BaseTile::CustomOverlay(_)) {
                    NewBaseLayers::Overlay(
                        build_openfreemap_layer(
                            Some(map_state.messenger()),
                            tile_cache_dir,
                            tile_cache_limit,
                            false,
                        )?,
                        layer,
                    )
                } else {
                    NewBaseLayers::Raster(layer)
                }
            }
            #[cfg(target_arch = "wasm32")]
            {
                return Err(galileo::error::GalileoError::Configuration(
                    "Imported server maps are available in the native app.".into(),
                ));
            }
        }

        BaseTile::OpenFreeMap => NewBaseLayers::Vector(build_openfreemap_layer(
            Some(map_state.messenger()),
            tile_cache_dir,
            tile_cache_limit,
            false,
        )?),
        BaseTile::NasaGibsHybrid => NewBaseLayers::Hybrid(
            build_raster_tile_layer(
                BaseTile::NasaGibsTrueColor,
                Some(map_state.messenger()),
                tile_cache_dir,
                tile_cache_limit,
            )?,
            build_openfreemap_layer(
                Some(map_state.messenger()),
                tile_cache_dir,
                tile_cache_limit,
                true,
            )?,
        ),
        _ => NewBaseLayers::Raster(build_raster_tile_layer(
            tile,
            Some(map_state.messenger()),
            tile_cache_dir,
            tile_cache_limit,
        )?),
    };

    {
        let mut map = map_state.map_mut();
        let layers = map.layers_mut();

        super::remove_base_layers(layers, previous_layer_count);

        match new_layers {
            NewBaseLayers::Raster(layer) => {
                layers.insert(0, layer);
            }
            NewBaseLayers::Vector(layer) => {
                layers.insert(0, layer);
            }
            #[cfg(not(target_arch = "wasm32"))]
            NewBaseLayers::Overlay(vector, raster) => {
                layers.insert(0, vector);
                layers.insert(1, raster);
            }
            NewBaseLayers::Hybrid(raster, vector) => {
                layers.insert(0, raster);
                layers.insert(1, vector);
            }
        }

        #[cfg(not(target_arch = "wasm32"))]
        crate::map::terrain_scene::refresh_terrain_imagery(&mut map);
        map.redraw();
    }

    map_state.request_redraw();

    Ok(tile)
}
