# Behavior Gates

| Boundary | Test coverage |
| --- | --- |
| Core scenes | Typed math integrations, hierarchy/attribute validation, F64 and base-pose bounds, linear light colors |
| Import host | Plugin options, 4 KiB probes, IO and sidecar caching, asset observations and error context, binary record rollback, limits, diagnostic caps, cancellation |
| Geometry pipeline | Polygons and strips, normal groups, tangent handedness, skin and morph remaps, space conversion, GPU preparation, cache and split behavior |
| Format adapters | Structural rejection, supported geometry and materials, strict and lenient modes, isolated features, serial and parallel parity |
| Direct glTF differential | Exact normalized U8/U16 values, sparse/interleaved layouts, selected scenes, real fixtures |
| FBX differential | Pinned ufbx world-space bounds and oriented polygons for static, compressed, reflected, animated and skinned cases. Polygon matching ignores the starting corner but checks winding and face connectivity. Separate tests check Strict GLB readback. [FBX oracle](fbx-oracle.md) |
| OpenUSD differential | Pinned Pixar deformation samples and checks for equivalent USDA, USDC and USDZ projection. [USD oracle](usd-oracle.md) |
| Export | Six writer families, Strict GLB and OpenUSD round trips, sidecar handling, loss policy, and a required Khronos glTF Validator run for GLB writer tests in CI |
| Textures and rendering | Raw RGBA8, lossless WebP and KTX2 UASTC transfer tags, mip levels and budget regressions. Headless wgpu tests compare indexed draws and sampled pixels, including PNG/WebP in Strict GLB and textures in USDA, USDC and USDZ. [Codec tests](../../crates/baozi-image-codec/tests/texture_targets.rs) · [GPU tests](../../tools/consumers/render-wgpu/tests/readback/textures.rs) |
| CLI | JSON inspection with diagnostic locations, feature IDs and quality metrics, validation modes, GPU conversion and output failures |
| Fuzzing | 12 targets with checked-in seed regressions, including the direct Draco decoder, the edit lifecycle and the bounded export round trip. [Fuzz jobs](../contributing/fuzzing.md) |
| Asset fidelity | The fixed cohort requires successful steps, minimum scene counts, feature and diagnostic codes, and zero Khronos Validator errors on required GLB exports. The manual wild-corpus workflow also checks the wider fixture set for crashes, timeouts and malformed output. [Corpus gate](wild-corpus.md) |
| Bevy adapter | A standalone, headless workspace exercises Bevy asset loading and scene spawning, sidecars, material sampling, joint remaps, morphs and animation targeting. [Bevy tests](../../integrations/baozi-bevy/tests/load.rs) |

Run the workspace and fidelity gates from the repository root. The manual wild-corpus and Bevy
workflows have their own commands, and the fuzz workspace has its own lockfile. The Assimp
comparator uses a generated geometry corpus.
[CI commands](../contributing/ci.md) · [Assimp comparison](assimp-comparison.md)
