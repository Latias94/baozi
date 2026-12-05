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

`semantic_oracle::cohort::build_downstream_cohort()` returns six sources and 18 named USD
cells. Iterate over `cohort.usd_cells()` to get each source and cell. Use
`source.export_usd(cell.encoding)` or `source.export_gltf(layout)` to obtain the primary file
and its companion assets. The cell metadata describes the expected USD losses, visible
world bounds, authored mesh and material counts, referenced texture image count, and
animation probes. `arkit_eligible` selects the packages intended for an additional ARKit
validation pass. Export names are relative and stable so callers can materialize a bundle
in any directory.
