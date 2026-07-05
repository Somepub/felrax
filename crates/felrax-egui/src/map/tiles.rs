use crate::UiError;
use galileo::Messenger;
use galileo::layer::RasterTileLayer;
use galileo::layer::raster_tile_layer::RasterTileLayerBuilder;
use galileo::tile_schema::TileIndex;
use log::debug;
use std::fmt;
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BaseTile {
    Osm,

    GoogleRoadmapStandard,
    GoogleRoadmapAlt,
    GoogleRoadmapNoPoi,
    GoogleSatelliteOnly,
    GoogleHybrid,
    GoogleTerrain,

    BingMaps,
    BingSatellite,
    BingHybrid,

    EsriClarity,
    EsriNatGeoWorld,
    EsriUsaTopoMaps,
    EsriWorldTopo,

    UsgsBasemap,
    UsgsImageryOnly,
    UsgsImageryTopo,
    UsgsShadedRelief,

    NaipUsdaConusPrime,

    OpenTopoMap,
    MtbMapCzEurope,
    MichelinOsm,
    CycleOsm,

    OpenSeaMapBaseChart,
    OpenSeaMapSeamarks,

    PolandOrtofotoStd,

    BasemapDeRasterFarbe,
    BasemapDeRasterGrau,

    CanadaTransportation,
    CanadaToporama,

    GrgGoogleRoadOnlyOverlay,
    GrgGoogleTerrainShadingOverlay,
    GrgWaymarkedTrailsCycleRoutesOverlay,

    FemaNfhlFloodHazardZones,
}

#[derive(Clone, Copy, Debug)]
enum TileEndpoint {
    Xyz {
        template: &'static str,
        server_parts: &'static [&'static str],
    },
    QuadKey {
        template: &'static str,
    },
    Wms {
        base_url: &'static str,
        version: &'static str,
        layers: &'static str,
        crs: &'static str,
        format: &'static str,
        transparent: bool,
        extra_params: &'static str,
    },
}

