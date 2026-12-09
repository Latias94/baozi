# FBX world-space polygon oracle

The reference positions come from unmodified ufbx at commit
`5955c5c0b042ac2dc6f32955ab206aaec0620cfc`. The default workspace test compares 268
drawn polygons and their 1,020 corner positions across 11 poses in five fixtures. It requires
only the checked-in FBX inputs and JSON.
[Pinned ufbx source](https://github.com/ufbx/ufbx/tree/5955c5c0b042ac2dc6f32955ab206aaec0620cfc)

| Fixture | Coverage | Provenance |
| --- | --- | --- |
| `box.fbx` | Static transformed geometry | Assimp |
| `boxWithCompressedCTypeArray.FBX` | Static compressed arrays and centimeter units | Assimp |
| `cubes_with_mirroring_and_pivot.fbx` | Four placements with pivots and reflections | Assimp |
| `animation_linear.fbx` | Translation and rotation around an authored pivot | Baozi FBX importer fixture |
| `animated_skin.fbx` | Two joints, nonidentity bind and geometry transforms, mixed weights, and animated joint translation and rotation | Authored for this oracle |

The three Assimp inputs retain their original bytes and accompanying license from
`6bf4b3a4f0d1750c4a4cdc5a3dd0fef4ec0a666d`. The skin fixture was authored for Baozi.
Its input and all five JSON outputs are in the consumer's
`tests/reference/SHA256SUMS` inventory. The reused Baozi pivot input has SHA-256
`4da13d7a98348544909df439447758d97080a8347368b34660d874bf737d87a0`.
[Assimp provenance and license](../../tools/consumers/assets/fixtures/references/README.md) ·
[Pivot input](../../crates/baozi-format-fbx/tests/fixtures/animation_linear.fbx) ·
[Skin input](../../tools/consumers/fbx-conformance/tests/reference/fixtures/animated_skin.fbx)

## What the comparison checks

ufbx evaluates skinning in the authored rest scene and at fractions `0`, `0.37`, and `0.73`
of the first animation stack. It samples
`time_begin + fraction * (time_end - time_begin)` while Baozi uses clip-relative seconds.
The skin stack starts at source time `0.5 s` and differs from rest even at clip fraction `0`.
Its outer corners hold the same bounds at every sample while eight corner occurrences move.
The three static inputs contribute only their authored poses.

The oracle records each drawn polygon in its source corner order. It reads ufbx's skinned
positions and applies the geometry-to-world matrix only if those positions are still local.
Baozi's `SceneEvaluator::deform_positions_at` supplies world-space positions, which the test
groups using each primitive's own face boundaries and corner order. Neither side requests
axis or unit conversion.

The test matches the polygons one-to-one, including duplicates. It ignores polygon traversal
order, control-point numbering, and attribute splits. Within each polygon, the starting corner
may rotate, but all corners must follow in the same direction. Each coordinate must match
within `1e-5 * max(1, abs(reference_component))`. Swapping corners between polygons or
reversing winding fails even when the unordered set of positions matches. The test also checks
bounds, units, mesh placements, polygon counts, and clip durations. Two separate tests check
Strict GLB readback.
[Rust conformance tests](../../tools/consumers/fbx-conformance/tests/conformance.rs)

The same ufbx revision provides an independent transform comparison for uniform animated `Rrs`.
The test samples the child transform at five clip times and compares its world translation and
all three world basis vectors.
[Animated `Rrs` oracle](../../tools/consumers/fbx-conformance/tests/scale_inheritance.rs)

The material tests compare Baozi with ufbx's decoded shader classes, PBR maps, and texture
activation for the authored 3ds Max, Arnold, and Stingray fixtures. The assertions apply
Stingray's map replacement when converting those decoded values to Baozi material factors.
[Material oracle](../../tools/consumers/fbx-conformance/tests/materials.rs)

## FBX to GLB round trips

The morph tests compare deformed triangle corners in glTF world space at rest, between keys,
at step changes, and at cubic in-between threshold crossings. The shader tests check the GLB
material factors and bindings against the FBX projections. Both suites require
Strict Baozi readback and check for zero Khronos Validator errors when `BAOZI_GLTF_VALIDATOR`
points to the validator module. The round trips use Baozi-authored inputs.
[Morph round trips](../../tools/consumers/fbx-conformance/tests/gltf_roundtrip/morphs.rs) ·
[Shader round trips](../../tools/consumers/fbx-conformance/tests/gltf_roundtrip/shaders.rs) ·
[DCC provenance and scorecard](../formats/fbx.md#dcc-provenance-and-fbx-to-glb-scorecard)

## Regenerate the references

From the workspace root, use the pinned ufbx checkout in `repo-ref/ufbx`, or set
`BAOZI_UFBX_DIR`. `CC` defaults to `clang`. Without `--vertices`, the C oracle still emits
the original bounds-only data used by the scale profiler. With `--vertices`, arrays under
`rest_polygons` and each frame's `polygons` contain one ordered list of positions per face.

```sh
set -eu
export LC_ALL=C
ref=${BAOZI_UFBX_DIR:-repo-ref/ufbx}
scratch=${AGENT_SCRATCH:-${TMPDIR:-/tmp}}/ephemeral/baozi
mkdir -p "$scratch"
out=$(mktemp -d "$scratch/fbx-oracle-$(date +%Y%m%d)-XXXXXX")
trap 'rm -f "$out/ufbx-oracle"; rmdir "$out"' EXIT
consumer=tools/consumers/fbx-conformance
assets=tools/consumers/assets/fixtures/references/assimp/test/models/FBX
references="$consumer/tests/reference"
test "$(git -C "$ref" rev-parse HEAD)" = 5955c5c0b042ac2dc6f32955ab206aaec0620cfc
test -z "$(git -C "$ref" status --porcelain --untracked-files=no)"
TMPDIR="$out" "${CC:-clang}" -std=c11 -O2 -I "$ref" "$consumer/tests/oracle.c" "$ref/ufbx.c" -lm \
    -o "$out/ufbx-oracle"
for fixture in box.fbx boxWithCompressedCTypeArray.FBX cubes_with_mirroring_and_pivot.fbx
do
    "$out/ufbx-oracle" --vertices "$assets/$fixture" > "$references/$fixture.json"
done
"$out/ufbx-oracle" --vertices crates/baozi-format-fbx/tests/fixtures/animation_linear.fbx \
    0 0.37 0.73 > "$references/animation_linear.fbx.json"
"$out/ufbx-oracle" --vertices "$references/fixtures/animated_skin.fbx" \
    0 0.37 0.73 > "$references/animated_skin.fbx.json"
for shader in max arnold stingray
do
    "$out/ufbx-oracle" --materials "fuzz/corpus/fbx_import/shader-$shader.fbx" \
        > "$references/materials/$shader.json"
done
(
    cd "$references"
    shasum -a 256 *.json fixtures/*.fbx materials/*.json > SHA256SUMS
    shasum -a 256 -c SHA256SUMS
)
cargo +1.97.1 nextest run --locked -p baozi-fbx-conformance-consumer
```

The workspace hygiene check verifies the tracked reference inventory against `SHA256SUMS`.
[Hygiene check](../../scripts/check_hygiene.py)
