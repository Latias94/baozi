# Real Asset Fixtures

The glTF fixtures come from the official Khronos glTF-Sample-Assets repository, pinned to
[`8f492390ddc7a2ae221a1369ef560589cf8c70fb`](https://github.com/KhronosGroup/glTF-Sample-Assets/tree/8f492390ddc7a2ae221a1369ef560589cf8c70fb).
The original ten models use the upstream `glTF/` variant with its external resources.
SimpleInstancing uses the upstream `glTF-Binary/` variant.
Box and CesiumMan also include the upstream `glTF-Draco/` variants. Their CPU tests compare
decoded geometry against `glTF/`, and the headless wgpu test compares Box draw IDs and colors.
The CesiumMan CPU test also compares world-space positions and normals paired with UVs
at three animation samples without assuming matching vertex IDs.
The upstream Draco accessors declare extrema that disagree with the decoded arrays. The
tests verify Strict rejection and use the decoded data from Lenient import for comparison.

## Indexed Rendering

The consumer's pipeline prepares the scenes for indexed wgpu rendering. Tests compare GPU color
and draw IDs before and after Strict GLB round trips, using a Lenient source import for SimpleSkin.
CPU tests also check how skin and morph sampling affect world-space positions.

| Model | Coverage |
| --- | --- |
| [BoxTextured](upstream/Models/BoxTextured/glTF/BoxTextured.gltf) | External buffers and PNG, UVs and a base color texture |
| [BoxInterleaved](upstream/Models/BoxInterleaved/glTF/BoxInterleaved.gltf) | Interleaved POSITION and NORMAL with a 24-byte stride |
| [SimpleMeshes](upstream/Models/SimpleMeshes/glTF/SimpleMeshes.gltf) | Two nodes share a triangle mesh, with an authored translation on the second node |
| [SimpleSkin](upstream/Models/SimpleSkin/glTF/SimpleSkin.gltf) | Two joints, inverse binds, LINEAR joint rotation and absent authored normals |
| [RiggedSimple](upstream/Models/RiggedSimple/glTF/RiggedSimple.gltf) | Two joints, an explicit skeleton root, mixed influences and LINEAR joint TRS |
| [AnimatedMorphCube](upstream/Models/AnimatedMorphCube/glTF/AnimatedMorphCube.gltf) | Two morph targets with position, normal and tangent deltas and LINEAR weight animation |
| [MorphPrimitivesTest](upstream/Models/MorphPrimitivesTest/glTF/MorphPrimitivesTest.gltf) | Two textured primitives, a shared morph slot, default weight 0.5 and asset extras |
| [CesiumMan](upstream/Models/CesiumMan/glTF/CesiumMan.gltf) | 19-joint skin, 57 LINEAR TRS channels, external buffer and JPEG |
| [SimpleInstancing](upstream/Models/SimpleInstancing/glTF-Binary/SimpleInstancing.glb) | One shared mesh and 125 GPU instance transforms |

SimpleSkin's source has no NORMAL or TANGENT. `baozi::load_file` retains that source data and the
render pipeline generates normals before deformation. The original Validator result and source
quaternion analysis are in the [compatibility study](../../../../docs/research/2026-11-02-quaternion-compatibility.md).
MorphPrimitivesTest's `/asset/extras` maps to recursive scene metadata under `asset.extras`.
The import test checks the upstream title and author alongside the rendering tests.

## Material Extension Imports

The asset consumer checks imported factors and resource bindings using two more pinned fixtures.
These tests read material data through `baozi::load_file`. The headless shader's supported
shading features are documented in the [renderer profile](../../render-wgpu/README.md#rendering-profile).

| Model | Coverage |
| --- | --- |
| [AttenuationTest](upstream/Models/AttenuationTest/glTF/AttenuationTest.gltf) | `KHR_materials_transmission` and `KHR_materials_volume`, including thickness and attenuation |
| [SpecularTest](upstream/Models/SpecularTest/glTF/SpecularTest.gltf) | `KHR_materials_specular`, including extended-range linear RGB factors |

```sh
cargo nextest run --locked -p baozi-asset-consumer -p baozi-render-wgpu
```

The CPU export corpus also checks Assimp's OBJ, PLY, STL and 3MF assets, plus the workspace's
meshopt regression fixture. Optional reference checkouts extend the same checks to larger
Meshopt and variants assets and five official VRM models.
[Reference roots and licenses](references/README.md)

## Source Facts and Generated Workloads

[expectations.json](expectations.json) records source counts, local accessor bounds, JSON Pointers
and selected animation and skin facts for the original small assets. It keeps the source offsets
and exact values used by the original fixture analysis. Local bounds precede node transforms,
skinning and morph weights. Shared primitive definitions are counted once per mesh.

[workload-expectations.json](workload-expectations.json) describes the CesiumMan inputs and two
families of generated workloads. The 128 and 256 cell OBJ grids contain `(N+1)^2` vertices and
`N^2` quads. The 8 and 32 primitive glTF workloads share a 92-byte geometry payload and one PNG.
They increase primitive overhead with fixed original geometry and image payloads. Generate them
with the Python standard library.

```sh
python3 scripts/generate_asset_workloads.py --output-dir target/asset-workloads-v1
```

The benchmark corpus and endpoints are documented separately. [Baozi and Assimp comparison](../../../../docs/testing/assimp-comparison.md)

## Pixar OpenUSD Oracle

`openusd/pixar-lbs-0.8.usdc` is a Crate 0.8 encoding of Pixar's unfiltered
`testUsdSkelBakeSkinning/lbs.usda` from OpenUSD v25.11 at commit
`363a7c8da8d1937072a5f0989e91faf72eb1fa76`. It retains the Tomorrow Open Source
Technology License 1.0 and the upstream notice. The fixture and its
[numerical reference](references/openusd/lbs-positions.txt) are private workspace
test inputs and are not included in the published USD crate.
[License](openusd/OpenUSD-LICENSE.txt) · [Notice](openusd/OpenUSD-NOTICE.txt) · [Reproduction](../../../../docs/testing/usd-oracle.md)

## Provenance and Licenses

Files under `upstream/` retain their upstream paths and bytes. Each model includes its original
`README.md`, `README.body.md`, `LICENSE.md`, and `metadata.json`. The repository notices and
applicable full license texts accompany them. Upstream links can point to screenshots or
alternative variants omitted from this fixture set. `upstream/** -text` in `.gitattributes`
preserves the pinned line endings.

- Box, BoxTextured, BoxInterleaved, and RiggedSimple are by Cesium under CC-BY-4.0. BoxTextured includes the Cesium logo notice.
- CesiumMan is by Cesium (2017) under CC-BY-4.0 and includes the original Cesium logo notice (2015).
- SimpleMeshes, SimpleSkin and SimpleInstancing are by Marco Hutter under CC0-1.0.
- AnimatedMorphCube is by Microsoft under CC0-1.0.
- MorphPrimitivesTest is by ft-lab under CC-BY-4.0. Its original notices preserve Frank Galligan's upstream Draco credit.
- AttenuationTest and SpecularTest are by Ed Mackey and Analytical Graphics, Inc. (2021) under CC-BY-4.0.
- The metadocumentation is CC-BY-4.0 under each original `LICENSE.md` and the upstream repository notices.

The GitHub tree for the pinned revision provides the size and Git blob SHA-1 verified for each
upstream file. `SHA256SUMS` records the fixture bytes and local inventories. Verify the complete
listed set from this directory with `shasum -a 256 -c --quiet SHA256SUMS`.