impl BaseTile {
    fn endpoint(self) -> Option<TileEndpoint> {
        match self {
            BaseTile::Osm => None,

            BaseTile::GoogleRoadmapStandard => {
                Some(xyz("https://mt1.google.com/vt/lyrs=m&x={$x}&y={$y}&z={$z}"))
            }
            BaseTile::GoogleRoadmapAlt => {
                Some(xyz("https://mt1.google.com/vt/lyrs=r&x={$x}&y={$y}&z={$z}"))
            }
            BaseTile::GoogleRoadmapNoPoi => Some(xyz(
                "https://mt1.google.com/vt/lyrs=m&x={$x}&y={$y}&z={$z}&s=Gal&apistyle=s.t%3A2%7Cs.e%3Al%7Cp.v%3Aoff",
            )),
            BaseTile::GoogleSatelliteOnly => {
                Some(xyz("https://mt1.google.com/vt/lyrs=s&x={$x}&y={$y}&z={$z}"))
            }
            BaseTile::GoogleHybrid => {
                Some(xyz("https://mt1.google.com/vt/lyrs=y&x={$x}&y={$y}&z={$z}"))
            }
            BaseTile::GoogleTerrain => {
                Some(xyz("https://mt1.google.com/vt/lyrs=p&x={$x}&y={$y}&z={$z}"))
            }

            BaseTile::BingMaps => Some(quad(
                "https://r0.ortho.tiles.virtualearth.net/tiles/r{$q}.png?g=45",
            )),
            BaseTile::BingSatellite => Some(quad(
                "https://ecn.t2.tiles.virtualearth.net/tiles/a{$q}?g=761&mkt=en-us",
            )),
            BaseTile::BingHybrid => Some(quad(
                "https://ecn.t2.tiles.virtualearth.net/tiles/h{$q}?g=761&mkt=en-us",
            )),

            BaseTile::EsriClarity => Some(xyz(
                "https://clarity.maptiles.arcgis.com/arcgis/rest/services/World_Imagery/MapServer/tile/{$z}/{$y}/{$x}",
            )),
            BaseTile::EsriNatGeoWorld => Some(xyz(
                "https://server.arcgisonline.com/ArcGIS/rest/services/NatGeo_World_Map/MapServer/tile/{$z}/{$y}/{$x}",
            )),
            BaseTile::EsriUsaTopoMaps => Some(xyz(
                "https://server.arcgisonline.com/ArcGIS/rest/services/USA_Topo_Maps/MapServer/tile/{$z}/{$y}/{$x}",
            )),
            BaseTile::EsriWorldTopo => Some(xyz(
                "https://server.arcgisonline.com/ArcGIS/rest/services/World_Topo_Map/MapServer/tile/{$z}/{$y}/{$x}",
            )),

            BaseTile::UsgsBasemap => Some(xyz(
                "https://basemap.nationalmap.gov/ArcGIS/rest/services/USGSTopo/MapServer/tile/{$z}/{$y}/{$x}",
            )),
            BaseTile::UsgsImageryOnly => Some(xyz(
                "https://basemap.nationalmap.gov/ArcGIS/rest/services/USGSImageryOnly/MapServer/tile/{$z}/{$y}/{$x}",
            )),
            BaseTile::UsgsImageryTopo => Some(xyz(
                "https://basemap.nationalmap.gov/ArcGIS/rest/services/USGSImageryTopo/MapServer/tile/{$z}/{$y}/{$x}",
            )),
            BaseTile::UsgsShadedRelief => Some(xyz(
                "https://basemap.nationalmap.gov/arcgis/rest/services/USGSShadedReliefOnly/MapServer/tile/{$z}/{$y}/{$x}",
            )),

            BaseTile::NaipUsdaConusPrime => Some(xyz(
                "https://gis.apfo.usda.gov/arcgis/rest/services/NAIP/USDA_CONUS_PRIME/ImageServer/tile/{$z}/{$y}/{$x}",
            )),

            BaseTile::OpenTopoMap => Some(xyz_parts(
                "https://{$serverpart}.tile.opentopomap.org/{$z}/{$x}/{$y}.png",
                &["a", "b", "c"],
            )),
            BaseTile::MtbMapCzEurope => {
                Some(xyz("http://tile.mtbmap.cz/mtbmap_tiles/{$z}/{$x}/{$y}.png"))
            }
            BaseTile::MichelinOsm => Some(xyz_parts(
                "https://map{$serverpart}.viamichelin.com/map/mapdirect?map=viamichelin&z={$z}&x={$x}&y={$y}&format=png&version=201901161110&layer=background&locale=default&cs=1&protocol=https",
                &["1", "2", "3", "4"],
            )),
            BaseTile::CycleOsm => Some(xyz_parts(
                "https://{$serverpart}.tile-cyclosm.openstreetmap.fr/cyclosm/{$z}/{$x}/{$y}.png",
                &["a", "b", "c"],
            )),

            BaseTile::OpenSeaMapBaseChart => Some(xyz_parts(
                "https://{$serverpart}.openseamap.org/tiles/base/{$z}/{$x}/{$y}.png",
                &["t1", "t2", "t3"],
            )),
            BaseTile::OpenSeaMapSeamarks => Some(xyz_parts(
                "https://{$serverpart}.openseamap.org/seamark/{$z}/{$x}/{$y}.png",
                &["t1", "t2", "t3"],
            )),

            BaseTile::PolandOrtofotoStd => Some(xyz(
                "https://mapy.geoportal.gov.pl/wss/service/PZGIK/ORTO/WMTS/StandardResolution?SERVICE=WMTS&REQUEST=GetTile&VERSION=1.0.0&LAYER=ORTOFOTOMAPA&STYLE=default&TILEMATRIXSET=EPSG:3857&TILEMATRIX={$z}&TILEROW={$y}&TILECOL={$x}&FORMAT=image/jpeg",
            )),

            BaseTile::BasemapDeRasterFarbe => Some(wms(
                "https://sgx.geodatenzentrum.de/wms_basemapde?",
                "1.3.0",
                "de_basemapde_web_raster_farbe",
                "EPSG:3857",
                "image/png",
                false,
                "",
            )),
            BaseTile::BasemapDeRasterGrau => Some(wms(
                "https://sgx.geodatenzentrum.de/wms_basemapde?",
                "1.3.0",
                "de_basemapde_web_raster_grau",
                "EPSG:3857",
                "image/png",
                false,
                "",
            )),

            BaseTile::CanadaTransportation => Some(wms(
                "https://maps.geogratis.gc.ca/wms/CBMT?",
                "1.1.1",
                "CBMT",
                "EPSG:3857",
                "image/jpeg",
                false,
                "",
            )),
            BaseTile::CanadaToporama => Some(wms(
                "https://maps.geogratis.gc.ca/wms/toporama_en?",
                "1.1.1",
                "WMS-Toporama",
                "EPSG:3857",
                "image/jpeg",
                false,
                "",
            )),

            BaseTile::GrgGoogleRoadOnlyOverlay => {
                Some(xyz("https://mt1.google.com/vt/lyrs=h&x={$x}&y={$y}&z={$z}"))
            }
            BaseTile::GrgGoogleTerrainShadingOverlay => {
                Some(xyz("https://mt1.google.com/vt/lyrs=t&x={$x}&y={$y}&z={$z}"))
            }
            BaseTile::GrgWaymarkedTrailsCycleRoutesOverlay => Some(xyz(
                "https://tile.waymarkedtrails.org/cycling/{$z}/{$x}/{$y}.png",
            )),

            BaseTile::FemaNfhlFloodHazardZones => Some(wms(
                "https://hazards.fema.gov:443/arcgis/services/public/NFHLWMS/MapServer/WMSServer?",
                "1.3.0",
                "12",
                "EPSG:4326",
                "image/png",
                true,
                "STYLES=default",
            )),
        }
    }

