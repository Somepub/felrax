#!/usr/bin/env node
// Capture the pinned reference's own sample geometries without changing its checkout.
const fs = require("node:fs");
const path = require("node:path");
const crypto = require("node:crypto");
const Module = require("node:module");

const [rootArg, outputArg, factorArg, variant] = process.argv.slice(2);
if (!rootArg || !outputArg) {
  throw new Error("Usage: capture-reference-catalog.cjs BUILT_REFERENCE OUTPUT_DIRECTORY");
}
const root = path.resolve(rootArg);
const output = path.resolve(outputArg);
const factor = factorArg === undefined ? 1 : Number(factorArg);
if (!Number.isFinite(factor) || factor <= 0) throw new Error('Invalid resolution factor');
if (variant && variant !== 'deformed') throw new Error('Unknown fixture variant');
const filename = path.join(root, "scripts/gen-catalog-svgs.js");
let source = fs.readFileSync(filename, "utf8");
const hash = crypto.createHash("sha256").update(source).digest("hex");
if (hash !== "dbfab6f28aef537059e7fb6f9c9e159efcffa6bede62b305d0c1fc483b108c6d") {
  throw new Error("Reference capture script differs from the pinned revision");
}
const main = source.indexOf("// ── Main ─");
const props = "const props = Object.assign({name}, amplifiersFor(name, drop));";
if (main < 0 || !source.slice(0, main).includes(props)) {
  throw new Error("Reference capture entry point changed");
}
// Use geometry and default marks without the catalog's optional example annotations.
source = source.slice(0, main).replace(props, "const props = {name, radius: 30600};");
const painter = 'function paintsFor(name, resolution, drop) {';
const baseLine = 'const baseGeom = makeBase(name);';
if (!source.includes(painter) || !source.includes(baseLine)) throw new Error('Reference painter changed');
source = source.replace(painter, 'function paintsFor(name, resolution, drop, baseOverride) {')
  .replace(baseLine, 'const baseGeom = baseOverride || makeBase(name);');
source += "\nmodule.exports = {makeBase, project, paintsFor, emitPaints, listTacticalGraphicNames};";
const compiled = new Module(filename, module);
compiled.filename = filename;
compiled.paths = Module._nodeModulePaths(path.dirname(filename));
compiled._compile(source, filename);
const reference = compiled.exports;

function deformBase(geom) {
  if (geom.type === 'Point') return undefined;
  const projected = reference.project(geom);
  const points = geom.type === 'Polygon' ? projected.coordinates[0] : projected.coordinates;
  const unique = points.length > 1 && points[0][0] === points.at(-1)[0] &&
    points[0][1] === points.at(-1)[1] ? points.slice(0, -1) : points;
  const xs = unique.map(p => p[0]), ys = unique.map(p => p[1]);
  const cx = (Math.min(...xs) + Math.max(...xs)) / 2;
  const cy = (Math.min(...ys) + Math.max(...ys)) / 2;
  const span = Math.max(Math.max(...xs) - Math.min(...xs), Math.max(...ys) - Math.min(...ys));
  const angle = 0.37, cos = Math.cos(angle), sin = Math.sin(angle), radius = 0.055 * span;
  const toGeographic = ([x, y]) => [x / 6378137 * 180 / Math.PI,
    Math.atan(Math.sinh(y / 6378137)) * 180 / Math.PI];
  const changed = unique.map(([x, y], i) => toGeographic([
    cx + 1.13 * ((x - cx) * cos - (y - cy) * sin) + radius * Math.sin(i * 2.1),
    cy + 1.13 * ((x - cx) * sin + (y - cy) * cos) + radius * Math.cos(i * 1.7),
  ]));
  if (points.length !== unique.length) changed.push(changed[0]);
  return {type: geom.type, coordinates: geom.type === 'Polygon' ? [changed] : changed};
}

