# Behavior Gates

| Boundary | Test coverage |
| --- | --- |
| Core scenes | Typed math integrations, hierarchy/attribute validation, F64 and base-pose bounds, linear light colors |
| Import host | Plugin options, 4 KiB probes, IO and sidecar caching, limits, diagnostic caps, cancellation |
| Geometry pipeline | Polygons and strips, normal groups, tangent handedness, skin and morph remaps, space conversion, cache and split behavior |
| Format adapters | Structural rejection, supported geometry and materials, strict and lenient modes, feature combinations |
| Direct glTF differential | Exact normalized U8/U16 values, sparse/interleaved layouts, selected scenes, real fixtures |
| Export | Native writer round trips, Strict GLB re-import, optional Khronos Validator checks |
| Downstream use | Pinned Khronos and Assimp corpus, deformation evaluation, indexed wgpu draw and pixel comparisons across GLB round trips |
| CLI | JSON inspection with diagnostic locations, validation modes, conversion presets and output failures |
| Fuzzing | Eleven targets, including an edit lifecycle and an export round trip with checked-in seed regressions |

Run the full workspace gate from the repository root. The independent fuzz workspace has its own
lockfile and verification commands. The Assimp comparator uses a separate generated geometry corpus.
[CI commands](../contributing/ci.md) · [Assimp comparison](assimp-comparison.md)