    fn tile_url(self, z: u8, x: u32, y: u32) -> String {
        match self.endpoint() {
            Some(TileEndpoint::Xyz {
                template,
                server_parts,
            }) => expand_template(template, server_parts, z, x, y),

            Some(TileEndpoint::QuadKey { template }) => template.replace("{$q}", &quadkey(z, x, y)),

            Some(TileEndpoint::Wms {
                base_url,
                version,
                layers,
                crs,
                format,
                transparent,
                extra_params,
            }) => wms_url(
                base_url,
                version,
                layers,
                crs,
                format,
                transparent,
                extra_params,
                z,
                x,
                y,
            ),

            None => {
                format!("https://tile.openstreetmap.org/{z}/{x}/{y}.png")
            }
        }
    }
}

impl fmt::Display for BaseTile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            BaseTile::Osm => "OSM",

            BaseTile::GoogleRoadmapStandard => "Google Roadmap Standard",
            BaseTile::GoogleRoadmapAlt => "Google Roadmap Alt",
            BaseTile::GoogleRoadmapNoPoi => "Google Roadmap No POI",
            BaseTile::GoogleSatelliteOnly => "Google Satellite Only",
            BaseTile::GoogleHybrid => "Google Hybrid",
            BaseTile::GoogleTerrain => "Google Terrain",

            BaseTile::BingMaps => "Bing Maps",
            BaseTile::BingSatellite => "Bing Satellite",
            BaseTile::BingHybrid => "Bing Hybrid",

            BaseTile::EsriClarity => "Esri Clarity",
            BaseTile::EsriNatGeoWorld => "Esri Nat Geo World",
            BaseTile::EsriUsaTopoMaps => "Esri USA Topo Maps",
            BaseTile::EsriWorldTopo => "Esri World Topo",

            BaseTile::UsgsBasemap => "USGS Basemap",
            BaseTile::UsgsImageryOnly => "USGS Imagery Only",
            BaseTile::UsgsImageryTopo => "USGS Imagery Topo",
            BaseTile::UsgsShadedRelief => "USGS Shaded Relief",

            BaseTile::NaipUsdaConusPrime => "NAIP USDA CONUS Prime",

            BaseTile::OpenTopoMap => "OpenTopoMap",
            BaseTile::MtbMapCzEurope => "MTBMap.cz Europe",
            BaseTile::MichelinOsm => "Michelin OSM",
            BaseTile::CycleOsm => "CycleOSM",

            BaseTile::OpenSeaMapBaseChart => "OpenSeaMap Base Chart",
            BaseTile::OpenSeaMapSeamarks => "OpenSeaMap Seamarks",

            BaseTile::PolandOrtofotoStd => "Poland Ortofoto Standard",

            BaseTile::BasemapDeRasterFarbe => "basemap.de Raster Farbe",
            BaseTile::BasemapDeRasterGrau => "basemap.de Raster Grau",

            BaseTile::CanadaTransportation => "Canada Transportation",
            BaseTile::CanadaToporama => "Canada Toporama",

            BaseTile::GrgGoogleRoadOnlyOverlay => "GRG Google Road Only Overlay",
            BaseTile::GrgGoogleTerrainShadingOverlay => "GRG Google Terrain Shading Overlay",
            BaseTile::GrgWaymarkedTrailsCycleRoutesOverlay => {
                "GRG WaymarkedTrails Cycle Routes Overlay"
            }

            BaseTile::FemaNfhlFloodHazardZones => "FEMA NFHL Flood Hazard Zones",
        };

        write!(f, "{s}")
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
            let mut builder = RasterTileLayerBuilder::new_rest(move |&index: &TileIndex| {
                tile.tile_url(index.z as u8, index.x as u32, index.y as u32)
            })
            .with_file_cache_checked(
                tile_cache_dir.expect("tile cache dir required for online tiles"),
            );

            if let Some(messenger) = messenger {
                builder = builder.with_messenger(messenger);
            }

            let mut layer = builder.build()?;
            layer.set_fade_in_duration(web_time::Duration::ZERO);

            Ok(layer)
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