for (const directory of ["fixtures", "reference-svg"]) {
  fs.mkdirSync(path.join(output, directory), {recursive: true});
}
const records = [];
for (const name of reference.listTacticalGraphicNames().sort()) {
  try {
    if (!/^[A-Za-z0-9_-]+$/.test(name)) throw new Error("Unsafe name");
    const originalBase = reference.makeBase(name);
    const override = variant === 'deformed' ? deformBase(originalBase) : undefined;
    const base = reference.project(override || originalBase);
    if (!base || !["Point", "LineString", "Polygon"].includes(base.type)) {
      throw new Error("Unsupported base geometry");
    }
    let points = base.type === "Point" ? [base.coordinates] :
      base.type === "Polygon" ? base.coordinates[0].slice() : base.coordinates.slice();
    if (points.length > 1 && points[0][0] === points.at(-1)[0] && points[0][1] === points.at(-1)[1]) {
      points.pop();
    }
    if (!points.length || points.some(p => p.length !== 2 || !p.every(Number.isFinite))) {
      throw new Error("Invalid base coordinates");
    }
    const width = 640, height = 480;
    let center = points[0], resolution = 500, paints = [];
    for (let pass = 0; pass < 3; pass++) {
      ({paints} = reference.paintsFor(name, resolution, [], override));
      const positions = [];
      const visit = coordinates => {
        if (!Array.isArray(coordinates) || !coordinates.length) return;
        if (typeof coordinates[0] === "number") {
          if (coordinates.length >= 2 && coordinates.slice(0, 2).every(Number.isFinite)) positions.push(coordinates);
        } else coordinates.forEach(visit);
      };
      for (const paint of paints) visit(paint.geometry?.coordinates);
      if (!positions.length) throw new Error("Reference produced no finite geometry");
      const xs = positions.map(p => p[0]), ys = positions.map(p => p[1]);
      const minX = Math.min(...xs), maxX = Math.max(...xs);
      const minY = Math.min(...ys), maxY = Math.max(...ys);
      center = [(minX + maxX) / 2, (minY + maxY) / 2];
      resolution = Math.max(50, (maxX - minX) / (width * 0.65), (maxY - minY) / (height * 0.65));
      if (base.type === "Point") resolution = 500;
    }
    // Some point-based graphics produce a very small projected outline at the
    // default point resolution. Frame those outlines so review images are useful.
    if (base.type === "Point") {
      const positions = [];
      const visit = coordinates => {
        if (!Array.isArray(coordinates) || !coordinates.length) return;
        if (typeof coordinates[0] === "number") positions.push(coordinates);
        else coordinates.forEach(visit);
      };
      for (const paint of paints) {
        if (!paint.text && paint.geometry?.type !== "Point") visit(paint.geometry?.coordinates);
      }
      if (positions.length > 1) {
        const xs = positions.map(p => p[0]), ys = positions.map(p => p[1]);
        const span = Math.max(Math.max(...xs) - Math.min(...xs), Math.max(...ys) - Math.min(...ys));
        const spanPx = span / resolution;
        if (spanPx > 0 && spanPx < 32) resolution *= spanPx / 160;
      }
    }
    resolution *= factor;
    ({paints} = reference.paintsFor(name, resolution, [], override));
    const toPx = ([x, y]) => [(x - center[0]) / resolution + width / 2,
      (center[1] - y) / resolution + height / 2];
    const {body, defs} = reference.emitPaints(paints, toPx);
    if (!body.length) throw new Error("Reference produced no marks");
    const svg = '<svg xmlns="http://www.w3.org/2000/svg" width="' + width + '" height="' + height +
      '" viewBox="0 0 ' + width + ' ' + height + '">' +
      (defs.length ? "<defs>" + defs.join("") + "</defs>" : "") + body.join("") + "</svg>";
    // The Rust point representation accepts a second point for the projected radius.
    if (base.type === "Point") {
      const latitude = Math.atan(Math.sinh(points[0][1] / 6378137));
      points.push([points[0][0] + 30600 / Math.cos(latitude), points[0][1]]);
    }
    const fixture = {name, sidc: "TG:" + name, geometry: base.type, points, center,
      ...(variant ? {variant} : {}),
      resolution, width, height, stroke_width: 2, font_size: 16, radius: 30600};
    fs.writeFileSync(path.join(output, "fixtures", name + ".json"), JSON.stringify(fixture, null, 2) + "\n");
    fs.writeFileSync(path.join(output, "reference-svg", name + ".svg"), svg);
    records.push({name, status: "captured"});
  } catch (error) {
    records.push({name, status: "error", error: String(error.message || error)});
  }
}
fs.writeFileSync(path.join(output, "reference-captures.json"), JSON.stringify({source_sha256: hash, records}, null, 2) + "\n");
console.log(records.filter(r => r.status === "captured").length + " reference SVGs, " +
  records.filter(r => r.status === "error").length + " errors");
