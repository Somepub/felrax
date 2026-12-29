// Usage: node plans/milgraphics/check-catalog.cjs /path/to/reference/dist/cjs
const fs = require('node:fs');
const path = require('node:path');
const assert = require('node:assert/strict');

if (!process.argv[2]) throw new Error('Pass the built reference CommonJS directory.');
const reference = require(path.resolve(process.argv[2]));
const csv = fs.readFileSync(path.join(__dirname, 'catalog.csv'), 'utf8').trimEnd().split('\n');
const rows = csv.slice(1).map(line => line.split(','));
const names = reference.listTacticalGraphicNames().sort();
assert.deepEqual(rows.map(row => row[0]), names, 'Reference registry changed');
const source = path.join(__dirname, '../../crates/felrax-core/src/milgraphics');
const read = file => JSON.parse(fs.readFileSync(path.join(source, file), 'utf8'));
const baseline = read('upstream_templates.json').scenes;
const overrides = read('upstream_additions.json').scenes;
assert.equal(new Set(baseline.map(scene => scene.name)).size, baseline.length, 'Duplicate baseline');
assert.equal(new Set(overrides.map(scene => scene.name)).size, overrides.length, 'Duplicate override');
const byName = new Map(baseline.map(scene => [scene.name, scene]));
for (const scene of overrides) byName.set(scene.name, scene);
const scenes = [...byName.values()];
const templateNames = new Set(scenes.map(scene => scene.name));
assert.equal(templateNames.size, scenes.length, 'Duplicate template names');
const labelStyles = {...read('upstream_label_styles.json')};
for (const scene of overrides) delete labelStyles[scene.name];
Object.assign(labelStyles, read('upstream_addition_label_styles.json'));
for (const [name, styles] of Object.entries(labelStyles)) {
  const scene = scenes.find(item => item.name === name);
  assert.ok(scene, `Unknown label style: ${name}`);
  assert.equal(styles.length, scene.labels.length, `Label count: ${name}`);
  for (const style of styles) {
    assert.ok(['start', 'middle', 'end'].includes(style.anchor), name);
    assert.ok(Array.isArray(style.offset) && style.offset.length === 2 && style.offset.every(Number.isFinite), name);
  }
}
for (const [name, category, geometry, standard, specifications, code, baseline] of rows) {
  assert.equal(reference.isPaintable(name), true, name);
  assert.equal(category, reference.GRAPHIC_CATEGORIES[name], name);
  assert.equal(geometry, reference.baseGeometryFor(name), name);
  assert.equal(standard, reference.resolveStandard(name), name);
  assert.equal(specifications, reference.getSpecifications(name).join('|'), name);
  assert.equal(code, reference.getEntityCode(name) || '', name);
  if (baseline === 'template') assert.ok(templateNames.has(name), name);
  assert.ok(templateNames.has(name), `Missing current template: ${name}`);
}
for (const scene of scenes) {
  if (scene.screenResolution !== undefined) {
    assert.ok(Number.isFinite(scene.screenResolution) && scene.screenResolution > 0, scene.name);
    assert.ok(Number.isFinite(scene.screenScale) && scene.screenScale > 0, scene.name);
  }
  for (const path of scene.paths) for (const contour of path.contours) {
    if (!contour.screenOffsets) continue;
    assert.equal(contour.screenOffsets.length, contour.points.length, scene.name);
    assert.ok(contour.screenOffsets.every(offset => offset.length === 2 && offset.every(Number.isFinite)), scene.name);
  }
  for (const label of scene.labels) {
    for (const value of [label.screenOffset, label.screenSize]) {
      if (value) assert.ok(value.length === 2 && value.every(Number.isFinite), scene.name);
    }
  }
  for (const paint of scene.paintOrder || []) {
    const [kind, index] = Object.entries(paint)[0];
    assert.ok(kind === 'Path' || kind === 'Label', scene.name);
    assert.ok(Number.isInteger(index) && index >= 0 &&
      index < (kind === 'Path' ? scene.paths : scene.labels).length, scene.name);
  }
}
console.log(`Verified ${names.length} reference inventory entries and ${scenes.length} templates. Visual parity remains unverified.`);
