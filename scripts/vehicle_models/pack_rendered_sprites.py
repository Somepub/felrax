import argparse
import base64
import re
import subprocess
import xml.etree.ElementTree as ET
from pathlib import Path


ROOT = Path(__file__).resolve().parents[2]
SOURCE = ROOT / "crates/felrax-core/src/map/vehicle_model.rs"
RENDERS = Path(__file__).resolve().parent / "renders"
MAIN_ATLAS = ROOT / "crates/felrax-core/assets/vehicle_models/vehicles.svg"
ESTONIAN_ATLAS = ROOT / "crates/felrax-core/assets/vehicle_models/estonian-vehicles.svg"
SVG_NS = "http://www.w3.org/2000/svg"
ET.register_namespace("", SVG_NS)


def catalog_ids():
    source = SOURCE.read_text()
    result = set()
    for constant, prefix in (
        ("AIRCRAFT", "aircraft"),
        ("AUTOMOBILES", "automobiles"),
        ("MARITIME", "maritime"),
        ("OTHER", "other"),
    ):
        match = re.search(rf"const {constant}: &\[&str\] = &\[(.*?)\];", source, re.S)
        if not match:
            raise ValueError(f"catalog not found: {constant}")
        for name in re.findall(r'"([^"]+)"', match.group(1)):
            slug = name.lower().replace("×", "x").replace("–", "-").replace("—", "-")
            slug = slug.encode("ascii", "ignore").decode("ascii")
            slug = re.sub(r"[^a-z0-9]+", "-", slug).strip("-")
            result.add(f"{prefix}-{slug}")
    return result


def replace_groups(path, renders):
    tree = ET.parse(path)
    root = tree.getroot()
    groups = {
        element.get("id"): element
        for element in root.iter(f"{{{SVG_NS}}}g")
        if element.get("id")
    }
    changed = 0
    for model_id, image_path in renders.items():
        group = groups.get(model_id)
        if group is None:
            continue
        webp = base64.b64encode(image_path.read_bytes()).decode("ascii")
        group.clear()
        group.set("id", model_id)
        ET.SubElement(
            group,
            f"{{{SVG_NS}}}image",
            {
                "x": "0",
                "y": "0",
                "width": "256",
                "height": "256",
                "preserveAspectRatio": "xMidYMid meet",
                "href": f"data:image/webp;base64,{webp}",
            },
        )
        changed += 1
    tree.write(path, encoding="utf-8", xml_declaration=False)
    return changed


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--require-complete", action="store_true")
    args = parser.parse_args()
    expected = catalog_ids()
    renders = {path.stem: path for path in sorted(RENDERS.glob("*.webp"))}
    missing = sorted(expected - renders.keys())
    extra = sorted(renders.keys() - expected)
    if extra:
        raise SystemExit(f"render IDs are not in the catalog: {', '.join(extra)}")
    if args.require_complete and missing:
        raise SystemExit(f"missing {len(missing)} vehicle renders: {', '.join(missing)}")
    if not renders:
        raise SystemExit("no rendered sprites found")
    changes = replace_groups(MAIN_ATLAS, renders)
    changes += replace_groups(ESTONIAN_ATLAS, renders)
    pack_bytes = MAIN_ATLAS.stat().st_size + ESTONIAN_ATLAS.stat().st_size
    print(f"packed {changes} atlas entries; {len(missing)} renders remain; assets total {pack_bytes} bytes")
    if pack_bytes > 1_000_000:
        raise SystemExit("vehicle artwork pack exceeds 1 MB")


if __name__ == "__main__":
    main()
