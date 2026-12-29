#!/usr/bin/env node
// Export additional reference samples as candidate vector scenes for review.
// The output is separate from the production catalog until verified.
const fs = require("node:fs");
const path = require("node:path");
const crypto = require("node:crypto");
const Module = require("node:module");

const [referenceArg, captureArg, outputArg, mode] = process.argv.slice(2);
if (!referenceArg || !captureArg || !outputArg) {
  throw new Error("Usage: export-reference-scenes.cjs BUILT_REFERENCE CAPTURE_DIRECTORY OUTPUT_DIRECTORY");
}
const root = path.resolve(referenceArg);
const captures = path.resolve(captureArg);
const output = path.resolve(outputArg);
if (fs.existsSync(output) && fs.readdirSync(output).length) {
  throw new Error("Output directory must be empty");
}
const filename = path.join(root, "scripts/gen-catalog-svgs.js");
let source = fs.readFileSync(filename, "utf8");
if (crypto.createHash("sha256").update(source).digest("hex") !==
    "dbfab6f28aef537059e7fb6f9c9e159efcffa6bede62b305d0c1fc483b108c6d") {
  throw new Error("Reference capture script differs from the pinned revision");
}
const main = source.indexOf("// ── Main ─");
const props = "const props = Object.assign({name}, amplifiersFor(name, drop));";
if (main < 0 || !source.slice(0, main).includes(props)) throw new Error("Reference entry point changed");
source = source.slice(0, main).replace(props, "const props = {name, radius: 30600};");
const painter = 'function paintsFor(name, resolution, drop) {';
const baseLine = 'const baseGeom = makeBase(name);';
if (!source.includes(painter) || !source.includes(baseLine)) throw new Error('Reference painter changed');
source = source.replace(painter, 'function paintsFor(name, resolution, drop, baseOverride) {')
  .replace(baseLine, 'const baseGeom = baseOverride || makeBase(name);');
source += "\nmodule.exports = {makeBase, project, paintsFor, listTacticalGraphicNames, kindOf, lib, fontFamilyOf, isBold, isItalic};";
const compiled = new Module(filename, module);
compiled.filename = filename;
compiled.paths = Module._nodeModulePaths(path.dirname(filename));
compiled._compile(source, filename);
const ref = compiled.exports;
const existing = JSON.parse(fs.readFileSync(path.resolve(__dirname,
  "../../crates/felrax-core/src/milgraphics/upstream_templates.json"), "utf8"));
const known = new Set(existing.scenes.map(s => s.name));
const scenes = [], styles = {}, issues = [];

