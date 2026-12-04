---
name: baozi
description: Inspect, validate, diff, condition, bake, and convert 3D assets (GLB/glTF/VRM, FBX, OpenUSD, OBJ, PLY, STL, 3MF, COLLADA, BVH, URDF, MJCF) using the pure-Rust `baozi` CLI with structured JSON diagnostics and deterministic exit codes.
---

# Baozi 3D Asset CLI Skill

Use `baozi` to audit, repair, normalize, bake, transcode, and convert 3D assets from the command line without launching a heavy DCC GUI. All machine-facing subcommands emit clean JSON on `stdout` (`--json`), route human diagnostics/errors to `stderr`, and never emit ANSI escape codes when piped or in JSON mode.

## Install or Locate `baozi`

Check availability first:

```sh
baozi --version
baozi formats --json
```

If not installed:

- **Prebuilt binaries (fastest):** download the platform archive from [GitHub Releases](https://github.com/Latias94/baozi/releases) and verify `SHA256SUMS`.
- **Cargo Binstall:** `cargo binstall baozi-cli`
- **Cargo (Rust 1.95+):** `cargo install --locked baozi-cli`
- **Nix:** `nix run --no-write-lock-file github:Latias94/baozi#baozi -- formats`
- **Bindings (if scripting instead of CLI):** Python `pip install baozi3d` / TypeScript `npm install @baozi3d/wasm`.

## Core Agent Workflow (Inspect -> Validate -> Dry-Run -> Convert -> Verify)

Follow this deterministic loop when conditioning any incoming 3D asset (including neural-generated or DCC-exported GLB/FBX/OBJ files):

### 1. Discover scenes and external dependencies (no geometry decode)

```sh
baozi list-scenes input.glb --json
baozi list-deps input.gltf --json
```

Use `--scene INDEX` (zero-based) on `inspect`, `validate`, and `convert` when a glTF/GLB/VRM contains multiple scenes.

### 2. Inspect topology, bounds, conventions, and defects

```sh
baozi inspect input.glb --quality --features --tree --json
```

Key fields to check in the JSON report:

- `scene_space`: `handedness`, `up_axis`, `front_axis`, `unit_scale_to_meters`, `front_face_winding`, `uv_origin`.
- `bounds`: base-pose world AABB (`min` / `max`). Check whether the asset is off-origin, floating (`min[1] != 0` in `+Y` up), or scaled abnormally (e.g. millimeters imported as meters).
- `counts` vs `quality`: `counts.triangles` counts each stored primitive once; `quality.triangle_count` counts evaluated base-pose placements (instanced meshes appear multiplied in `quality`).
- `quality`: `is_watertight`, `boundary_edges`, `non_manifold_edges`, `non_manifold_vertices`, `inconsistent_winding_edges`, `degenerate_triangles`, `duplicate_triangles`, `signed_volume` (negative on closed meshes indicates inverted winding).
- `diagnostics`: structured `{severity, code, message, location}` records from import.

### 3. Strict validation (single file or batch)

```sh
baozi validate input.glb --strict --json
baozi validate a.glb b.fbx c.obj --strict --json
```

- Single input exits `0` with `{"valid": true, ...}` on `stdout`, or exits `1` with plain text on `stderr` (and empty `stdout`).
- Multiple inputs always write a single batch JSON summary (`valid`, `total`, `passed`, `failed`, `files[]`) to `stdout` and exit `1` if any file fails.

### 4. Preview conversion and export losses with `--dry-run`

Always test conversions in memory first to inspect encoded size, sidecar count, and representation losses before touching disk:

```sh
baozi convert input.glb out.glb \
  --preset web \
  --ground \
  --normalize-extent 1.0 \
  --dry-run \
  --json
```

Inspect `output_bytes`, `sidecar_count`, and `diagnostics.{import,postprocess,export}`:

- **Texture size caveat:** `--preset web` routes opaque color textures to JPEG and other textures (normal, metallic-roughness, occlusion, alpha) to **lossless WebP**, which can inflate assets whose source maps were lossy JPEG. Override explicitly when needed, e.g. `--texture-format preserve`, `--texture-format jpeg --jpeg-quality 85`, `--texture-format png`, or `--texture-format ktx2`.
- **Viewer compatibility caveat:** `--compress meshopt`, `--texture-format webp`, and `--texture-format ktx2` require `EXT_meshopt_compression`, `EXT_texture_webp`, and `KHR_texture_basisu` in downstream viewers (no fallback copies are written). For universal compatibility, pass `--compress none --texture-format png` (or `jpeg`).
- **Loss enforcement:** default `--loss-policy lenient` reports representation losses as warnings in `diagnostics.export` (for example, `usd.material_factors` when exporting `KHR_materials_sheen` to USDZ). Pass `--loss-policy strict` to fail on any export loss.

### 5. Write output and verify round-trip

```sh
baozi convert input.glb out.glb \
  --preset web \
  --ground \
  --normalize-extent 1.0 \
  --threads 0 \
  --json

baozi validate out.glb --strict --json
baozi inspect out.glb --quality --json
```

Compare two versions (topology, materials, bounds, and optionally animated world-space pose at time `SEC`):

```sh
baozi diff before.glb after.glb --json
baozi diff before.glb after.glb --pose-at 0.5 --clip 0 --tolerance 0.001 --json
```

Note: `baozi diff` exits with status **`3`** when scenes differ (not `1`).

## Common Recipes

| Goal | Command |
| :--- | :--- |
| Ground asset on `Y=0` and fit longest side to 1 m | `baozi convert in.glb out.glb --ground --normalize-extent 1.0 --json` |
| Simplify mesh to ~25% triangles (preserves UV/material seams) | `baozi convert in.glb out.glb --simplify 0.25 --optimize --json` |
| Convert FBX/OBJ/USD to GPU-conditioned GLB | `baozi convert in.fbx out.glb --preset gpu --threads 0 --json` |
| Bake an animated pose at `t = 0.5s` to static GLB/STL | `baozi convert anim.glb pose.glb --bake-frame 0.5 --bake-clip 0 --json` |
| Convert to Unity/Unreal/Blender coordinate conventions (non-glTF outputs) | `baozi convert in.glb out.obj --space unity --json` |
| Export USDZ and inspect Preview Surface losses | `baozi convert in.glb out.usdz --dry-run --json` |
| Enforce strict DoS limits on untrusted inputs | `baozi validate untrusted.glb --strict --max-file-bytes 52428800 --max-vertices 500000 --json` |

## Important Constraints and Caveats

- **glTF/GLB space and units:** glTF and GLB always use standard glTF axes (`+Y` up, `+Z` front, right-handed, CCW, top-left UV) and meters; `--space` only accepts `gltf` and `--unit` only accepts `m` for `.gltf`/`.glb` outputs.
- **Anchor mutual exclusion:** choose either `--center` or `--ground` (they conflict).
- **Sidecar safety:** OBJ, USDA, and USDC may emit sibling files; conflicting regular sidecars error unless `-f` / `--overwrite` is passed.
- **What `baozi` currently does not perform:** `baozi` is a geometry/scene/texture conditioning and diagnostics engine, not a viewport renderer or interactive CAD modeler. It verifies numeric bounds, topology, winding, animations, and export fidelity, but cannot visually inspect silhouette orientation or lighting appearance on its own.

## Exit Codes

| Code | Meaning |
| :--- | :--- |
| `0` | Success (or `diff` matched) |
| `1` | Operation failed (import, validation, bake, postprocess, or export error) |
| `2` | Invalid command-line arguments |
| `3` | `diff` completed and found differences |
| `130` | Interrupted (`Ctrl-C`) |
