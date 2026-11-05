import { readFile, writeFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import path from "node:path";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "../../..");
const atlasDirectory = path.join(root, "crates/felrax-core/assets/vehicle_models");
const previewPath = path.resolve(here, "../public/vehicle-models.html");
const markerStart = "<!-- INLINE_VEHICLE_ART_START -->";
const markerEnd = "<!-- INLINE_VEHICLE_ART_END -->";

function innerSvg(svg, filename) {
  const openingEnd = svg.indexOf(">");
  const closingStart = svg.lastIndexOf("</svg>");
  if (openingEnd < 0 || closingStart <= openingEnd) {
    throw new Error(`Invalid vehicle atlas: ${filename}`);
  }
  return svg.slice(openingEnd + 1, closingStart).replaceAll("</g><g id=", "</g>\n<g id=");
}

const [preview, mainAtlas, estonianAtlas] = await Promise.all([
  readFile(previewPath, "utf8"),
  readFile(path.join(atlasDirectory, "vehicles.svg"), "utf8"),
  readFile(path.join(atlasDirectory, "estonian-vehicles.svg"), "utf8"),
]);
const start = preview.indexOf(markerStart);
const end = preview.indexOf(markerEnd, start + markerStart.length);
if (start < 0 || end < 0) {
  throw new Error("Vehicle preview is missing its inline artwork markers");
}

const inlineArtwork = `<svg xmlns="http://www.w3.org/2000/svg" width="0" height="0" aria-hidden="true" style="position:absolute;overflow:hidden"><defs>${innerSvg(mainAtlas, "vehicles.svg")}${innerSvg(estonianAtlas, "estonian-vehicles.svg")}</defs></svg>`;
const output =
  preview.slice(0, start + markerStart.length) +
  inlineArtwork +
  preview.slice(end);
await writeFile(previewPath, output);
