#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 2 ]]; then
  echo "Usage: capture-example.sh BUILT_REFERENCE OUTPUT_DIRECTORY" >&2
  exit 2
fi
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
reference="$(realpath "$1")"
output="$(realpath -m "$2")"
temporary="$(mktemp -d)"
trap 'rm -rf "$temporary"' EXIT
mkdir -p "$temporary/reference" "$temporary/felrax"
cd "$root"
printf 'name\n' > "$temporary/catalog.csv"
for example in phase-line assembly-area control; do
  fixture="$root/plans/milgraphics/fixtures/$example.json"
  name="$(node -p 'require(process.argv[1]).name' "$fixture")"
  node plans/milgraphics/capture-reference-example.cjs "$reference" "$fixture" "$temporary/reference.svg"
  cargo run --locked -p felrax-core --features milgraphics --example milgraphics_capture -- "$fixture" "$temporary/felrax.svg"
  for renderer in reference felrax; do
    rsvg-convert --background-color=white "$temporary/$renderer.svg" -o "$temporary/$renderer/$name.png"
  done
  printf '%s\n' "$name" >> "$temporary/catalog.csv"
done
python3 - "$root" "$temporary/metadata.json" <<'PY'
import hashlib
import json
import platform
import subprocess
import sys
from pathlib import Path

root, output = map(Path, sys.argv[1:])
def command(*args):
    return subprocess.check_output(args, cwd=root, text=True).strip().splitlines()[0]

fixtures = {}
for path in sorted((root / "plans/milgraphics/fixtures").glob("*.json")):
    data = path.read_bytes()
    fixtures[json.loads(data)["name"]] = hashlib.sha256(data).hexdigest()
renderer_hash = hashlib.sha256()
sources = [
    "crates/felrax-core/src/milgraphics.rs",
    "crates/felrax-core/src/map/renderer/shape.rs",
    "crates/felrax-core/Cargo.toml",
    "crates/felrax-egui/src/ui/panels/feature_tools/preview.rs",
    "crates/felrax-egui/src/ui/panels/feature_tools/preview/graphic.rs",
    "crates/felrax-egui/Cargo.toml",
    "crates/felrax-core/examples/milgraphics_capture.rs",
    "Cargo.lock",
]
sources.extend(
    str(path.relative_to(root))
    for path in (root / "crates/felrax-core/src/milgraphics").rglob("*")
    if path.is_file()
)
for relative in sorted(sources):
    renderer_hash.update(relative.encode() + b"\0" + (root / relative).read_bytes())
output.write_text(json.dumps({
    "reference_revision": "5702c455a3b6a9a549cd6d13d4cc5eeeab72861f",
    "felrax_revision": command("git", "rev-parse", "HEAD"),
    "felrax_worktree_modified": bool(subprocess.check_output(["git", "status", "--short"], cwd=root).strip()),
    "renderer_source_sha256": renderer_hash.hexdigest(),
    "rustc": command("rustc", "--version"),
    "node": command("node", "--version"),
    "rsvg": command("rsvg-convert", "--version"),
    "system": platform.platform(),
    "sans_serif_font": command("fc-match", "sans-serif"),
    "viewport": [640, 480],
    "background": "white",
    "fixtures": fixtures,
}, indent=2))
PY
python3 plans/milgraphics/compare-captures.py \
  --catalog "$temporary/catalog.csv" --reference "$temporary/reference" \
  --felrax "$temporary/felrax" --output "$output" --metadata "$temporary/metadata.json"
