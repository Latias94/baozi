# FBX conformance consumer

Default tests compare Baozi's Strict FBX import with checked-in ufbx results and check Strict GLB
readback. The three pinned Assimp inputs cover static geometry, compressed arrays and mirrored
placements with pivots. The differential test compares mesh placement and polygon counts, unit
scale, and source-space world bounds. The animated pivot test compares the authored rest pose and
samples clip 0 at fractions `0`, `0.37`, and `0.73` of its two-second duration.
[Assimp FBX fixtures](../assets/fixtures/references/assimp/test/models/FBX) ·
[`animation_linear.fbx`](../../../crates/baozi-format-fbx/tests/fixtures/animation_linear.fbx)

```sh
cargo nextest run --locked -p baozi-fbx-conformance-consumer
```

## Regenerate the reference JSON

The default test needs only the checked-in inputs and JSON. To regenerate the JSON, use the
unmodified ufbx revision `5955c5c0b042ac2dc6f32955ab206aaec0620cfc` and run these commands from
the workspace root. `CC` defaults to `cc`. The oracle enables ufbx skin evaluation, collects world
bounds over indexed points, and samples the first animation stack at
`time_begin + fraction * (time_end - time_begin)`. Baozi's clip starts at local time zero.
[ufbx source revision](https://github.com/ufbx/ufbx/tree/5955c5c0b042ac2dc6f32955ab206aaec0620cfc)

```sh
set -eu
ref=${BAOZI_UFBX_DIR:-repo-ref/ufbx}
out=$(mktemp -d)
consumer=tools/consumers/fbx-conformance
assets=tools/consumers/assets/fixtures/references/assimp/test/models/FBX
test "$(git -C "$ref" rev-parse HEAD)" = 5955c5c0b042ac2dc6f32955ab206aaec0620cfc
test -z "$(git -C "$ref" status --porcelain --untracked-files=no)"
"${CC:-cc}" -O2 -I "$ref" "$consumer/tests/oracle.c" "$ref/ufbx.c" -lm -o "$out/ufbx-oracle"
for fixture in box.fbx boxWithCompressedCTypeArray.FBX cubes_with_mirroring_and_pivot.fbx
do
    "$out/ufbx-oracle" "$assets/$fixture" > "$consumer/tests/reference/$fixture.json"
done
"$out/ufbx-oracle" crates/baozi-format-fbx/tests/fixtures/animation_linear.fbx 0 0.37 0.73 \
    > "$consumer/tests/reference/animation_linear.fbx.json"
```

The independent ufbx comparison covers counts, scale and world bounds. The GLB roundtrip checks
compare bounds from Baozi's two import paths. The checked-in corpus uses existing Assimp and Baozi
assets. The upstream ufbx Maya skin and morph samples require explicit asset redistribution terms
for inclusion.