function alpha(color) {
  if (!color) return null;
  const rgba = /^rgba\([^,]+,[^,]+,[^,]+,\s*([\d.]+)\s*\)$/i.exec(color);
  return rgba ? Number(rgba[1]) : 1;
}
function textSize(text) {
  return Number((/([\d.]+)px/.exec(text.font || '') || [0, 16])[1]) * (text.scale ?? 1);
}
function labelSamples(name, resolution, initial) {
  const cache = new Map();
  return factor => {
    if (!cache.has(factor)) {
      const paints = factor === 1 ? initial : ref.paintsFor(name, resolution * factor, []).paints;
      const labels = new Map();
      for (const paint of paints) {
        if (!paint.text?.text || paint.geometry.type !== 'Point') continue;
        const key = String(paint.text.text);
        if (!labels.has(key)) labels.set(key, []);
        labels.get(key).push(textSize(paint.text));
      }
      cache.set(factor, labels);
    }
    return cache.get(factor);
  };
}
function rotatedBase(geom, angle) {
  const c = Math.cos(angle), s = Math.sin(angle), radius = 6378137;
  const rotate = coordinates => {
    if (typeof coordinates[0] !== 'number') return coordinates.map(rotate);
    const [lon, lat] = coordinates;
    const x = lon * Math.PI / 180 * radius;
    const y = Math.log(Math.tan(Math.PI / 4 + lat * Math.PI / 360)) * radius;
    // Rotate around the reference sample's geographic origin.
    const ox = -77 * Math.PI / 180 * radius;
    const oy = Math.log(Math.tan(Math.PI / 4 + 39 * Math.PI / 360)) * radius;
    const rx = ox + (x - ox) * c - (y - oy) * s;
    const ry = oy + (x - ox) * s + (y - oy) * c;
    return [rx / radius * 180 / Math.PI, Math.atan(Math.sinh(ry / radius)) * 180 / Math.PI];
  };
  return {type: geom.type, coordinates: rotate(geom.coordinates)};
}
function rotatedLabels(name, resolution, geom, angle) {
  const paints = ref.paintsFor(name, resolution, [], rotatedBase(geom, angle)).paints;
  const labels = new Map();
  for (const paint of paints) {
    if (!paint.text?.text || paint.geometry.type !== 'Point') continue;
    const key = String(paint.text.text);
    if (!labels.has(key)) labels.set(key, []);
    labels.get(key).push(paint.text.rotation || 0);
  }
  return labels;
}
function angleDifference(a, b) {
  return Math.atan2(Math.sin(a - b), Math.cos(a - b));
}
function scaledLineBase(geom, factor) {
  const radius = 6378137;
  const project = ([lon, lat]) => [lon * Math.PI / 180 * radius,
    Math.log(Math.tan(Math.PI / 4 + lat * Math.PI / 360)) * radius];
  const points = geom.coordinates.map(project);
  const [origin, end] = points;
  const x = origin[0] + (end[0] - origin[0]) * factor;
  const y = origin[1] + (end[1] - origin[1]) * factor;
  return {type: 'LineString', coordinates: [geom.coordinates[0],
    [x / radius * 180 / Math.PI, Math.atan(Math.sinh(y / radius)) * 180 / Math.PI]]};
}
function orthogonalControl(name, resolution, geom, paints) {
  if (geom.type !== 'LineString' || geom.coordinates.length !== 3) return null;
  const radius = 6378137, projected = ref.project(geom).coordinates;
  const geographic = ([x, y]) => [x / radius * 180 / Math.PI,
    Math.atan(Math.sinh(y / radius)) * 180 / Math.PI];
  const coordinates = value => {
    if (!Array.isArray(value) || !value.length) return [];
    return typeof value[0] === 'number' ? [value] : value.flatMap(coordinates);
  };
  const equivalent = other => other.length === paints.length && paints.every((paint, i) => {
    const candidate = other[i];
    if (candidate.geometry.type !== paint.geometry.type ||
        Boolean(candidate.text) !== Boolean(paint.text) ||
        Boolean(candidate.circle) !== Boolean(paint.circle)) return false;
    const a = coordinates(paint.geometry.coordinates), b = coordinates(candidate.geometry.coordinates);
    return a.length === b.length && a.every((point, j) =>
      Math.hypot(point[0] - b[j][0], point[1] - b[j][1]) <= resolution * 0.2);
  });
  for (let control = 0; control < 3; control++) {
    const axis = [0, 1, 2].filter(index => index !== control);
    const a = projected[axis[0]], b = projected[axis[1]];
    const dx = b[0] - a[0], dy = b[1] - a[1];
    if (Math.hypot(dx, dy) < resolution * 20) continue;
    const unchanged = [-0.2, 0.2].every(factor => {
      const points = projected.map(point => point.slice());
      points[control][0] += dx * factor;
      points[control][1] += dy * factor;
      const moved = {type: 'LineString', coordinates: points.map(geographic)};
      return equivalent(ref.paintsFor(name, resolution, [], moved).paints);
    });
    if (unchanged) return [...axis, control];
  }
  return null;
}
function placement(name, type, base) {
  if (ref.lib.isRectangular(name)) return {kind: "rectangle", minPoints: 3, maxPoints: null};
  if (base.type === "Point") return {kind: "centerRadius", minPoints: 2, maxPoints: 2};
  if (type === "Polygon" && base.type === "Polygon") return {kind: "polygon", minPoints: 3, maxPoints: null};
  const count = ref.lib.baseVertexCount(name);
  return {kind: "path", minPoints: 2, maxPoints: count === 2 ? 2 : null};
}
function contours(geometry, transform) {
  const contour = (points, closed) => ({points: points.map(transform), closed});
  switch (geometry.type) {
    case "LineString": return [contour(geometry.coordinates, false)];
    case "MultiLineString": return geometry.coordinates.map(p => contour(p, false));
    case "Polygon": return geometry.coordinates.map(p => contour(p, true));
    case "MultiPolygon": return geometry.coordinates.flatMap(p => p.map(r => contour(r, true)));
    default: return [];
  }
}
for (const name of ref.listTacticalGraphicNames().sort()) {
  if (mode !== "--all" && known.has(name)) continue;
  try {
    const fixture = JSON.parse(fs.readFileSync(path.join(captures, "fixtures", name + ".json"), "utf8"));
    const geographicBase = ref.makeBase(name);
    const base = ref.project(geographicBase);
    const points = fixture.points;
    const origin = base.type === "Point" ? points[0] : [
      (Math.min(...points.map(p => p[0])) + Math.max(...points.map(p => p[0]))) / 2,
      (Math.min(...points.map(p => p[1])) + Math.max(...points.map(p => p[1]))) / 2,
    ];
    const latitude = Math.atan(Math.sinh(origin[1] / 6378137));
    const scale = base.type === "Point" ? Math.cos(latitude) : 1;
    const transform = ([x, y]) => [(x - origin[0]) * scale, (y - origin[1]) * scale];
    const templateBase = base.type === "Point" ? {type: "Point", point: [0, 0]} : {
      type: base.type, contours: contours(base, transform)
    };
    const resolution = fixture.resolution;
    const {paints} = ref.paintsFor(name, resolution, []);
    const controlAxes = orthogonalControl(name, resolution, geographicBase, paints);
    const zoomLabelSamples = base.type === 'Point' ? labelSamples(name, resolution, paints) : null;
    const rotationSamples = base.type === 'Point' || !paints.some(p => p.text?.text) ? null :
      [rotatedLabels(name, resolution, geographicBase, 0.37),
       rotatedLabels(name, resolution, geographicBase, 2.2)];
    const scaleFactors = [0.6, 0.8, 1.2, 1.4];
    const scaleSamples = base.type === 'LineString' && base.coordinates.length === 2 ?
      scaleFactors.map(factor => ref.paintsFor(name, resolution, [],
        scaledLineBase(geographicBase, factor)).paints) : null;
    const low = ref.paintsFor(name, resolution * 0.8, []).paints;
    const high = ref.paintsFor(name, resolution * 1.2, []).paints;
    const ringsFor = (paint, sampleResolution) => {
      let rings = contours(paint.geometry, transform);
      if (paint.circle && paint.geometry.type === "Point") {
        const [x, y] = paint.geometry.coordinates;
        const r = paint.circle.radiusPx * sampleResolution;
        rings = [{closed: true, points: Array.from({length: 48}, (_, i) => {
          const a = i * Math.PI * 2 / 48;
          return transform([x + r * Math.cos(a), y + r * Math.sin(a)]);
        })}];
      }
      return rings;
    };
    // Infer screen-space offsets only when topology and interpolation agree.
    const offsetsFor = (a, b, c) => {
      const denominator = resolution * scale;
      if (!a || !c || a.length !== b.length || c.length !== b.length) return null;
      let nonzero = false, error = 0;
      const offsets = b.map((ring, i) => {
        if (a[i].closed !== ring.closed || c[i].closed !== ring.closed ||
            a[i].points.length !== ring.points.length || c[i].points.length !== ring.points.length) {
          error = Infinity; return [];
        }
        return ring.points.map((point, j) => {
          const left = a[i].points[j], right = c[i].points[j];
          error = Math.max(error, Math.hypot((left[0] + right[0]) / 2 - point[0],
            (left[1] + right[1]) / 2 - point[1]) / denominator);
          const offset = [(right[0] - left[0]) / (0.4 * denominator),
            (right[1] - left[1]) / (0.4 * denominator)].map(v => +v.toFixed(5));
          if (Math.hypot(...offset) > 0.001) nonzero = true;
          return offset;
        });
      });
      return error <= 0.05 && nonzero ? offsets : null;
    };
    const sameTopology = low.length === paints.length && high.length === paints.length &&
      paints.every((paint, i) => [low[i], high[i]].every(other =>
        other.geometry.type === paint.geometry.type && Boolean(other.circle) === Boolean(paint.circle) &&
        Boolean(other.text) === Boolean(paint.text)));
    const scaleTopology = scaleSamples && scaleSamples.every(sample => sample.length === paints.length &&
      paints.every((paint, i) => sample[i].geometry.type === paint.geometry.type &&
        Boolean(sample[i].circle) === Boolean(paint.circle) && Boolean(sample[i].text) === Boolean(paint.text)));
    const lineOrigin = base.type === 'LineString' ? transform(base.coordinates[0]) : null;
    const fixedComponent = (mid, samples, offset = [0, 0]) => {
      if (!scaleTopology || samples.some(p => !p)) return null;
      const fixed = [0, 1].map(axis => mid[axis] - lineOrigin[axis] -
        (samples[2][axis] - samples[1][axis]) / 0.4 - offset[axis] * resolution);
      const total = [0, 1].map(axis => fixed[axis] + offset[axis] * resolution);
      const error = Math.max(...samples.map((sample, i) => Math.hypot(...[0, 1].map(axis =>
        sample[axis] - (lineOrigin[axis] + (mid[axis] - lineOrigin[axis] - total[axis]) * scaleFactors[i] + total[axis])))));
      return error <= resolution * 0.15 && Math.hypot(...fixed) > resolution * 0.01 ?
        fixed.map(v => +v.toFixed(5)) : null;
    };
    const paths = [], labels = [], labelStyles = [], paintOrder = [], textCounts = new Map();
    for (const [paintIndex, paint] of paints.entries()) {
      const rings = ringsFor(paint, resolution);
      if (rings.length) {
        const offsets = sameTopology ? offsetsFor(ringsFor(low[paintIndex], resolution * 0.8), rings,
          ringsFor(high[paintIndex], resolution * 1.2)) : null;
        if (offsets) rings.forEach((ring, index) => {
          if (offsets[index].some(offset => Math.hypot(...offset) > 0.001)) ring.screenOffsets = offsets[index];
        });
        if (scaleTopology) {
          const samples = scaleSamples.map(sample => ringsFor(sample[paintIndex], resolution));
          rings.forEach((ring, ringIndex) => {
            if (samples.some(sample => sample.length !== rings.length ||
                sample[ringIndex].points.length !== ring.points.length)) return;
            const fixed = ring.points.map((point, index) => fixedComponent(point,
              samples.map(sample => sample[ringIndex].points[index]), ring.screenOffsets?.[index]));
            if (fixed.some(Boolean)) ring.scaleOffsets = fixed.map(value => value || [0, 0]);
          });
        }
        const stroke = paint.stroke ?? paint.circle?.stroke;
        const fill = paint.fill ?? paint.circle?.fill;
        paintOrder.push({Path: paths.length});
        paths.push({
          contours: rings, strokeWidth: stroke ? stroke.widthPx * 2 : null,
          dash: stroke?.dashPx?.map(x => x * 2) ?? null,
          strokeColor: stroke?.color ?? null, fillColor: fill?.color ?? null,
          fillRule: 'evenOdd',
          lineCap: stroke?.cap ?? 'round', lineJoin: stroke?.join ?? 'round',
          fillAlpha: alpha(fill?.color), hatch: Boolean(fill?.pattern),
          ...(fill?.pattern ? {hatchStyle: {color: fill.pattern.color,
            size: Math.max(3, fill.pattern.sizePx), width: fill.pattern.lineWidthPx,
            cross: fill.pattern.kind === 'cross'}} : {}),
        });
      }
      if (paint.text && paint.geometry.type === "Point" && paint.text.text) {
        const t = paint.text;
        const font = /([\d.]+)px/.exec(t.font || "");
        const offset = [t.offsetXPx || 0, t.offsetYPx || 0];
        paintOrder.push({Label: labels.length});
        let screenOffset, screenSize, screenSizeMax, maxResolution, rotationMode, scaleOffset;
        if (sameTopology) {
          const a = low[paintIndex].geometry.coordinates, c = high[paintIndex].geometry.coordinates;
          const b = paint.geometry.coordinates;
          const error = Math.hypot((a[0] + c[0]) / 2 - b[0], (a[1] + c[1]) / 2 - b[1]) / resolution;
          const offset = [(c[0] - a[0]) / (0.4 * resolution), (c[1] - a[1]) / (0.4 * resolution)];
          if (error <= 0.05 && Math.hypot(...offset) > 0.001) screenOffset = offset;
          const lowSize = textSize(low[paintIndex].text), highSize = textSize(high[paintIndex].text);
          const midSize = textSize(t);
          const pixelSize = (highSize * 1.2 - lowSize * 0.8) / 0.4;
          const worldSize = (midSize - pixelSize) * resolution;
          if (Math.abs(worldSize / (resolution * 0.8) + pixelSize - lowSize) < 0.05 &&
              Math.abs(worldSize / (resolution * 1.2) + pixelSize - highSize) < 0.05 &&
              Math.abs(pixelSize - midSize) > 0.001) screenSize = [worldSize, pixelSize];
        }
        const key = String(t.text), occurrence = textCounts.get(key) || 0;
        textCounts.set(key, occurrence + 1);
        if (rotationSamples) {
          const first = rotationSamples[0].get(key)?.[occurrence];
          const second = rotationSamples[1].get(key)?.[occurrence];
          const original = t.rotation || 0;
          if (first !== undefined && second !== undefined &&
              Math.abs(angleDifference(first, original - 0.37)) < 0.02) {
            if (Math.abs(angleDifference(second, original - 2.2)) < 0.02) rotationMode = 'follow';
            else if (Math.abs(angleDifference(second, original - 2.2 + Math.PI)) < 0.02) rotationMode = 'upright';
          }
        }
        if (scaleTopology) {
          scaleOffset = fixedComponent(transform(paint.geometry.coordinates),
            scaleSamples.map(sample => transform(sample[paintIndex].geometry.coordinates)), screenOffset);
        }
        if (zoomLabelSamples) {
          const factors = [0.25, 0.5, 1, 1.5, 2, 3, 4, 6, 8, 16, 32];
          const sizes = factors.map(factor => zoomLabelSamples(factor).get(key)?.[occurrence]);
          const cap = textSize(t);
          const falling = factors.map((factor, i) => ({factor, size: sizes[i]}))
            .filter(sample => sample.factor > 1 && sample.size > 0 && sample.size < cap * 0.99);
          if (!screenSize && sizes[0] === cap && sizes[1] === cap && falling.length >= 2) {
            const products = falling.map(sample => sample.size * resolution * sample.factor);
            const world = products[0];
            if (products.every(value => Math.abs(value - world) <= world * 0.02)) {
              screenSize = [world, 0];
              screenSizeMax = cap;
            }
          }
          const missing = factors.findIndex((factor, i) => factor > 1 && sizes[i] === undefined);
          if (missing > 0 && sizes.slice(missing).every(size => size === undefined)) {
            let lo = factors[missing - 1], hi = factors[missing];
            for (let step = 0; step < 12; step++) {
              const mid = (lo + hi) / 2;
              if (zoomLabelSamples(mid).get(key)?.[occurrence] !== undefined) lo = mid;
              else hi = mid;
            }
            maxResolution = resolution * lo;
          }
        }
        labels.push({position: transform(paint.geometry.coordinates), text: String(t.text),
          size: (font ? Number(font[1]) : 16) * (t.scale ?? 1), offset,
          anchor: t.align === "left" ? "start" : t.align === "right" ? "end" : "middle",
          color: t.fill ?? null, fontFamily: ref.fontFamilyOf(t.font),
          fontWeight: ref.isBold(t.font) ? 700 : 400,
          fontStyle: ref.isItalic(t.font) ? 'italic' : 'normal',
          haloColor: t.halo?.color ?? null, haloWidth: t.halo?.widthPx ?? null,
          baseline: t.baseline ?? null,
          ...(screenOffset ? {screenOffset} : {}),
          ...(screenSize ? {screenSize} : {}),
          ...(screenSizeMax ? {screenSizeMax} : {}),
          ...(maxResolution ? {maxResolution} : {}),
          ...(rotationMode ? {rotationMode} : {}),
          ...(scaleOffset ? {scaleOffset} : {}),
          ...(t.rotation ? {rotation: t.rotation} : {})});
        labelStyles.push({anchor: t.align === "left" ? "start" : t.align === "right" ? "end" : "middle", offset});
      }
    }
    if (!paths.length && !labels.length) throw new Error("No vector marks");
    const kind = ref.kindOf(name);
    const type = kind === "area" ? "Polygon" : kind === "point" ? "Point" : "LineString";
    scenes.push({name, displayName: ref.lib.getDisplayName(name), label: ref.lib.getLabel(name) || "",
      type, placement: placement(name, type, base), base: templateBase, paths, labels, paintOrder,
      screenResolution: resolution, screenScale: scale,
      ...(controlAxes ? {controlAxes} : {})});
    if (labelStyles.length) styles[name] = labelStyles;
  } catch (error) {
    issues.push({name, issue: String(error.message || error)});
  }
}
fs.mkdirSync(output, {recursive: true});
fs.writeFileSync(path.join(output, "scenes.json"), JSON.stringify({resolution: 100, scenes}) + "\n");
fs.writeFileSync(path.join(output, "label-styles.json"), JSON.stringify(styles) + "\n");
fs.writeFileSync(path.join(output, "issues.json"), JSON.stringify(issues, null, 2) + "\n");
console.log(scenes.length + " candidate scenes, " + issues.length + " issues");
