# COLLADA conformance consumer

Default tests import six pinned Assimp inputs and compare their counts and distinct world
positions against checked-in Assimp results. The counts cover meshes, placements, faces,
cameras, lights, joints, clips and maximum UV sets. World positions are in meters along the
authored axes. The inch-scale `cube_with_2UVs.DAE` exercises unit conversion. The camera-only
and light-only inputs provide count coverage. The skinned `box_nested_animation.dae` compares
the authored rest pose and samples clip 0 at fractions `0`, `0.37`, and `0.73` of its duration
(about 1.667 seconds). [Assimp COLLADA fixtures](../assets/fixtures/references/assimp/test/models/Collada)

```sh
cargo nextest run --locked -p baozi-collada-conformance-consumer
```

`cube_tristrips.dae` retains the original bytes on disk. Assimp reads them directly. The Baozi
test takes the existing compatibility path, removing two empty duplicate light IDs in memory
and using Lenient mode for the legacy node ID. The remaining five inputs use Strict mode.

The Assimp probe uses zero post-process flags, disables skeleton visualization meshes and leaves
the source axes intact. It composes local transforms and applies Assimp's imported joint offset
matrices and vertex weights. For the one animation, it samples Assimp's imported tracks with
linear translation and scale and quaternion slerp, clamping outside the track's key range. The
test compares each distinct position within `1e-5` meters per component. This profile checks
positions independently of vertex expansion and order. Face, camera, light and UV channel
checks use counts. The animation comparison covers a single baked `LINEAR` skin clip. The
point-set comparison describes world geometry without characterizing winding or connectivity.

## Regenerate the reference JSON

Use Assimp revision `6bf4b3a4f0d1750c4a4cdc5a3dd0fef4ec0a666d`, which reports version `6.0.6`.
The probe checks the linked revision and single-precision ABI. These commands build the native
probe on macOS or Linux. The default Rust tests use the recorded JSON on every platform.
[Assimp source revision](https://github.com/assimp/assimp/tree/6bf4b3a4f0d1750c4a4cdc5a3dd0fef4ec0a666d)

```sh
set -eu
ref=${BAOZI_ASSIMP_DIR:-repo-ref/assimp}
out=$(mktemp -d)
consumer=tools/consumers/collada-conformance
assets=tools/consumers/assets/fixtures/references/assimp/test/models/Collada
test "$(git -C "$ref" rev-parse HEAD)" = 6bf4b3a4f0d1750c4a4cdc5a3dd0fef4ec0a666d
test -z "$(git -C "$ref" status --porcelain --untracked-files=no)"
cmake -S "$ref" -B "$out/assimp" -DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=ON \
    -DASSIMP_BUILD_ALL_IMPORTERS_BY_DEFAULT=OFF -DASSIMP_BUILD_COLLADA_IMPORTER=ON \
    -DASSIMP_NO_EXPORT=ON -DASSIMP_BUILD_TESTS=OFF -DASSIMP_BUILD_ASSIMP_TOOLS=OFF \
    -DASSIMP_INSTALL=OFF -DASSIMP_WARNINGS_AS_ERRORS=OFF -DASSIMP_BUILD_ZLIB=OFF \
    -DASSIMP_DOUBLE_PRECISION=OFF
cmake --build "$out/assimp" --target assimp --parallel
"${CXX:-c++}" -std=c++17 -O2 -I "$ref/include" -I "$out/assimp/include" \
    "$consumer/tests/oracle.cpp" -L "$out/assimp/bin" -Wl,-rpath,"$out/assimp/bin" \
    -lassimp -o "$out/assimp-collada-oracle"
for fixture in cameras.dae cube_triangulate.dae cube_tristrips.dae cube_with_2UVs.DAE lights.dae
do
    "$out/assimp-collada-oracle" "$assets/$fixture" > "$consumer/tests/reference/$fixture.json"
done
"$out/assimp-collada-oracle" "$assets/box_nested_animation.dae" 0 0.37 0.73 \
    > "$consumer/tests/reference/box_nested_animation.dae.json"
```
