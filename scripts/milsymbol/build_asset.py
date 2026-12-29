import gzip
import json
import math
import re
from pathlib import Path


ROOT = Path(__file__).resolve().parents[2]
SOURCE = ROOT / "scripts/milsymbol/tables.json"
OUTPUT = ROOT / "crates/felrax-core/assets/milsymbol/milsymbol.json.gz"
LEGACY_SOURCE = ROOT / "scripts/milsymbol/2525c_to_2525d.json"
LEGACY_OUTPUT = ROOT / "crates/felrax-core/assets/milsymbol/2525c_to_2525d.json.gz"
LEGACY_FIELDS = {
    "pattern",
    "sidc",
    "symbol_set",
    "entity",
    "modifier_1",
    "modifier_2",
}
TOP_LEVEL_FIELDS = {
    "standard",
    "symbol_sets",
    "value_tables",
    "amplifiers",
    "amplifier_rules",
    "text_inputs",
    "main_icons",
    "control_measures",
    "modifiers",
    "icons",
    "geometry",
    "palettes",
}
VALUE_TABLE_NAMES = {
    "context",
    "standard_identity",
    "status",
    "hq_tf_dummy",
    "echelon",
    "mobility",
    "leadership",
    "towed_array",
}
DIMENSIONS = {
    "Air",
    "Ground",
    "Sea",
    "Subsurface",
    "LandDismountedIndividual",
}
AFFILIATIONS = {"Friend", "Hostile", "Neutral", "Unknown"}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def require_fields(row, fields, label):
    require(isinstance(row, dict) and set(row) == fields, f"{label} has an invalid field set")


def unique(values, label):
    require(len(values) == len(set(values)), f"{label} contains duplicates")


def validate_value_table(name, rows):
    require(isinstance(rows, list) and rows, f"value table {name} must be a nonempty array")
    for row in rows:
        require_fields(row, {"value", "text"}, f"value table {name} row")
        require(isinstance(row["value"], str) and row["value"], f"value table {name} has an empty value")
        require(isinstance(row["text"], str) and row["text"], f"value table {name} has an empty label")
    unique([row["value"] for row in rows], f"value table {name}")


