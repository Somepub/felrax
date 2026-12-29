# 3D map preview

The native map can stream terrain, buildings and vegetation around the current
view. The scene uses Web Mercator and is available on desktop and Android.
WebAssembly does not load the terrain scene.

## Try Tallinn

From the workspace root, run

```sh
FELRAX_DATA_DIR="$(mktemp -d)" FELRAX_3D_PREVIEW=1 \
  FELRAX_3D_DRONE_PREVIEW=1 FELRAX_3D_OVERLAY_PREVIEW=1 \
  cargo run -p felrax-desktop
```

This opens Tallinn with a synthetic civilian quadrotor and a cyan line with
yellow markers. The line and markers exercise terrain-aligned feature layers.
Use a separate data directory for the preview. If another desktop instance is
running, close it first or use a separate user session.
Set `FELRAX_3D_PREVIEW_PNG` to an absolute file path to capture the app
viewport after 25 seconds.

The map's 2D/3D menu controls terrain, buildings and vegetation. Drag to pan,
right-drag to rotate or tilt, and use the wheel to zoom. Terrain is streamed at
local scales. The drone and overlay environment variables are optional.
Turning terrain off also returns map picking and feature placement to the plane.

## Data and rendering

- Elevation comes from [Mapzen Terrain Tiles](https://registry.opendata.aws/terrain-tiles/)
  in Terrarium format. Heights are converted to Web Mercator map units.
  A missing elevation tile uses a flat surface.
- Ground imagery uses the selected raster layer, including local raster
  archives. Lower-resolution parent tiles are cropped to the terrain tile.
  Vector base maps retain their existing styles and are draped over the
  terrain. Raster overlays are composited on the terrain.
- Buildings and forest areas come from [OpenFreeMap](https://openfreemap.org/)
  vector tiles using the [OpenMapTiles schema](https://openmaptiles.org/docs/schema/).
  Buildings without height information use a default height. Trees are placed
  procedurally inside mapped forest polygons.
- The scene batches visible tiles and models into a shared depth pass. Tile
  requests are bounded and cancelled when they leave the view. GPU uploads
  are spread across frames. Buildings load from zoom 13 and trees from zoom 14.
  Android uses smaller tile and tree limits. Scene data is cached separately
  with a 256 MiB budget. Uncached elevation and model data require network
  access even with a local basemap. Terrain skirts cover small tile-edge gaps.

Two-dimensional feature bundles sample the terrain surface, including line
vertices and marker anchors. Long triangles are subdivided within a bounded
budget. Explicit 3D features retain their elevations. Picking intersects the
available terrain surface; areas without terrain use the map plane. Ordinary
feature overlays are drawn over the scene and do not provide building
occlusion.

Galileo exposes indexed scene models, static glTF/GLB triangle loading and pose
tracks. glTF textures, skinning and animation channels are not imported.
The quadrotor uses procedural geometry and an exaggerated display size.
Its path is synthetic and does not model flight dynamics.

The renderer stays in Galileo so the existing Felrax map and egui integration
can share it. [gpui-maps](https://github.com/swatmobility/gpui-maps) informed
the map scene design. [drone-rust](https://github.com/LucaDeltort/drone-rust)
was reviewed for the drone demo. Neither project is a runtime dependency.

## Verification

Run the deterministic tests with

```sh
cargo test --offline -p felrax-core --lib map::terrain_scene
CARGO_TARGET_DIR="$PWD/target" cargo test --offline --manifest-path galileo/Cargo.toml -p galileo --lib
```

The following checks require network access or a GPU/software Vulkan adapter

```sh
FELRAX_SCENE_PREVIEW_PNG="$PWD/target/tallinn-terrain.png" \
  cargo test --offline -p felrax-core --lib map::terrain_scene -- --include-ignored --nocapture
CARGO_TARGET_DIR="$PWD/target" cargo test --offline --manifest-path galileo/Cargo.toml -p galileo --test globe_render -- --ignored
```

The Tallinn fixture covers one tile. The desktop preview exercises live,
view-dependent loading. Fixture timing does not establish full-map frame rates.
Tile boundaries, building heights and forest coverage depend on upstream data.
