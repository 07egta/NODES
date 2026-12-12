#!/usr/bin/env python3
"""Strict PNG baseline checker, independent of UI implementation.

No image capture is performed here. A missing baseline/actual is a hard failure.
"""
import argparse
import json
from pathlib import Path
import sys
import tempfile

from PIL import Image, ImageChops


def verify(manifest: Path, actual: Path):
    spec = json.loads(manifest.read_text(encoding="utf-8"))
    if spec.get("version") != 1 or len(spec.get("cases", [])) == 0:
        raise ValueError("missing or invalid cases manifest")
    seen = set()
    output = []
    for case in spec["cases"]:
        name = case["name"]
        if name in seen or not name.replace("-", "").replace("_", "").isalnum():
            raise ValueError(f"duplicate or unsafe case: {name}")
        seen.add(name)
        if case["dpi"] not in (100, 125, 150, 200) or case["theme"] not in ("dark", "light"):
            raise ValueError(f"invalid case metadata: {name}")
        width, height = case["width"], case["height"]
        if not (isinstance(width, int) and isinstance(height, int) and width > 0 and height > 0):
            raise ValueError(f"invalid size: {name}")
        budget = case.get("max_different_pixels", 0)
        if not isinstance(budget, int) or budget < 0 or budget > width * height:
            raise ValueError(f"invalid pixel budget: {name}")
        baseline = manifest.parent / "png" / (name + ".png")
        captured = actual / (name + ".png")
        if not baseline.is_file() or not captured.is_file():
            raise FileNotFoundError(f"{name}: baseline or actual PNG missing ({baseline}, {captured})")
        with Image.open(baseline) as reference, Image.open(captured) as observed:
            reference.load()
            observed.load()
            expected_size = (width, height)
            if reference.size != expected_size or observed.size != expected_size:
                raise ValueError(f"{name}: image dimensions differ from {expected_size}")
            if reference.format != "PNG" or observed.format != "PNG":
                raise ValueError(f"{name}: images must be PNG")
            rgba_reference, rgba_observed = reference.convert("RGBA"), observed.convert("RGBA")
            diff = ImageChops.difference(rgba_reference, rgba_observed)
            changed = sum(1 for px in diff.getdata() if any(px))
            output.append({"name": name, "different_pixels": changed, "budget": budget,
                           "pass": changed <= budget})
    return output


def self_test():
    with tempfile.TemporaryDirectory() as temporary:
        root = Path(temporary)
        (root / "png").mkdir()
        (root / "actual").mkdir()
        spec = {"version": 1, "cases": [{"name": "proof", "width": 2, "height": 2,
                                          "dpi": 100, "theme": "dark"}]}
        manifest = root / "baseline.json"
        manifest.write_text(json.dumps(spec), encoding="utf-8")
        try:
            verify(manifest, root / "actual")
            raise AssertionError("missing images should fail")
        except FileNotFoundError:
            pass
        Image.new("RGBA", (2, 2), (0, 0, 0, 255)).save(root / "png" / "proof.png")
        Image.new("RGBA", (2, 2), (0, 0, 0, 255)).save(root / "actual" / "proof.png")
        assert verify(manifest, root / "actual")[0]["pass"]
        Image.new("RGBA", (2, 2), (255, 0, 0, 255)).save(root / "actual" / "proof.png")
        result = verify(manifest, root / "actual")[0]
        assert result["different_pixels"] == 4 and not result["pass"]
    print("PNG comparison contract self-test passed")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--manifest", type=Path)
    parser.add_argument("--actual", type=Path)
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    try:
        if args.self_test:
            self_test()
            return 0
        if args.manifest is None or args.actual is None:
            parser.error("--manifest and --actual are required")
        results = verify(args.manifest, args.actual)
        print(json.dumps(results, indent=2, ensure_ascii=False))
        return 0 if all(r["pass"] for r in results) else 1
    except (ValueError, KeyError, FileNotFoundError, OSError, AssertionError) as error:
        print(f"Visual baseline check failed: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
