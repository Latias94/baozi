# Reference corpora

The OpenUSD `lbs-positions.txt` rows come from Pixar OpenUSD 25.11. Default tests compare
each imported skeletal point to this oracle. The pinned Crate input and its license and notice
live with the USD reader; the separate renderer conformance test checks its GLB readback.
[Generation and time mapping](../../../../../docs/testing/usd-oracle.md) · [OpenUSD notice](../../../../../crates/baozi-format-usd/src/usdc/fixtures/OpenUSD-NOTICE.txt)

The Assimp fixtures in `assimp/` retain their upstream bytes and accompanying license.
They come from the `test/models/` directory at commit
[`6bf4b3a4f0d1750c4a4cdc5a3dd0fef4ec0a666d`](https://github.com/assimp/assimp/tree/6bf4b3a4f0d1750c4a4cdc5a3dd0fef4ec0a666d/test/models).
They cover no-final-newline OBJ, a concave OBJ face with MTL, a PLY binary body that starts
with a newline byte, multi-solid STL with omitted end names, 3MF production assemblies, FBX geometry
with compressed arrays and mirrored pivots, and COLLADA triangle strips, multiple UV sets, cameras,
lights, and animated skinning. The COLLADA folder includes its upstream SCEA notice. The test
scene counts were checked with Assimp 6.0.5 without post-processing or generated skeleton meshes.
The `cube_tristrips.dae` comparison removes two duplicate empty light declarations in memory
and uses Lenient mode for the model's legacy node ID. The on-disk file retains its upstream bytes.
[COLLADA license](assimp/test/models/Collada/licence.md)

Two optional roots let the qualification test open larger and separately licensed
assets directly from their source checkouts.

| Environment variable | Checkout revision | Assets |
| --- | --- | --- |
| `BAOZI_KHRONOS_DIR` | `8f492390ddc7a2ae221a1369ef560589cf8c70fb` | `DragonAttenuation` (`glTF-Meshopt-EXT`), `MaterialsVariantsShoe` and `DamagedHelmet` (`glTF-Binary`) |
| `BAOZI_VRM_DIR` | `94e82dd346fa6cf0337c4421728640e5252dd38e` | Five VRM 1.0 assets from the official `samples` directory |

Both values point to the root of the source repository. The tests open the upstream
files under their original license terms. The Dragon geometry is credited to the
Stanford University Computer Graphics Laboratory and Morgan McGuire. The official
VRM samples retain their original license settings and credits.

Place the checkouts under `repo-ref/` with their default directory names or set both roots,
then run the extra corpus test from the workspace.

```sh
cargo nextest run --locked -p baozi-asset-consumer --test assets --run-ignored only
cargo nextest run --locked -p baozi-render-wgpu --test render_compression --run-ignored only
```

[Khronos sample assets](https://github.com/KhronosGroup/glTF-Sample-Assets/tree/8f492390ddc7a2ae221a1369ef560589cf8c70fb) · [VRM samples](https://github.com/vrm-c/vrm-specification/tree/94e82dd346fa6cf0337c4421728640e5252dd38e/samples)