def validate(data):
    require_fields(data, TOP_LEVEL_FIELDS, "tables.json")
    require(data["standard"] == "APP-06(E)(1)", "the asset must contain APP-06(E)(1) data")

    symbol_sets = data["symbol_sets"]
    require(isinstance(symbol_sets, list) and symbol_sets, "symbol_sets must be a nonempty array")
    for row in symbol_sets:
        require_fields(
            row,
            {"code", "label", "dimension", "main_icon_selectable", "modifier_table"},
            "symbol set row",
        )
        require(re.fullmatch(r"\d{2}", row["code"]) is not None, "symbol-set codes must be two digits")
        require(isinstance(row["label"], str) and row["label"], "symbol-set labels must be nonempty")
        require(row["dimension"] in DIMENSIONS, f"invalid dimension for symbol set {row['code']}")
        require(isinstance(row["main_icon_selectable"], bool), "main_icon_selectable must be boolean")
        require(
            row["modifier_table"] is None
            or row["modifier_table"] in VALUE_TABLE_NAMES,
            f"invalid modifier table for symbol set {row['code']}",
        )
    symbol_set_codes = [row["code"] for row in symbol_sets]
    unique(symbol_set_codes, "symbol sets")
    symbol_set_code_set = set(symbol_set_codes)

    value_tables = data["value_tables"]
    require_fields(value_tables, VALUE_TABLE_NAMES, "value_tables")
    for name, rows in value_tables.items():
        validate_value_table(name, rows)

    amplifier_ids = []
    amplifier_fields = []
    for row in data["amplifiers"]:
        require_fields(
            row,
            {"amplifier_id", "label", "description", "field", "max_length"},
            "amplifier row",
        )
        require(all(isinstance(row[key], str) and row[key] for key in ("amplifier_id", "label", "field")), "amplifier identifiers, labels and fields must be nonempty")
        require(isinstance(row["description"], str), "amplifier descriptions must be strings")
        require(row["max_length"] is None or isinstance(row["max_length"], int) and row["max_length"] > 0, "amplifier max_length must be a positive integer or null")
        amplifier_ids.append(row["amplifier_id"])
        amplifier_fields.append(row["field"])
    unique(amplifier_ids, "amplifier identifiers")
    unique(amplifier_fields, "amplifier field codes")

    text_input_keys = []
    for row in data["text_inputs"]:
        require_fields(row, {"key", "label", "field"}, "text input row")
        require(all(isinstance(row[key], str) and row[key] for key in ("key", "label", "field")), "text-input keys, labels and fields must be nonempty")
        text_input_keys.append(row["key"])
    unique(text_input_keys, "text-input keys")
    text_input_fields = {row["field"] for row in data["text_inputs"]}
    amplifier_field_set = set(amplifier_fields)
    require(text_input_fields <= amplifier_field_set, "text inputs must reference defined amplifiers")

    for row in data["amplifier_rules"]:
        require_fields(row, {"symbol_set", "fields"}, "amplifier rule")
        require(row["symbol_set"] in symbol_set_code_set, "amplifier rule refers to an unknown symbol set")
        require(isinstance(row["fields"], list) and all(isinstance(field, str) and field for field in row["fields"]), "amplifier fields must be nonempty strings")
        require(set(row["fields"]) <= text_input_fields, f"amplifier rule {row['symbol_set']} refers to an unavailable text input")
        unique(row["fields"], f"amplifier rule {row['symbol_set']}")
    unique([row["symbol_set"] for row in data["amplifier_rules"]], "amplifier rule symbol sets")
    rule_fields = {field for row in data["amplifier_rules"] for field in row["fields"]}
    require(rule_fields == text_input_fields, "every text input must be allowed by at least one symbol set")

    for row in data["main_icons"]:
        require_fields(row, {"symbol_set", "path", "code6", "remarks"}, "main icon row")
        require(row["symbol_set"] in symbol_set_code_set, "main icon refers to an unknown symbol set")
        require(re.fullmatch(r"\d{6}", row["code6"]) is not None, "main icon code6 values must be six digits")
        require(isinstance(row["path"], str) and row["path"], "main icon labels must be nonempty")
        require(isinstance(row["remarks"], str), "main icon remarks must be strings")
        require(next(item for item in symbol_sets if item["code"] == row["symbol_set"])["main_icon_selectable"], "main icon row belongs to a non-selectable symbol set")
    main_keys = [(row["symbol_set"], row["code6"]) for row in data["main_icons"]]
    unique(main_keys, "main icon keys")
    require(main_keys == sorted(main_keys), "main icons must be sorted by symbol set and code6")

    control_codes = []
    for row in data["control_measures"]:
        require_fields(row, {"label", "code6", "geometry", "remarks"}, "control measure row")
        require(re.fullmatch(r"\d{6}", row["code6"]) is not None, "control-measure codes must be six digits")
        require(isinstance(row["label"], str) and row["label"], "control-measure labels must be nonempty")
        require(row["geometry"] in {"", "Point", "Line", "Area", "Axis", "Corridor"}, "invalid control-measure geometry")
        require(isinstance(row["remarks"], str), "control-measure remarks must be strings")
        control_codes.append(row["code6"])
    unique(control_codes, "control-measure codes")

    for row in data["modifiers"]:
        require_fields(row, {"symbol_set", "table", "label", "code", "category", "remarks"}, "modifier row")
        require(row["symbol_set"] in symbol_set_code_set or row["symbol_set"] == "common", "modifier refers to an unknown symbol set")
        require(row["table"] in {"Modifier1", "Modifier2"}, "modifier table must be Modifier1 or Modifier2")
        require(all(isinstance(row[key], str) for key in ("label", "code", "category", "remarks")), "modifier fields must be strings")
        require(re.fullmatch(r"\d{2,3}", row["code"]) is not None, "modifier codes must contain two or three digits")

    icon_keys = []
    for row in data["icons"]:
        control_point = row["symbol_set"] == "25"
        require_fields(
            row,
            {"symbol_set", "code6", "svg"} | ({"bbox", "labels"} if control_point else set()),
            "icon row",
        )
        if control_point:
            require(
                len(row["bbox"]) == 4 and all(math.isfinite(value) for value in row["bbox"]),
                "control-point bounds must contain four finite numbers",
            )
            for field, slot in row["labels"].items():
                require(field in amplifier_field_set, "control-point label refers to an unknown amplifier")
                require(
                    len(slot) == 4
                    and slot[2] in {"start", "middle", "end"}
                    and all(math.isfinite(slot[index]) for index in (0, 1, 3)),
                    "control-point label slot is invalid",
                )
        require(row["symbol_set"] in symbol_set_code_set, "icon refers to an unknown symbol set")
        require(re.fullmatch(r"\d{6}", row["code6"]) is not None, "icon code6 values must be six digits")
        require(isinstance(row["svg"], str) and "<svg" not in row["svg"], "icon SVG must contain inner markup only")
        icon_keys.append((row["symbol_set"], row["code6"]))
    unique(icon_keys, "icon keys")
    require(icon_keys == sorted(icon_keys), "icons must be sorted by symbol set and code6")

    geometry = data["geometry"]
    require_fields(geometry, {"frames", "position_marker"}, "geometry")
    frame_keys = []
    for row in geometry["frames"]:
        require_fields(row, {"dimension", "affiliation", "shape", "bbox", "path"} if row["shape"] == "path" else {"dimension", "affiliation", "shape", "bbox", "circle"}, "frame geometry")
        require(row["dimension"] in DIMENSIONS and row["affiliation"] in AFFILIATIONS, "frame geometry has an invalid key")
        require(row["shape"] in {"path", "circle"}, "frame geometry has an invalid shape")
        require(isinstance(row["bbox"], list) and len(row["bbox"]) == 4 and all(isinstance(value, (int, float)) and math.isfinite(value) for value in row["bbox"]), "frame bounds must contain four finite numbers")
        if row["shape"] == "path":
            require(isinstance(row["path"], str) and row["path"], "frame path must be nonempty")
        else:
            require(isinstance(row["circle"], list) and len(row["circle"]) == 3 and all(isinstance(value, (int, float)) and math.isfinite(value) for value in row["circle"]), "frame circle must contain three finite numbers")
        frame_keys.append((row["dimension"], row["affiliation"]))
    unique(frame_keys, "frame geometry keys")
    position = geometry["position_marker"]
    require_fields(position, {"shape", "circle", "bbox"}, "position-marker geometry")
    require(position["shape"] == "circle", "position marker must be a circle")
    require(isinstance(position["circle"], list) and len(position["circle"]) == 3 and all(isinstance(value, (int, float)) and math.isfinite(value) for value in position["circle"]), "position-marker circle must contain three finite numbers")
    require(isinstance(position["bbox"], list) and len(position["bbox"]) == 4 and all(isinstance(value, (int, float)) and math.isfinite(value) for value in position["bbox"]), "position-marker bounds must contain four finite numbers")

    palettes = data["palettes"]
    require_fields(palettes, {"fill", "frame"}, "palettes")
    require_fields(palettes["fill"], {"light", "medium", "dark"}, "fill palettes")
    palette_fields = {"friend", "hostile", "neutral", "unknown", "civilian"}
    for name, palette in [*palettes["fill"].items(), ("frame", palettes["frame"])]:
        require_fields(palette, palette_fields, f"palette {name}")
        require(all(isinstance(color, str) and color.startswith("rgb(") and color.endswith(")") for color in palette.values()), f"palette {name} has an invalid color")


