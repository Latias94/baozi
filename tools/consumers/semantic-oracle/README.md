# Baozi structured semantic oracle

This workspace-only consumer shares its bounded inputs with `baozi-fuzz`. Both seeds and
fuzz inputs pass through `run_case::<T>(&bytes)`, directly into `arbitrary::Unstructured`.
A short stream returns a decode error. After decoding, an unexpected import rejection,
diagnostic, measured surface, or roundtrip is a test failure.

The oracle compares visible placements rather than aggregating the whole scene. Bounds,
area, and oriented volume are measured in meters in the right-handed, Y-up glTF basis.
Per-face comparisons retain winding, material binding, and the UV and linear-color values
at each corner. They accept cyclic corner rotations, face reorderings, and valid
triangulations of the authored polygons.

```sh
cargo nextest run --locked -p baozi-semantic-oracle-consumer --success-output immediate
cargo nextest run --locked --manifest-path fuzz/Cargo.toml --features fuzzing
```

## Downstream cohort

`semantic_oracle::cohort::build_downstream_cohort()` returns eight sources and 24 named USD
cells. Iterate over `cohort.usd_cells()` to get each source and cell. Use
`source.export_usd(cell.encoding)` or `source.export_gltf(layout)` to obtain the primary file
and its companion assets. The cell metadata describes the expected USD losses, visible
world bounds, authored mesh and material counts, referenced texture image count, and
animation probes. `arkit_eligible` selects the packages intended for an additional ARKit
validation pass. Export names are relative and stable so callers can materialize a bundle
in any directory.

The M4 universal profile narrows mesh positions to `f32` before export. It uses a single
clamped clip, exactly representable animation times and joint scales, and procedural
base-color and packed ORM textures. Both GLB and USDZ export in Baozi Strict mode with zero
loss diagnostics. The full showcase adds orbit and joint rotation, normal and emissive
textures, transmission, and clearcoat. Its Lenient exports expect the following diagnostics,
each once.

| Format | Expected loss codes |
| --- | --- |
| GLB | `gltf.position_precision` |
| USDZ | `usd.position_precision`, `usd.tangent_frame`, `usd.clearcoat_normal`, `usd.material_factors` |

The Khronos validator may report `NODE_SKINNED_MESH_NON_ROOT` for the arm's shared
mesh-and-joint parent. The pose oracle checks the arm's world-space deformation and the signed
rotor trajectory in the compiled scene and both reimports at all four quarter-turn samples.
