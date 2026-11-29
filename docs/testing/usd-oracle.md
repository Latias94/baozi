# OpenUSD skeletal animation oracle

The reference is Pixar OpenUSD `v25.11` at commit `363a7c8da8d1937072a5f0989e91faf72eb1fa76`. Its `testUsdSkelBakeSkinning/lbs.usda` fixture supplies a three-joint rig, inherited skeleton bindings, a relative animation target, vertex influences, and a nonidentity geometry bind transform. The original fixture has SHA-256 `6cd9b7044478d907a41271ff1272a8b7707b065cb94a68492a77ce90a13830dc`. [Pinned Pixar fixture](https://github.com/PixarAnimationStudios/OpenUSD/blob/363a7c8da8d1937072a5f0989e91faf72eb1fa76/pxr/usd/usdSkel/testenv/testUsdSkelBakeSkinning/lbs.usda)

## Checked-in regression

The private workspace consumers use the unfiltered Crate 0.8 encoding
`tools/consumers/assets/fixtures/openusd/pixar-lbs-0.8.usdc`. Its SHA-256 is
`7e0460aa86dbfeee395cceb3fcc6644c4bcb5c854e545601a639e5331929f4bc`. The fixture
retains Pixar's license and notice and is not shipped in `baozi-format-usd`.
[Fixture inventory and license](../../tools/consumers/assets/fixtures/README.md#pixar-openusd-oracle)

The workspace tests check Strict rejection of the unfiltered layer, the four Lenient
diagnostics, and the retained rig, joint channels, topology, and normal domains. They
compare 384 positions and animated bounds at `rest`, `1`, `7.5`, `14`, `19.25`, and `30`.
The point rows come from the filtered reference below, which retains the same three
meshes and rig. OpenUSD and Python are not required to run the tests.
[CPU oracle tests](../../tools/consumers/assets/tests/usd_oracle.rs) · [Renderer regression](../../tools/consumers/render-wgpu/tests/render_usd.rs)

```sh
cargo nextest run --locked -p baozi-asset-consumer --test usd_oracle
```

## Generate the inputs and reference points

Use the Python bindings from `usd-core==25.11` and `usdzip` from OpenUSD 25.11. Install the
bindings in a virtual environment created with Python 3.13 using `python3.13 -m venv .venv-usd`
and `.venv-usd/bin/python -m pip install usd-core==25.11`. Use that environment's interpreter
to run the Python block with the desired output directory as its sole argument. The OpenUSD
wheel includes native code tied to the Python version used to install it.

The script retains the original Skeleton, SkelAnimation, and three Mesh prims. It removes the
BasisCurves, Sphere, Cube, and Cylinder siblings so the result enters Baozi's Strict mesh
profile. [OpenUSD runtime profile](../adr/0051-usd-runtime-profile.md)

```python
import hashlib
import os
import sys
from pathlib import Path
from urllib.request import urlopen

os.environ["USD_WRITE_NEW_USDC_FILES_AS_VERSION"] = "0.8.0"
from pxr import Usd, UsdGeom, UsdSkel

revision = "363a7c8da8d1937072a5f0989e91faf72eb1fa76"
source = (
    f"https://raw.githubusercontent.com/PixarAnimationStudios/OpenUSD/{revision}/"
    "pxr/usd/usdSkel/testenv/testUsdSkelBakeSkinning/lbs.usda"
)
out = Path(sys.argv[1]).resolve()
out.mkdir(parents=True, exist_ok=True)
with urlopen(source, timeout=30) as response:
    body = response.read()
assert hashlib.sha256(body).hexdigest() == (
    "6cd9b7044478d907a41271ff1272a8b7707b065cb94a68492a77ce90a13830dc"
)
(out / "pixar-lbs.usda").write_bytes(body)
assert Usd.GetVersion() == (0, 25, 11)
stage = Usd.Stage.Open(str(out / "pixar-lbs.usda"))
root = UsdSkel.Root.Get(stage, "/Root")
meshes = []
for child in root.GetPrim().GetChildren():
    if child.IsA(UsdGeom.Mesh):
        meshes.append(UsdGeom.Mesh(child))
    elif child.GetTypeName() != "Skeleton":
        assert stage.RemovePrim(child.GetPath())
assert len(meshes) == 3

for suffix in ("usda", "usdc"):
    assert stage.GetRootLayer().Export(str(out / f"lbs.{suffix}"))
assert (out / "lbs.usdc").read_bytes()[:11] == b"PXR-USDC\x00\x08\x00"

cache = UsdSkel.Cache()
assert cache.Populate(root, Usd.PrimDefaultPredicate)
skeleton = UsdSkel.Skeleton.Get(stage, "/Root/Skeleton")
query = cache.GetSkelQuery(skeleton)
assert query
with (out / "points.txt").open("w") as rows:
    for sample in (None, 1, 7.5, 14, 19.25, 30):
        time = Usd.TimeCode.Default() if sample is None else Usd.TimeCode(sample)
        world = UsdGeom.XformCache(time).GetLocalToWorldTransform(skeleton.GetPrim())
        palette = query.ComputeSkinningTransforms(time)
        assert len(palette) == 3
        for mesh in meshes:
            prim = mesh.GetPrim()
            points = mesh.GetPointsAttr().Get(time)
            skin = cache.GetSkinningQuery(prim)
            assert skin.ComputeSkinnedPoints(palette, points, time)
            for point in points:
                print("rest" if sample is None else sample, prim.GetName(),
                      *world.Transform(point), file=rows)
```

From the output directory, run `usdzip lbs.usdz lbs.usda`. `points.txt` contains the sample time code or `rest`, the Mesh name, and a deformed world-space position in each row.

## Compare the Baozi scene

1. Import `lbs.usda`, `lbs.usdc`, and `lbs.usdz` with `UsdImporter` in Strict mode. Each report should have no diagnostics, three mesh instances sharing one skin, three joint nodes in its palette, and nine animation channels.
2. Use `SceneEvaluator::evaluate_rest` for `rest` and `SceneEvaluator::evaluate_clip` at `(time_code - 1) / 24` seconds for the numeric rows. Read each instance's `ScenePose::skin_palette_world` and apply each vertex's `InfluenceRows` to its mesh-local position. Use world-space matrices from the palette.
3. For each Mesh and sample, compare the multisets of points because importer vertex order can differ from authored point order. Match each Baozi point to the nearest unused Pixar point using maximum absolute component distance. Run `compute_animated_bounds` on the original scene for each pose as a separate check.

On Rust 1.88, the three encodings each matched 384 reference positions across six poses. The largest absolute component difference was **`1.21e-7`** in stage length units for each encoding. The two fractional samples exercised interpolation at time codes 7.5 and 19.25. Animated bounds evaluation succeeded for every pose. The publishable USD crate instead uses Baozi-authored fixtures to test typed skinning data and deformation across encodings. [USD integration tests](../../crates/baozi-format-usd/tests/usd.rs) · [Skin projection tests](../../crates/baozi-format-usd/tests/skel.rs)

## Verify Baozi-authored layers and packages

Run from the repository root with `usdcat` and `usdchecker` on `PATH`. The four USDA fixtures
use Strict export. `BoxTextured` uses Lenient export because it carries glTF asset metadata
and a non-default texture filter.

```sh
cargo build --locked -p baozi-cli
out="$(mktemp -d)"
fixtures=crates/baozi-format-usd/tests/fixtures
texture=tools/consumers/assets/fixtures/upstream/Models/BoxTextured/glTF/BoxTextured.gltf
for extension in usda usdc usdz; do
    for sample in moving_mesh animated_skin inherited_material skinned_morph; do
        file="$out/$sample.$extension"
        target/debug/baozi convert "$fixtures/$sample.usda" "$file" \
            --strict --loss-policy strict
        usdcat --loadOnly "$file"
        usdchecker "$file"
    done
    file="$out/texture.$extension"
    target/debug/baozi convert "$texture" "$file" --strict --loss-policy lenient
    usdcat --loadOnly "$file"
    usdchecker "$file"
done
for file in "$out"/*.usdz; do
    usdchecker --arkit "$file"
done
```

The native checks accepted all 15 assets and accepted all five packages under the ARKit
rules. For runtime verification, the exporter integration tests also compare strict
reimport of material subsets, texture bytes, camera extents, and world-space skeletal and
blend shape motion. The renderer tests compare the actual pixels for animated geometry,
skin deformation, and a textured surface using a secondary UV set.

The pinned OpenUSD 25.11 Python bindings also evaluated the `skinned_morph.usda` fixture
and its Strict export in all three encodings. For each pose, `UsdSkel.BlendShapeQuery` applied
shape weights and offsets before `ComputeSkinnedPoints` applied the skeleton matrices. The
source poses were Default and time codes 10, 15, 20, 27.5, and 30. Exported poses used Default
and seconds 0, 0.25, 0.5, 0.875, and 1. The 18 deformed world-space positions matched exactly
in each encoding. The CPU oracle test also checks these coordinates against each export encoding.
[Fixture](../../crates/baozi-format-usd/tests/fixtures/skinned_morph.usda) · [CPU oracle tests](../../tools/consumers/assets/tests/usd_oracle.rs)

The point-instancing comparison uses `UsdGeom.PointInstancer.ComputeInstanceTransformsAtTime`
with prototype transforms and masking enabled. Apply each descendant mesh's transforms relative
to its prototype root, then the returned instance transform and the instancer's world transform.
OpenUSD 25.11 and Baozi matched 81 world-space positions across USDA, USDC, and USDZ. The largest
absolute component error was `2.42e-8` in the half-precision quaternion case. The tests also
cover a prototype under a pure `over`, 64-bit visibility masks, and a transform that has shear.
[Point instancing tests](../../crates/baozi-format-usd/tests/point_instancer.rs)

```sh
BAOZI_GPU_BACKEND=metal cargo nextest run --locked -p baozi-render-wgpu \
  -E 'test(usd_export_preserves_animated_mesh_and_skin_pixels) | test(openusd_textured_surfaces_match_gpu_readback_in_every_encoding) | test(point_instancer_roundtrips_as_a_glb_gpu_instance_batch)'
```
