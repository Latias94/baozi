"""Assemble the static GitHub Pages bundle for Baozi (`/` landing + `/demo/` WASM workbench)."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import urllib.request
import zipfile


WEB_DIR = Path(__file__).resolve().parent
SITE_DIR = WEB_DIR / "site"
WASM_DIR = WEB_DIR / "demo" / "wasm"
APP_DIR = WEB_DIR / "demo" / "app"
DIST_DIR = WEB_DIR / "dist"
CACHE_DIR = WEB_DIR / ".cache" / "showcase"

KHRONOS_COMMIT = "e124e8d8d7330a5372bc2b4d00d39a4a9d7997ea"
KHRONOS_BASE = f"https://raw.githubusercontent.com/KhronosGroup/glTF-Sample-Assets/{KHRONOS_COMMIT}"

UPSTREAM_FILES: list[tuple[str, str, str]] = [
    (
        "Models/DamagedHelmet/glTF-Binary/DamagedHelmet.glb",
        "damaged-helmet.glb",
        "a1e3b04de97b11de564ce6e53b95f02954a297f0008183ac63a4f5974f6b32d8",
    ),
    (
        "Models/DragonAttenuation/glTF-Binary/DragonAttenuation.glb",
        "dragon-attenuation.glb",
        "ec97df715d4207c0e39b60c329db43032872794df60e1279b7652314cf0a999e",
    ),
    (
        "Models/ToyCar/glTF-Binary/ToyCar.glb",
        "toy-car.glb",
        "01a60862de55cd4b9f3acfab0b0def86451800f9c42467fcd61052c16cb9838c",
    ),
    (
        "Models/Fox/glTF-Binary/Fox.glb",
        "fox-animated.glb",
        "d97044e701822bac5a62696459b27d7b375aada5de8574ed4362edbba94771f7",
    ),
    (
        "Models/CesiumMilkTruck/glTF-Draco/CesiumMilkTruck.gltf",
        "milk-truck-draco/CesiumMilkTruck.gltf",
        "f2ed3e8c0cf73bd73709fe7ff62b5d29afd49f48cdac6a59674291e6e40e503d",
    ),
    (
        "Models/CesiumMilkTruck/glTF-Draco/CesiumMilkTruck_data.bin",
        "milk-truck-draco/CesiumMilkTruck_data.bin",
        "a9ec68ba84a345ccb5509c324a013b471c8d1ea96ac305a273c0d3332aacc373",
    ),
    (
        "Models/CesiumMilkTruck/glTF-Draco/CesiumMilkTruck.jpg",
        "milk-truck-draco/CesiumMilkTruck.jpg",
        "5041b9dcdc5c1587648d829fee1f2e4df373befb29aaf15742d39f83d64e7e2e",
    ),
    (
        "Models/CesiumMan/glTF-Binary/CesiumMan.glb",
        "cesium-man.glb",
        "b7001eaeea8254bd44773bcd247e78696d94169388fbb2a1800fc69434e777d9",
    ),
    (
        "Models/SheenChair/glTF-Binary/SheenChair.glb",
        "sheen-chair.glb",
        "f0af2a2b102d28d540236306ae19f8fb36842df76bd38cf76f063f9bd2853399",
    ),
    (
        "Models/GlassHurricaneCandleHolder/glTF-Binary/GlassHurricaneCandleHolder.glb",
        "candle-holder.glb",
        "add23791ee6f5f550b94a21232a323720c92c20d280f4f7d19cf954234f0b7b8",
    ),
]

SHOWCASE_MANIFEST = [
    {
        "id": "damaged-helmet",
        "label": "Damaged Sci-Fi Helmet (GLB / Full PBR + Emissive)",
        "file": "damaged-helmet.glb",
        "tag": "PBR",
        "summary": "Battle-damaged sci-fi helmet with albedo, normal, metallic-roughness, occlusion, and emissive maps.",
        "credit": "theblueturtle_ (original) and ctxwing (glTF remake)",
        "license": "CC BY-NC 4.0 and CC BY 4.0, respectively",
        "lighting": "dramatic",
    },
    {
        "id": "dragon-attenuation",
        "label": "Translucent Dragon (GLB / Transmission + Volume)",
        "file": "dragon-attenuation.glb",
        "tag": "GLASS",
        "summary": "Refractive dragon showcasing KHR_materials_transmission, volume attenuation, IOR, and dense Meshlets.",
        "credit": (
            "Stanford University Computer Graphics Laboratory (original dragon, 1996), "
            "Morgan McGuire (conversion and cleanup, 2017), and Adobe (cloth backdrop, 2021). "
            "Distributed by Khronos glTF Sample Assets."
        ),
        "license": "Stanford Graphics Library terms (LicenseRef-Stanford-Graphics, dragon) AND CC0-1.0 (cloth backdrop)",
        "lighting": "studio",
    },
    {
        "id": "toy-car",
        "label": "Toy Car (GLB / Clearcoat + Sheen + Transmission)",
        "file": "toy-car.glb",
        "tag": "LOBE",
        "summary": "Multi-lobe PBR showcase exercising Clearcoat, Sheen, Specular, and Transmission material audits.",
        "credit": "Blender Foundation / Khronos glTF-Sample-Assets",
        "license": "CC-BY-4.0",
        "lighting": "warm",
    },
    {
        "id": "fox-animated",
        "label": "Animated Fox (GLB / Skinned + 3 Clips)",
        "file": "fox-animated.glb",
        "tag": "ANIM",
        "summary": "Rigged character with Survey, Walk, and Run skeletal animation clips.",
        "credit": (
            "PixelMannen (original model, 2014), tomkranis (rigging and animation, 2014), "
            "and @AsoboStudio and @scurest (glTF conversion, 2017)"
        ),
        "license": "CC0-1.0 (original model) AND CC-BY-4.0 (rigging, animations, and glTF conversion)",
        "lighting": "warm",
    },
    {
        "id": "milk-truck-draco",
        "label": "Cesium Milk Truck (ZIP / Draco 2.2 Compressed)",
        "file": "milk-truck-draco.zip",
        "tag": "DRACO",
        "summary": "Multi-file ZIP archive decoded via ZipAssetIo and Baozi's pure-Rust Draco 2.2 mesh decoder.",
        "credit": "Cesium / Khronos glTF-Sample-Assets",
        "license": "CC-BY-4.0",
        "lighting": "studio",
    },
    {
        "id": "astronaut-walk-usdz",
        "label": "Walking Astronaut (OpenUSD .usdz / UsdSkel Anim)",
        "file": "astronaut-walk.usdz",
        "tag": "USDZ",
        "summary": "64-byte-aligned OpenUSD package with UsdSkel skeletal walking animation round-tripped by Baozi.",
        "credit": "Cesium (converted via baozi UsdExporter)",
        "license": "CC-BY-4.0",
        "lighting": "studio",
    },
    {
        "id": "candle-holder-usdz",
        "label": "Glass Candle Holder (OpenUSD .usdz / Brass + PBR)",
        "file": "candle-holder.usdz",
        "tag": "USDZ",
        "summary": "OpenUSD static PBR brass and glass candle holder exported cleanly with Baozi's UsdExporter.",
        "credit": "Eric Chadwick / Wayfair (via baozi UsdExporter)",
        "license": "CC-BY-4.0",
        "lighting": "warm",
    },
    {
        "id": "velvet-chair-obj-zip",
        "label": "Velvet Studio Chair (ZIP / OBJ + MTL + Textures)",
        "file": "velvet-chair-obj.zip",
        "tag": "ZIP+OBJ",
        "summary": "Multi-file OBJ + MTL + texture bundle unpacked via ZipAssetIo, ideal for WebP/KTX2 transcoding.",
        "credit": "Wayfair / Khronos (converted via baozi ObjExporter)",
        "license": "CC-BY-4.0",
        "lighting": "warm",
    },
    {
        "id": "baozi-steamer",
        "label": "Baozi Steamer Mascot (GLB / Morph Target)",
        "file": "baozi-steamer.glb",
        "tag": "MORPH",
        "summary": "Pleated Baozi mascot with bamboo steamer, orbiting brass halo, and interactive SteamPuff morph slider.",
        "credit": "Baozi Project",
        "license": "MIT OR Apache-2.0",
        "lighting": "warm",
    },
    {
        "id": "precision-gear",
        "label": "16T Spur Gear (3MF / Watertight CAD)",
        "file": "precision-gear.3mf",
        "tag": "3MF",
        "summary": "Strictly watertight manifold CAD gear demonstrating double-precision surface area and signed volume.",
        "credit": "Baozi Project",
        "license": "MIT OR Apache-2.0",
        "lighting": "bright",
    },
    {
        "id": "diagnostic-stress",
        "label": "Canopy Stress Test (OBJ / Strict vs Lenient)",
        "file": "diagnostic-stress.obj",
        "tag": "DIAG",
        "summary": "Intentional missing MTL, open shell boundary, and degenerate/duplicate faces to test Strict vs Lenient.",
        "credit": "Baozi Project",
        "license": "MIT OR Apache-2.0",
        "lighting": "studio",
        "defaultStrict": False,
    },
]


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def run(cmd: list[str], cwd: Path, env: dict[str, str] | None = None) -> None:
    print(f"+ ({cwd.relative_to(WEB_DIR.parent)}) {' '.join(cmd)}", flush=True)
    subprocess.run(cmd, cwd=cwd, env=env, check=True)


def fetch_upstream_showcase() -> None:
    CACHE_DIR.mkdir(parents=True, exist_ok=True)
    for rel_url, rel_dest, expected_sha in UPSTREAM_FILES:
        dest = CACHE_DIR / rel_dest
        dest.parent.mkdir(parents=True, exist_ok=True)
        if dest.is_file() and sha256_file(dest) == expected_sha:
            continue
        url = f"{KHRONOS_BASE}/{rel_url}"
        print(f"+ fetch {url}", flush=True)
        req = urllib.request.Request(url, headers={"User-Agent": "baozi-pages-builder"})
        with urllib.request.urlopen(req, timeout=60) as resp:
            data = resp.read()
        actual = hashlib.sha256(data).hexdigest()
        if actual != expected_sha:
            raise RuntimeError(
                f"SHA-256 mismatch for {rel_dest}: expected {expected_sha}, got {actual}"
            )
        dest.write_bytes(data)


def stage_showcase_samples(samples_dir: Path, locked: bool) -> None:
    fetch_upstream_showcase()
    for name in (
        "damaged-helmet.glb",
        "dragon-attenuation.glb",
        "toy-car.glb",
        "fox-animated.glb",
    ):
        shutil.copy2(CACHE_DIR / name, samples_dir / name)

    # Pack Draco glTF + bin + texture as Stored ZIP for ZipAssetIo showcase.
    draco_dir = CACHE_DIR / "milk-truck-draco"
    draco_zip = samples_dir / "milk-truck-draco.zip"
    with zipfile.ZipFile(draco_zip, "w", compression=zipfile.ZIP_STORED) as zf:
        for entry in sorted(draco_dir.iterdir()):
            zf.write(entry, arcname=entry.name)

    cmd = ["cargo", "run", "--features", "showcase-tools", "--bin", "prepare_showcase"]
    if locked:
        cmd.append("--locked")
    cmd.extend(["--", str(CACHE_DIR), str(samples_dir)])
    run(cmd, WASM_DIR)

    manifest_path = samples_dir / "manifest.json"
    local_manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    motion_and_robotics = [entry for entry in local_manifest if entry["tag"] in {"BVH", "URDF", "MJCF"}]
    live_manifest = [*SHOWCASE_MANIFEST, *motion_and_robotics]
    manifest_path.write_text(
        json.dumps(live_manifest, indent=2) + "\n", encoding="utf-8"
    )
    # Remove offline-only sample files not referenced by the live showcase manifest.
    referenced = {entry["file"] for entry in live_manifest} | {"manifest.json"}
    for existing in list(samples_dir.iterdir()):
        if existing.is_file() and existing.name not in referenced:
            existing.unlink()
    print(f"Wrote {len(live_manifest)} showcase entries to {manifest_path}")


def build_wasm(locked: bool, *, offline: bool = False) -> None:
    cmd = ["wasm-pack", "build", "--target", "web", "--release", "--out-dir", "pkg"]
    if offline:
        cmd.extend(["--mode", "no-install"])
    if locked:
        cmd.extend(["--", "--locked"])
    run(cmd, WASM_DIR)


def build_app(install_ci: bool, *, offline: bool = False) -> None:
    npm = "npm.cmd" if os.name == "nt" else "npm"
    if install_ci or offline or not (APP_DIR / "node_modules").is_dir():
        cmd = [npm, "ci" if install_ci or offline else "install"]
        if offline:
            cmd.append("--offline")
        run(cmd, APP_DIR)
    run([npm, "run", "build"], APP_DIR)


def assemble(include_showcase: bool, locked: bool) -> None:
    from scripts.bundle_cli_licenses import workbench_license_notices

    notices = workbench_license_notices(WASM_DIR, APP_DIR / "node_modules" / "three")
    if DIST_DIR.exists():
        shutil.rmtree(DIST_DIR)
    DIST_DIR.mkdir(parents=True)

    for entry in SITE_DIR.iterdir():
        target = DIST_DIR / entry.name
        if entry.is_dir():
            shutil.copytree(entry, target)
        else:
            shutil.copy2(entry, target)

    shutil.copytree(APP_DIR / "dist", DIST_DIR / "demo")
    (DIST_DIR / "THIRD_PARTY_NOTICES.md").write_text(notices, encoding="utf-8")
    if include_showcase:
        stage_showcase_samples(DIST_DIR / "demo" / "samples", locked=locked)
    (DIST_DIR / ".nojekyll").write_text("", encoding="utf-8")
    print(f"Assembled GitHub Pages artifact at {DIST_DIR}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--skip-wasm", action="store_true", help="Reuse existing web/demo/wasm/pkg")
    parser.add_argument("--offline", action="store_true", help="Use cached dependencies and skip external showcase assets")
    parser.add_argument("--locked", action="store_true", help="Pass --locked to cargo builds")
    parser.add_argument("--ci", action="store_true", help="Use npm ci before building the SPA")
    args = parser.parse_args()

    cargo_offline = os.environ.get("CARGO_NET_OFFLINE")
    if args.offline:
        # Both wasm-pack and the license collector invoke Cargo.
        os.environ["CARGO_NET_OFFLINE"] = "true"
    try:
        if not args.skip_wasm:
            build_wasm(locked=args.locked, offline=args.offline)
        build_app(install_ci=args.ci, offline=args.offline)
        assemble(include_showcase=not args.offline, locked=args.locked)
    finally:
        if args.offline:
            if cargo_offline is None:
                del os.environ["CARGO_NET_OFFLINE"]
            else:
                os.environ["CARGO_NET_OFFLINE"] = cargo_offline


if __name__ == "__main__":
    sys.path.insert(0, str(WEB_DIR.parent))
    main()
