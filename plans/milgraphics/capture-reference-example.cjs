#!/usr/bin/env node
// Run the pinned reference's paint and SVG emission code for the neutral example.
// The reference checkout is never modified.
const fs = require("node:fs");
const path = require("node:path");
const crypto = require("node:crypto");
const Module = require("node:module");

const [rootArg, fixtureArg, outputArg] = process.argv.slice(2);
if (!rootArg || !fixtureArg || !outputArg) {
  throw new Error("Usage: capture-reference-example.cjs BUILT_REFERENCE FIXTURE.json OUTPUT.svg");
}
const root = path.resolve(rootArg);
const filename = path.join(root, "scripts/gen-catalog-svgs.js");
let source = fs.readFileSync(filename, "utf8");
const hash = crypto.createHash("sha256").update(source).digest("hex");
if (hash !== "dbfab6f28aef537059e7fb6f9c9e159efcffa6bede62b305d0c1fc483b108c6d") {
  throw new Error("Reference capture script differs from the pinned revision");
}
const fixture = JSON.parse(fs.readFileSync(fixtureArg, "utf8"));
const examples = {
  PhaseLine: ["GFGPGLP-------X", "LineString"],
  AssemblyArea: ["GFGPGAA-------X", "Polygon"],
  Control: ["TG:Control", "Point"]
};
if (!examples[fixture.name] || examples[fixture.name][0] !== fixture.sidc ||
    examples[fixture.name][1] !== fixture.geometry) {
  throw new Error("Unknown example fixture");
}
const main = source.indexOf("// ── Main ─");
if (main < 0) throw new Error("Reference entry point not found");
source = source.slice(0, main)
  .replace("const baseGeom = makeBase(name);", "const baseGeom = fixtureGeometry;")
  .replace("const props = Object.assign({name}, amplifiersFor(name, drop));",
    'const props = {name, ...(fixture.radius ? {radius: fixture.radius} : {})};');
source += `
const fixture = ${JSON.stringify(fixture)};
const radius = 6378137;
const coordinates = fixture.points.map(([x, y]) => [
    x / radius * 180 / Math.PI,
    Math.atan(Math.sinh(y / radius)) * 180 / Math.PI
  ]);
const fixtureGeometry = {
  type: fixture.geometry,
  coordinates: fixture.geometry === "Point" ? coordinates[0] :
    fixture.geometry === "Polygon" ? [[...coordinates, coordinates[0]]] : coordinates
};
const {paints} = paintsFor(fixture.name, fixture.resolution, []);
const toPx = ([x, y]) => [
  (x - fixture.center[0]) / fixture.resolution + fixture.width / 2,
  (fixture.center[1] - y) / fixture.resolution + fixture.height / 2
];
const {body, defs} = emitPaints(paints, toPx);
if (!body.length) throw new Error("Reference produced no marks");
const svg = '<svg xmlns="http://www.w3.org/2000/svg" width="' + fixture.width +
  '" height="' + fixture.height + '" viewBox="0 0 ' + fixture.width + ' ' + fixture.height + '">' +
  (defs.length ? '<defs>' + defs.join("") + '</defs>' : '') + body.join("") + '</svg>';
fs.writeFileSync(${JSON.stringify(path.resolve(outputArg))}, svg);
`;
const compiled = new Module(filename, module);
compiled.filename = filename;
compiled.paths = Module._nodeModulePaths(path.dirname(filename));
compiled._compile(source, filename);
