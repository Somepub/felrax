#!/usr/bin/env node
// Measure which reference marks vary linearly with map resolution.
const fs = require('node:fs');
const path = require('node:path');
const crypto = require('node:crypto');
const Module = require('node:module');
const [referenceArg, captureArg, outputArg] = process.argv.slice(2);
if (!referenceArg || !captureArg || !outputArg) {
  throw new Error('Usage: probe-resolution.cjs REFERENCE CAPTURES OUTPUT.json');
}
const root = path.resolve(referenceArg);
const filename = path.join(root, 'scripts/gen-catalog-svgs.js');
let source = fs.readFileSync(filename, 'utf8');
if (crypto.createHash('sha256').update(source).digest('hex') !==
    'dbfab6f28aef537059e7fb6f9c9e159efcffa6bede62b305d0c1fc483b108c6d') {
  throw new Error('Reference source differs from the pinned revision');
}
source = source.slice(0, source.indexOf('// ── Main ─'))
  .replace('const props = Object.assign({name}, amplifiersFor(name, drop));',
    'const props = {name, radius: 30600};');
source += '\nmodule.exports = {paintsFor, listTacticalGraphicNames};';
const compiled = new Module(filename, module);
compiled.filename = filename;
compiled.paths = Module._nodeModulePaths(path.dirname(filename));
compiled._compile(source, filename);
const reference = compiled.exports;

function coordinates(paint) {
  const result = [];
  function visit(value) {
    if (!Array.isArray(value) || !value.length) return;
    if (typeof value[0] === 'number') result.push(value.slice(0, 2));
    else value.forEach(visit);
  }
  visit(paint.geometry?.coordinates);
  return result;
}
function sample(name, resolution) {
  return reference.paintsFor(name, resolution, []).paints.map(paint => ({
    type: paint.geometry?.type, points: coordinates(paint),
    circle: Boolean(paint.circle), text: Boolean(paint.text),
  }));
}
const results = [];
for (const name of reference.listTacticalGraphicNames().sort()) {
  const fixture = JSON.parse(fs.readFileSync(path.join(captureArg, 'fixtures', name + '.json')));
  const resolution = fixture.resolution;
  const low = sample(name, resolution * 0.8), mid = sample(name, resolution), high = sample(name, resolution * 1.2);
  const same = low.length === mid.length && high.length === mid.length && mid.every((p, i) =>
    [low[i], high[i]].every(q => q.type === p.type && q.circle === p.circle &&
      q.text === p.text && q.points.length === p.points.length));
  let maxError = 0;
  if (same) for (let i = 0; i < mid.length; i++) {
    for (let j = 0; j < mid[i].points.length; j++) {
      const a = low[i].points[j], b = mid[i].points[j], c = high[i].points[j];
      maxError = Math.max(maxError, Math.hypot((a[0] + c[0]) / 2 - b[0],
        (a[1] + c[1]) / 2 - b[1]) / resolution);
    }
  }
  results.push({name, topologyStable: same, maxInterpolationErrorPx: same ? maxError : null});
}
fs.writeFileSync(outputArg, JSON.stringify(results, null, 2) + '\n');
console.log(`${results.filter(r => r.topologyStable).length} stable topologies, ` +
  `${results.filter(r => r.topologyStable && r.maxInterpolationErrorPx < 0.05).length} linear samples`);