def build_legacy_mapping():
    mappings = json.loads(LEGACY_SOURCE.read_text(encoding="utf-8"))
    require(isinstance(mappings, list) and mappings, "legacy mapping must be a nonempty array")
    for index, mapping in enumerate(mappings):
        require_fields(mapping, LEGACY_FIELDS, f"legacy mapping row {index}")
        require(
            all(isinstance(value, str) and value for value in mapping.values()),
            f"legacy mapping row {index} must contain nonempty strings",
        )

    packed = json.dumps(mappings, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
    LEGACY_OUTPUT.parent.mkdir(parents=True, exist_ok=True)
    LEGACY_OUTPUT.write_bytes(gzip.compress(packed, compresslevel=9, mtime=0))
    print(f"{LEGACY_OUTPUT} ({LEGACY_OUTPUT.stat().st_size} bytes)")


def main():
    data = json.loads(SOURCE.read_text(encoding="utf-8"))
    validate(data)
    packed = json.dumps(data, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
    OUTPUT.parent.mkdir(parents=True, exist_ok=True)
    OUTPUT.write_bytes(gzip.compress(packed, compresslevel=9, mtime=0))
    print(f"{OUTPUT} ({OUTPUT.stat().st_size} bytes)")
    build_legacy_mapping()


if __name__ == "__main__":
    main()
