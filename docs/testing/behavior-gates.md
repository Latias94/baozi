# Behavior Gates

| Boundary | Test coverage |
| --- | --- |
| Core scenes | Typed math integrations, hierarchy/attribute validation, F64 and base-pose bounds, linear light colors |
| Import host | Plugin options, 4 KiB probes, IO and sidecar caching, limits, diagnostic caps, cancellation |
| Geometry pipeline | Polygons and strips, normal groups, tangent handedness, skin and morph remaps, space conversion, cache and split behavior |
| Format adapters | Structural rejection, supported geometry and materials, strict and lenient modes, feature combinations |
| Direct glTF differential | Exact normalized U8/U16 values, sparse/interleaved layouts, selected scenes, real fixtures |
| Downstream use | Eight Khronos asset loads, deformation evaluation, native indexed wgpu draws and visible pixel readback |
| Fuzzing | The six targets and checked-in seed regressions |

Run the full workspace gate from the repository root. The independent fuzz workspace has its own
lockfile and verification commands. The Assimp comparator uses a separate generated geometry corpus.
[CI commands](../contributing/ci.md) · [Assimp comparison](assimp-comparison.md)
