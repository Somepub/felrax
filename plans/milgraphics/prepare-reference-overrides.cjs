#!/usr/bin/env node
// Select reference scenes while recording changes to legacy placement contracts.
const fs = require('node:fs');
const path = require('node:path');
const [candidateArg, outputArg] = process.argv.slice(2);
if (!candidateArg || !outputArg) {
  throw new Error('Usage: prepare-reference-overrides.cjs CANDIDATE_DIRECTORY EMPTY_OUTPUT_DIRECTORY');
}
const candidate = path.resolve(candidateArg), output = path.resolve(outputArg);
if (fs.existsSync(output) && fs.readdirSync(output).length) throw new Error('Output must be empty');
const read = file => JSON.parse(fs.readFileSync(file, 'utf8'));
const baseline = read(path.resolve(__dirname, '../../crates/felrax-core/src/milgraphics/upstream_templates.json'));
const source = read(path.join(candidate, 'scenes.json'));
const styles = read(path.join(candidate, 'label-styles.json'));
const original = new Map(baseline.scenes.map(scene => [scene.name, scene]));
const scenes = [], selectedStyles = {}, differences = [];
for (const scene of source.scenes) {
  const old = original.get(scene.name);
  if (old && (old.base.type !== scene.base.type || old.placement.kind !== scene.placement.kind ||
      scene.name === 'FrontalAttack')) {
    differences.push({name: scene.name, reason: scene.name === 'FrontalAttack' ?
      'Existing specialized renderer' : 'Existing placement or base geometry differs'});
  }
  scenes.push(scene);
  if (styles[scene.name]) selectedStyles[scene.name] = styles[scene.name];
}
fs.mkdirSync(output, {recursive: true});
fs.writeFileSync(path.join(output, 'scenes.json'), JSON.stringify({...source, scenes}) + '\n');
fs.writeFileSync(path.join(output, 'label-styles.json'), JSON.stringify(selectedStyles) + '\n');
fs.writeFileSync(path.join(output, 'placement-differences.json'), JSON.stringify(differences, null, 2) + '\n');
console.log(`${scenes.length} scenes selected, ${differences.length} legacy placement differences`);
