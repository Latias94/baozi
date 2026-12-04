---
name: baozi
description: Build 3D assets from procedural Recipe v1 JSON. Audit, preview, compare, convert, and condition 3D assets for engine delivery with the `baozi` CLI.
---

# Baozi 3D Asset CLI Skill

Read `baozi` reports from stdout with `--json` and check the process status. Progress and operational errors go to stderr.

## Install or Locate `baozi`

Check which formats and engine targets are available. `build`, `lint`, `render`, `--target`, and `--normal-handedness` require `baozi >= 0.2.0` or a source build from this branch. `v0.1.1` includes `inspect`, `validate`, `diff`, `convert`, `list-scenes`, and `list-deps`.

```sh
baozi --version
baozi formats --json
```

Install the CLI using one of these channels.

- Download a platform archive and verify it against `SHA256SUMS`. [GitHub Releases](https://github.com/Latias94/baozi/releases)
- Run `cargo binstall baozi-cli`, or `cargo install --locked baozi-cli` with Rust 1.95 or later (prior to `v0.2.0`, install from a source checkout with `cargo install --locked --path crates/baozi-cli`).
- Run `nix run --no-write-lock-file github:Latias94/baozi#baozi -- formats` through Nix.
- For scripting, install the Python binding with `pip install baozi3d` or the TypeScript binding with `npm install @baozi3d/wasm`.

## Build procedural geometry

Save this Recipe v1 JSON as `box.recipe.json`. Each definition uses a snake_case `op` tag, and each root places a definition by `source`.

```json
{
  "schema_version": 1,
  "defs": {"body": {"op": "box", "size": [1, 1, 1]}},
  "roots": [{"source": "body", "ground": true}]
}
```

```sh
baozi build box.recipe.json --out box.glb --lint --fail-on warning --dry-run --json
```

Check `diagnostics`, the lint findings, and `planned_files`. A dry run returns an empty `written_files` list. Once the plan meets the delivery requirements, rerun without `--dry-run`, check each planned path in `written_files`, and inspect `box.glb` with `baozi inspect box.glb --json`.

For engine targets, PNG previews, and external asset resolution, see the build reference. [Baozi CLI README](crates/baozi-cli/README.md#build-from-a-recipe)

## Core Agent Workflow

Choose a delivery target from `unity`, `unreal`, `godot`, `bevy`, or `web`. The examples use `web`.

### 1. Audit the input

```sh
baozi lint input.glb --target web --json
```

Read `findings[].code` and `hint`, then check `metrics` for signed volume, `min_up_meters`, and physical extents. Use `images` for header-level texture dimensions, usages, and external references. Add `--for-export usdz` or another output extension to see exact export loss codes. Use `--fail-on warning` to gate delivery on warnings and errors. Lint writes its report even when findings make it exit `1`.

### 2. Render geometry previews

```sh
baozi render input.glb preview.png --layout quad --mode clay,normals --json
```

Open `preview-clay.png` and `preview-normals.png` to check silhouette, orientation, ground contact, and backfaces in front, right, top, and isometric views. Read `outputs[].coverage` for rendered triangles, backfacing pixels, and unrendered points or lines. `wireframe` shows triangle edges and `meshlets` colors meshlet partitions. All four modes run on the CPU with zero GPU dependencies. Pair with a lightweight viewer such as F3D or a DCC/engine when you also need shaded PBR textured look development or raytracing.

Use `--pose-at SEC --clip INDEX` on both `lint` and `render` to check the same animated pose. Clip indices are zero-based.

### 3. Simulate conversion, write, and verify

```sh
baozi convert input.glb out.glb --target web --ground --normalize-extent 1.0 --dry-run --json
```

Check `output_bytes`, `sidecar_count`, and `diagnostics.{import,postprocess,export}`. Choose `--loss-policy strict` if any export loss should block delivery. When the result meets the delivery requirements, repeat the conversion without `--dry-run` and check the written asset.

```sh
baozi convert input.glb out.glb --target web --ground --normalize-extent 1.0 --json
baozi lint out.glb --target web --json
baozi render out.glb conditioned.png --layout quad --mode clay,normals --json
baozi validate out.glb --strict --json
```

Check that the output findings and PNGs show the intended corrections. For the grounding and scale example, look for `metrics.min_up_meters` near zero and `metrics.max_extent_meters` near 1.0.

## Engine targets

Targets default to the `quality` pipeline, triangulation, normals, MikkTSpace tangents where UVs support them, and GPU vertex cache, overdraw, and fetch optimization. A named `--preset` selects the base pipeline. Use `--optimize=false` to disable optimization or set `--simplify RATIO` explicitly. `--space` and `--unit` override target conventions where supported. glTF and GLB always use standard glTF axes and meters.

- **Bevy and Godot.** glTF space, OpenGL `+Y` normal maps, and ORM packing (`R=AO`, `G=roughness`, `B=metallic`).
- **Unreal.** ORM in every format. Non-glTF output defaults to left-handed `+Z` up, centimeters, and DirectX `-Y` normals. glTF and GLB keep OpenGL `+Y` normals for Unreal's glTF importer to convert on import and report `target.unreal_gltf_profile`.
- **Unity.** Non-glTF output defaults to left-handed `+Y` up, meters, and Metallic + Smoothness (`R=metallic`, `A=255−roughness`) with separate AO. glTF and GLB use standard ORM for Unity glTFast and UnityGLTF and report `target.unity_gltf_profile`. Both default to OpenGL `+Y` normals.
- **Web.** glTF space, ORM (keeping already glTF-compatible encoded occlusion and metallic-roughness sources when lossless ORM PNG repacking would be larger), OpenGL `+Y` normals, and Meshopt for glTF and GLB. The `web` texture encoder uses JPEG for opaque color maps and lossless WebP for other maps, keeping compatible source bytes when no resize is needed and the re-encode would be as large or larger. The default texture cap is 2048 pixels. Set `--compress`, `--texture-format`, or `--max-texture-size` to override the corresponding default. glTF viewers need the extensions used by the output. Use `--compress none --texture-format png` for core glTF encodings.

`--normal-handedness directx` inverts green in supported normal maps for any target or output. Use `--normal-handedness opengl` to preserve OpenGL `+Y`, including on Unreal's non-glTF outputs. Packing and normal conversion run before texture transcoding. Format-specific representation losses appear in the export diagnostics.

## Additional checks

- `baozi list-scenes input.glb --json` lists source scenes. Use `--scene INDEX` on `lint`, `render`, `inspect`, `validate`, or `convert` to select a glTF, GLB, or VRM scene.
- `baozi list-deps input.gltf --json` lists authored external dependencies without importing geometry.
- `baozi inspect input.glb --quality --features --tree --json` expands topology metrics, coordinate conventions, and scene attachments.
- `baozi validate a.glb b.fbx c.obj --strict --json` writes one batch report with each file's result and exits `1` if any file fails.
- `baozi diff before.glb after.glb --pose-at 0.5 --clip 0 --tolerance 0.001 --json` compares two scenes and sampled poses. Status `3` means differences were found.

Find flag defaults, JSON fields, and encoder details in the CLI reference. [Baozi CLI README](crates/baozi-cli/README.md)

## Common Recipes

| Goal | Command |
| :--- | :--- |
| Ground asset on `Y=0` and fit longest side to 1 m | `baozi convert in.glb out.glb --ground --normalize-extent 1.0 --json` |
| Simplify mesh to ~25% triangles (preserves UV/material seams) | `baozi convert in.glb out.glb --simplify 0.25 --optimize --json` |
| Convert FBX/OBJ/USD to GPU-conditioned GLB | `baozi convert in.fbx out.glb --preset gpu --threads 0 --json` |
| Bake an animated pose at `t = 0.5s` to static GLB/STL | `baozi convert anim.glb pose.glb --bake-frame 0.5 --bake-clip 0 --json` |
| Prepare OBJ for Unity | `baozi convert in.glb out.obj --target unity --json` |
| Audit OpenUSD Preview Surface losses | `baozi lint in.glb --for-export usdz --json` |
| Enforce strict DoS limits on untrusted inputs | `baozi validate untrusted.glb --strict --max-file-bytes 52428800 --max-vertices 500000 --json` |

## Important Constraints and Caveats

- Choose one anchor, `--center` or `--ground`.
- OBJ, USDA, and USDC may emit sibling files. Use `--overwrite` to replace conflicting regular sidecars intentionally.

## Exit Codes

| Code | Meaning |
| :--- | :--- |
| `0` | Success (or `diff` matched) |
| `1` | Lint threshold reached or operation failed |
| `2` | Invalid command-line arguments |
| `3` | `diff` completed and found differences |
| `130` | Interrupted (`Ctrl-C`) |
