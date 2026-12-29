import importlib.util
import json
import subprocess
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

from PIL import Image, ImageDraw

SCRIPT = Path(__file__).with_name("compare-captures.py")
SPEC = importlib.util.spec_from_file_location("compare_captures", SCRIPT)
COMPARE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(COMPARE)


def fixture(x=2):
    image = Image.new("RGB", (20, 20), "white")
    ImageDraw.Draw(image).rectangle((x, 2, x + 5, 7), fill="black")
    return image


class CompareTests(unittest.TestCase):
    def test_equal_and_perturbed(self):
        metrics, _ = COMPARE.compare_images(fixture(), fixture(), 16)
        self.assertEqual(metrics["foreground_iou"], 1)
        self.assertEqual(metrics["changed_pixels"], 0)
        metrics, _ = COMPARE.compare_images(fixture(), fixture(5), 16)
        self.assertLess(metrics["foreground_iou"], 1)
        self.assertGreater(metrics["changed_pixels"], 0)

    def test_rejects_empty_and_mismatched_captures(self):
        with self.assertRaises(ValueError):
            COMPARE.compare_images(fixture(), Image.new("RGB", (20, 20), "white"), 16)
        with self.assertRaises(ValueError):
            COMPARE.compare_images(fixture(), Image.new("RGB", (10, 10), "black"), 16)

    def test_dark_background_and_transparency(self):
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "transparent.png"
            image = Image.new("RGBA", (20, 20))
            ImageDraw.Draw(image).rectangle((2, 2, 7, 7), fill="white")
            image.save(path)
            rendered = COMPARE.load_image(path, (0, 0, 0))
            metrics, _ = COMPARE.compare_images(rendered, rendered, 16, (0, 0, 0))
            self.assertEqual(metrics["reference_foreground"], 36)
            self.assertEqual(metrics["foreground_iou"], 1)

    def test_gallery_and_missing_capture(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            for name in ("reference", "felrax"):
                (root / name).mkdir()
                fixture().save(root / name / "Example.png")
            (root / "catalog.csv").write_text("name\nExample\nMissing\n")
            result = subprocess.run(
                [sys.executable, str(SCRIPT), "--catalog", str(root / "catalog.csv"),
                 "--reference", str(root / "reference"), "--felrax", str(root / "felrax"),
                 "--output", str(root / "output")],
                capture_output=True, text=True, check=False,
            )
            self.assertEqual(result.returncode, 1)
            manifest = json.loads((root / "output" / "manifest.json").read_text())
            self.assertEqual([item["status"] for item in manifest["captures"]], ["captured", "error"])
            self.assertTrue(all(item["review"] == "pending" for item in manifest["captures"]))
            self.assertTrue((root / "output" / "Example" / "diff.png").exists())

    def test_review_is_invalidated_when_capture_changes(self):
        import hashlib
        import csv

        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            directory = root / "Example"
            directory.mkdir()
            for renderer in ("reference", "felrax"):
                fixture().save(directory / f"{renderer}.png")
            (root / "manifest.json").write_text(json.dumps({
                "captures": [{"name": "Example", "status": "captured"}],
            }))
            (root / "catalog.csv").write_text("name\nExample\n")
            with (root / "reviews.csv").open("w", newline="") as file:
                writer = csv.DictWriter(file, fieldnames=[
                    "name", "decision", "reviewer", "notes", "reference_sha256", "felrax_sha256",
                ])
                writer.writeheader()
                writer.writerow({
                    "name": "Example", "decision": "pass", "reviewer": "test", "notes": "match",
                    **{f"{renderer}_sha256": hashlib.sha256(
                        (directory / f"{renderer}.png").read_bytes()
                    ).hexdigest() for renderer in ("reference", "felrax")},
                })
            command = [sys.executable, str(SCRIPT.with_name("check-reviews.py")),
                       "--captures", str(root), "--catalog", str(root / "catalog.csv"),
                       "--reviews", str(root / "reviews.csv")]
            self.assertEqual(subprocess.run(command, capture_output=True).returncode, 0)
            archive = root / "captures.zip"
            with zipfile.ZipFile(archive, "w") as file:
                file.write(root / "manifest.json", "manifest.json")
                for renderer in ("reference", "felrax"):
                    file.write(directory / f"{renderer}.png", f"Example/{renderer}.png")
            zipped = command.copy()
            zipped[zipped.index("--captures") + 1] = str(archive)
            self.assertEqual(subprocess.run(zipped, capture_output=True).returncode, 0)
            fixture(5).save(directory / "felrax.png")
            result = subprocess.run(command, capture_output=True, text=True)
            self.assertEqual(result.returncode, 1)
            self.assertIn("1 stale", result.stdout)


if __name__ == "__main__":
    unittest.main()
