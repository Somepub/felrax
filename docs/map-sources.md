# Online and local map sources

Open **Map Tiles → Online** in the desktop or Android app.

- **Import XML / ZIP / TileJSON** reads an ATAK/MOBAC XML file, an ATAK-Maps ZIP package, or raster TileJSON.
- **Load source list** downloads one of those files from an HTTP or HTTPS URL. Use a direct file/download URL rather than a GitHub repository page.
- **Add online map** configures your own public or LAN tile service.

An import preview lists the usable maps and any skipped files. Choose which maps to save, then select **Import selected**. Existing saved sources with the same name are updated; configured API-key URLs are retained when a package contains placeholders. Importing a new source does not select it automatically; select its tile card alongside the built-in maps afterward.

The settings button on each added tile card changes the name, attribution, cache duration, and individual layers. API-key placeholders in imported URLs need to be replaced with your own authorized values. URLs, including query parameters, are saved with the profile. **Remove map** in the editor removes the source; removing the selected source switches to OpenFreeMap.

## Supported services

| Service | Configuration |
| --- | --- |
| XYZ raster tiles | `https://server/tiles/{z}/{x}/{y}.png` |
| TMS | XYZ template with **invert Y** selected, or a `{-y}` placeholder |
| Bing-style quadkeys | `{q}` or `{quadkey}` |
| Subdomains | `{s}` with a comma-separated server list |
| WMTS | REST/KVP tile URL with `{TileMatrix}`, `{TileRow}`, `{TileCol}` or `{z}`, `{y}`, `{x}` |
| ArcGIS cached maps | `https://server/arcgis/rest/services/map/MapServer/tile/{z}/{y}/{x}` |
| WMS | Service URL, layer names, version 1.1.1/1.3.0, PNG/JPEG, and EPSG:3857, EPSG:4326, or CRS:84 |
| Raster TileJSON | A JSON document containing a raster `tiles` array; relative tile URLs are resolved when importing from a URL |

Both ATAK `{$z}` syntax and common `{z}` syntax work. XYZ grids use Web Mercator. WMS geographic tiles are resampled into Web Mercator, with the correct latitude/longitude axis order for WMS 1.3.0.

ATAK composite maps preserve their layer order and opacity. ZIP entries under `GRG/` or `overlays/` are marked as overlays and shown over OpenFreeMap. A standalone XML overlay can be marked with **Show over OpenFreeMap** in Edit.

LAN services can use HTTP, for example `http://192.168.1.10:8080/{z}/{x}/{y}.png`. HTTPS services require a trusted certificate. Map source imports do not grant imagery rights or change a provider's attribution, access, or caching terms. This feature does not execute scripts or decrypt `.xmle` files. Vector TileJSON, MapLibre style JSON, and automatic WMS/WMTS capabilities discovery are not supported by the raster importer.

## Caching and offline use

Viewed raster tiles are cached within the configured cache limit. Saved copies can be used if a refresh fails. Standard OpenStreetMap tiles retain the seven-day minimum cache period. Server maps are refreshed according to their configured cache duration.

A cache is not a downloaded region. Use **Map Tiles → Offline** with an MBTiles or PMTiles file when you need dependable offline coverage. Native apps support raster tiles and MVT vector tiles in both formats. The browser supports raster MBTiles up to 128 MiB and raster or MVT PMTiles up to 4 GiB; larger browser PMTiles are read by range from encrypted IndexedDB chunks, subject to the browser's storage quota. XYZ folder import is temporarily unavailable. OpenMapTiles layers use the street-map style; custom vector layers use fallback polygon, line, and point styling. Archives only provide their stored region and zoom levels.
