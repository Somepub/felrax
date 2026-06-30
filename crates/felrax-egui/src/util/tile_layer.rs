use std::fmt;
use std::path::Path;

use galileo::Messenger;
use galileo::layer::RasterTileLayer;
use galileo::layer::data_provider::remove_parameters_modifier;
use galileo::layer::raster_tile_layer::RasterTileLayerBuilder;
use galileo::tile_schema::TileIndex;
use log::debug;

use crate::UiError;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BaseTile {
    Osm,
    Streets,
    Winter,
    Satellite,
    SatelliteHybrid,
    Topo,
}

impl BaseTile {
    pub fn id(&self) -> Option<&str> {
        match self {
            BaseTile::Osm => None,
            BaseTile::Streets => Some("streets-v4"),
            BaseTile::Winter => Some("winter-v4"),
            BaseTile::Satellite => Some("satellite"),
            BaseTile::SatelliteHybrid => Some("hybrid-v4"),
            BaseTile::Topo => Some("topo-v4"),
        }
    }
}

impl fmt::Display for BaseTile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            BaseTile::Osm => "OSM",
            BaseTile::Streets => "Streets",
            BaseTile::Winter => "Winter",
            BaseTile::Satellite => "Satellite",
            BaseTile::SatelliteHybrid => "Satellite Hybrid",
            BaseTile::Topo => "Topo",
        };
        write!(f, "{}", s)
    }
}

pub fn build_tile_layer(
    tile: BaseTile,
    messenger: Option<impl Messenger + 'static>,
    tile_cache_dir: Option<&Path>,
) -> Result<RasterTileLayer, UiError> {
    match tile {
        BaseTile::Osm => {
            let mut layer = RasterTileLayerBuilder::new_osm()
                .with_file_cache_checked(tile_cache_dir.expect("tile cache dir required for OSM"))
                .build()?;

            layer.set_fade_in_duration(web_time::Duration::ZERO);
            Ok(layer)
        }

        _ => {
            //let api_key = std::option_env!("VT_API_KEY").expect("VT_API_KEY not set");
            // yolo idc
            let api_key = "rSw9lsSsIsVdR7ZzhvdF";
            let tile_id = tile.id().unwrap().to_owned();

            let mut builder = RasterTileLayerBuilder::new_rest(move |&index: &TileIndex| {
                format!(
                    "https://api.maptiler.com/maps/{tile_id}/{z}/{x}/{y}.png?key={api_key}",
                    z = index.z,
                    x = index.x,
                    y = index.y
                )
            })
            .with_file_cache_modifier_checked(
                tile_cache_dir.expect("tile cache dir required for OSM"),
                Box::new(remove_parameters_modifier),
            );

            if let Some(messenger) = messenger {
                builder = builder.with_messenger(messenger);
            }

            builder.build().map_err(Into::into)
        }
    }
}

pub fn switch_base_layer(
    map_state: &mut galileo_egui::EguiMapState,
    tile: BaseTile,
    tile_cache_dir: Option<&std::path::Path>,
) -> Result<BaseTile, UiError> {
    debug!("Switching base start");

    let layer = build_tile_layer(tile, Some(map_state.messenger()), tile_cache_dir)?;

    debug!("Switched base layer to {:?}", tile);

    {
        let mut map = map_state.map_mut();

        debug!("Removing old base layer");

        let layers = map.layers_mut();

        debug!("Layer count: {}", layers.len());

        if !layers.is_empty() {
            debug!("Removing layer at index 0");
            layers.remove(0);
        }

        debug!("Inserting new layer at index 0");
        layers.insert(0, layer);

        debug!("Layer count: {}", layers.len());

        map.redraw();
    }

    map_state.request_redraw();

    debug!("Switching base end");

    Ok(tile)
}