const fn xyz(template: &'static str) -> TileEndpoint {
    TileEndpoint::Xyz {
        template,
        server_parts: &[],
    }
}

const fn xyz_parts(template: &'static str, server_parts: &'static [&'static str]) -> TileEndpoint {
    TileEndpoint::Xyz {
        template,
        server_parts,
    }
}

const fn quad(template: &'static str) -> TileEndpoint {
    TileEndpoint::QuadKey { template }
}

const fn wms(
    base_url: &'static str,
    version: &'static str,
    layers: &'static str,
    crs: &'static str,
    format: &'static str,
    transparent: bool,
    extra_params: &'static str,
) -> TileEndpoint {
    TileEndpoint::Wms {
        base_url,
        version,
        layers,
        crs,
        format,
        transparent,
        extra_params,
    }
}

fn expand_template(template: &str, server_parts: &[&str], z: u8, x: u32, y: u32) -> String {
    let server_part = if server_parts.is_empty() {
        ""
    } else {
        let idx = ((x as usize) + (y as usize) + (z as usize)) % server_parts.len();
        server_parts[idx]
    };

    template
        .replace("{$serverpart}", server_part)
        .replace("{$z}", &z.to_string())
        .replace("{$x}", &x.to_string())
        .replace("{$y}", &y.to_string())
}

fn quadkey(z: u8, x: u32, y: u32) -> String {
    let mut key = String::with_capacity(z as usize);

    for i in (1..=z).rev() {
        let mut digit = 0;
        let mask = 1_u32 << (i - 1);

        if (x & mask) != 0 {
            digit += 1;
        }

        if (y & mask) != 0 {
            digit += 2;
        }

        key.push(char::from(b'0' + digit));
    }

    key
}

fn wms_url(
    base_url: &str,
    version: &str,
    layers: &str,
    crs: &str,
    format: &str,
    transparent: bool,
    extra_params: &str,
    z: u8,
    x: u32,
    y: u32,
) -> String {
    let (min_x, min_y, max_x, max_y) = if version == "1.3.0" && crs == "EPSG:4326" {
        let (west, south, east, north) = tile_bounds_lon_lat(z, x, y);

        // WMS 1.3.0 with EPSG:4326 uses latitude,longitude axis order.
        (south, west, north, east)
    } else if crs == "EPSG:4326" {
        tile_bounds_lon_lat(z, x, y)
    } else {
        tile_bounds_web_mercator(z, x, y)
    };

    let join = if base_url.ends_with('?') || base_url.ends_with('&') {
        ""
    } else {
        "&"
    };

    let crs_key = if version == "1.1.1" { "SRS" } else { "CRS" };
    let transparent = if transparent { "TRUE" } else { "FALSE" };
    let extra = if extra_params.is_empty() {
        String::new()
    } else {
        format!("&{extra_params}")
    };

    format!(
        "{base_url}{join}SERVICE=WMS&REQUEST=GetMap&VERSION={version}&LAYERS={layers}&STYLES=&FORMAT={format}&TRANSPARENT={transparent}&WIDTH=256&HEIGHT=256&{crs_key}={crs}&BBOX={min_x},{min_y},{max_x},{max_y}{extra}"
    )
}

fn tile_bounds_lon_lat(z: u8, x: u32, y: u32) -> (f64, f64, f64, f64) {
    fn lon(x: f64, n: f64) -> f64 {
        x / n * 360.0 - 180.0
    }

    fn lat(y: f64, n: f64) -> f64 {
        let v = std::f64::consts::PI * (1.0 - 2.0 * y / n);
        v.sinh().atan().to_degrees()
    }

    let n = 2_f64.powi(i32::from(z));

    let west = lon(f64::from(x), n);
    let east = lon(f64::from(x + 1), n);
    let north = lat(f64::from(y), n);
    let south = lat(f64::from(y + 1), n);

    (west, south, east, north)
}

fn tile_bounds_web_mercator(z: u8, x: u32, y: u32) -> (f64, f64, f64, f64) {
    const ORIGIN_SHIFT: f64 = 20_037_508.342_789_244;

    let n = 2_f64.powi(i32::from(z));
    let tile_size = (ORIGIN_SHIFT * 2.0) / n;

    let min_x = -ORIGIN_SHIFT + f64::from(x) * tile_size;
    let max_x = -ORIGIN_SHIFT + f64::from(x + 1) * tile_size;
    let max_y = ORIGIN_SHIFT - f64::from(y) * tile_size;
    let min_y = ORIGIN_SHIFT - f64::from(y + 1) * tile_size;

    (min_x, min_y, max_x, max_y)
}
