#!/usr/bin/env python3
"""Inspect one 3D asset or a directory of assets and export GLB files."""

from __future__ import annotations

import argparse
import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
from typing import Literal

import baozi3d


TRIANGLE_OBJ = """\
o Triangle
v 0 0 0
v 1 0 0
v 0 1 0
vn 0 0 1
f 1//1 2//1 3//1
"""
SCENE_EXTENSIONS = {
    ".3mf", ".bvh", ".dae", ".fbx", ".glb", ".gltf", ".mjcf", ".obj", ".ply",
    ".stl", ".urdf", ".usd", ".usda", ".usdc", ".usdz", ".vrm", ".xml",
}


def show_progress(event: baozi3d.ProgressEvent) -> None:
    progress = "" if event.fraction is None else f" {event.fraction:.0%}"
    asset = f" {event.path}" if event.path else ""
    print(f"{event.stage}{progress}{asset}", file=sys.stderr)


def inspect_and_convert(
    source: Path,
    destination: Path,
    compression: Literal["none", "meshopt"],
    json_only: bool,
) -> dict[str, object]:
    token = baozi3d.CancellationToken()
    limits = baozi3d.ImportLimits(max_file_bytes=64 * 1024**2, max_total_bytes=128 * 1024**2)
    report = baozi3d.load_file(source, limits=limits, cancellation=token, on_progress=show_progress)
    scene = report.scene
    quality = scene.quality(cancellation=token)
    features = scene.inspect_features()
    out = scene.export_file(
        destination, compression=compression, cancellation=token, on_progress=show_progress,
    )

    if not json_only:
        print(f"{source} -> {destination}")
        print(f"Scene space {scene.space}")
        print(quality)
        print(f"Features {features}")
        print(f"Import has warnings {report.has_warnings}")
        print(f"Export has losses {out.has_losses}, is lossless {out.is_lossless}")
        print(f"Sidecars {out.written_sidecars}")

    return {
        "input": str(source),
        "output": str(destination),
        "format": report.format,
        "space": str(scene.space),
        "quality": {
            "vertex_count": quality.vertex_count,
            "triangle_count": quality.triangle_count,
            "boundary_edges": quality.boundary_edges,
            "non_manifold_edges": quality.non_manifold_edges,
            "non_manifold_vertices": quality.non_manifold_vertices,
            "inconsistent_winding_edges": quality.inconsistent_winding_edges,
            "degenerate_triangles": quality.degenerate_triangles,
            "duplicate_triangles": quality.duplicate_triangles,
            "is_watertight": quality.is_watertight,
            "surface_area": quality.surface_area,
            "signed_volume": quality.signed_volume,
        },
        "features": features,
        "has_warnings": report.has_warnings,
        "export": {
            "has_losses": out.has_losses,
            "is_lossless": out.is_lossless,
            "loss_occurred": out.loss_occurred,
            "diagnostics_truncated": out.diagnostics_truncated,
            "written_sidecars": out.written_sidecars,
        },
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input", type=Path, nargs="?", metavar="INPUT_DIR_OR_FILE")
    parser.add_argument("--out", type=Path, metavar="DIR")
    parser.add_argument("--compression", choices=("none", "meshopt"), default="none")
    parser.add_argument("--json", action="store_true", help="Print a JSON report to stdout.")
    args = parser.parse_args()

    try:
        with TemporaryDirectory(prefix="baozi-example-") as directory:
            scratch = Path(directory)
            source = args.input
            if source is None:
                source = scratch / "triangle.obj"
                source.write_text(TRIANGLE_OBJ, encoding="ascii")
            output = args.out or ((scratch if args.input is None else Path.cwd()) / "converted")

            if source.is_dir():
                sources = sorted(path for path in source.iterdir()
                                 if path.is_file() and path.suffix.lower() in SCENE_EXTENSIONS)
            else:
                sources = [source]
            if not sources:
                raise ValueError(f"No supported scene files in {source}")
            destinations = [output / path.with_suffix(".glb").name for path in sources]
            if len({path.name.casefold() for path in destinations}) != len(destinations):
                raise ValueError("Several inputs share an output name. Convert them individually.")
            if {path.resolve() for path in sources}.intersection(path.resolve() for path in destinations):
                raise ValueError("An output would replace an input. Choose a different --out directory.")
            output.mkdir(parents=True, exist_ok=True)

            reports = [inspect_and_convert(path, dest, args.compression, args.json)
                       for path, dest in zip(sources, destinations)]
            if args.json:
                print(json.dumps(reports, indent=2))
    except baozi3d.BaoziError as error:
        parser.exit(1, f"{error.code} {error}\n")
    except (OSError, ValueError) as error:
        parser.exit(1, f"{error}\n")


if __name__ == "__main__":
    main()
