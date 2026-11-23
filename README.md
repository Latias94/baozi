# Baozi

Baozi is a Rust workspace for a model import library inspired by Assimp's breadth, but designed
around Rust ownership, typed errors, explicit post-processing, and a source-preserving scene IR.

Current status: experimental asset import and processing library. STL, OBJ/MTL, and PLY have owned
parser paths with fixture and fuzz coverage. The glTF/GLB selected-scene PBR, skin, morph, and TRS animation profile
is available through `format-gltf`; its [exact restrictions](docs/formats/gltf.md) apply.
Scene nodes, geometry, materials, images, skins, morphs, and animation have borrowed typed readers.
The optional `postprocess` feature provides atomic selected-primitive triangle preparation,
flat/smooth normals, explicit tangent generation, and whole-Scene coordinate/unit conversion including skins, morph deltas,
TRS animation curves, camera projections, light definitions, and material lengths.
Its allocation-free `triangle_vertices` reader exposes borrowed application tuples; applications
select their fields and allocate their own vertex/index buffers.
Bounded snapshots are available separately for test and debug evidence.

## Goals

- Load many 3D asset formats through one Rust-native facade.
- Keep parser crates replaceable behind stable importer contracts.
- Preserve supported source data by default, then normalize through explicit postprocess steps.
- Support common engine and tooling workflows without exposing C/C++ ABI assumptions.
- Keep the public license friendly for downstream MIT or Apache-2.0 projects.

## Workspace Layout

| Crate | Purpose |
| --- | --- |
| `baozi` | Public facade and feature-gated format registration |
| `baozi-core` | Scene IR, IDs, errors, math, materials |
| `baozi-io` | Asset IO, URI/path policy, resource limits |
| `baozi-import` | Format importer traits, registry, capability metadata |
| `baozi-postprocess` | Controlled Scene operations, transactional edits, and retained operation evidence |
| `baozi-format-stl` | STL importer |
| `baozi-format-obj` | OBJ/MTL importer |
| `baozi-format-ply` | PLY importer; admitted for source builds but not yet published |
| `baozi-format-gltf` | Selected glTF/GLB profile with a private metered document decoder; source-admitted |
| `baozi-test-support` | Format declarations and generated fixture helpers |
| `baozi-xtask` | Bounded repository conformance and architecture-support checks; ADR semantics remain human-reviewed |

## Format Status

The declared support matrix is tracked in
[`docs/formats/support-matrix.md`](docs/formats/support-matrix.md). A format is not considered stable
until it has documented capability coverage, fixtures, malformed input tests, fuzz coverage, and
promotion evidence.

## Quick Start

### Self-Contained Bytes

Use `Importer::read_bytes` for an asset whose required data is in the byte slice. The import
report lends its `ValidatedScene`, and the byte entry point denies external references.

```rust
use baozi::{AttributeData, Importer, Result};

fn main() -> Result<()> {
    let report = Importer::new()?.read_bytes(
        "triangle.obj",
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
    )?;
    for mesh in report.scene().meshes() {
        for primitive in mesh.primitives() {
            if let Some(positions) = primitive.positions() {
                if let AttributeData::DenseF32 { lanes: 3, values } = positions.data() {
                    for position in values.chunks_exact(3) {
                        println!("position={position:?}");
                    }
                }
            }
        }
    }
    Ok(())
}
```

The byte example also shows how to set request limits. The diagnostics example reads the code,
severity, logical source, raw byte span, and one-based line and column when available.
[Byte example](crates/baozi/examples/import_bytes.rs) · [Diagnostics example](crates/baozi/examples/diagnostics.rs)

```powershell
cargo run --locked -p baozi --example import_bytes
cargo run --locked -p baozi --example diagnostics
```

### Asset Bundles With Sidecars

Insert the primary asset and the sidecars you authorize into `MemoryAssetIo`, then call
`Importer::read_asset`. The default resolver resolves each relative reference from the document
that declares it, including textures referenced from MTL. A custom provider and resolver can
define a different authority via `ImportPlan::read_asset_with_resolver`.
[Asset IO and dependency authority](docs/adr/0010-asset-io-virtual-filesystem-uri-archive-and-path-security.md#dependency-policy)

```powershell
cargo run --locked -p baozi --example import_memory_sidecars
```

For host files, the application chooses filesystem authority and link policy. The host bundle
example snapshots its approved OBJ, MTL, and image paths under per-file and aggregate limits.
Run `cargo run --locked -p baozi --example import_host_bundle -- <bundle-directory>` with the
three relative paths listed in the example.
[Memory bundle example](crates/baozi/examples/import_memory_sidecars.rs) · [Host bundle example](crates/baozi/examples/import_host_bundle.rs)

The default `LossPolicy::preserve_or_fail()` rejects explicitly classified loss. An importer can
still issue warnings about unsupported statements, so check the profile and the import
diagnostics as well as the loss evidence.
[Format profiles](docs/formats/support-matrix.md) · [Loss policy](crates/baozi-import/src/config.rs)

When assembling a large asset bundle, collect `(AssetPath, Arc<[u8]>)` entries and pass them to
`ImmutableMemoryAssetIo::try_from_entries`. It sorts the directory once, rejects duplicate paths
and shares the original byte owners. For live namespace updates, `MemoryAssetIo::try_insert`
indexes paths in a shared hash map and can replace individual payloads.

### Owned Mesh Buffers

If your application requires triangles, lower polygons explicitly and read the primitive from
the output generation. The independent consumer uses `triangle_vertices` to copy Position, Normal,
and Corner UV fields into its own buffers. Its external-format test shows exact F64 packing and
keeps distinct UV tuples at a shared Vertex. Choose any conversion to F32 when you pack the
application layout.
[Independent Scene consumer and format authoring](tools/consumers/scene/README.md) · [Application list buffers](docs/model/reading-scenes.md#application-list-buffers)

```powershell
cargo run --locked --manifest-path tools/consumers/scene/Cargo.toml --target-dir target --no-default-features --features format-obj,postprocess -- obj
```

## Features and Import Control

Baozi requires the Rust standard library. With `default-features = false`, select individual
`format-stl`, `format-obj`, `format-ply`, or `format-gltf` features as needed. `default-formats`
enables STL and OBJ/MTL. `all-formats` adds PLY and glTF/GLB. Optional `postprocess`, `tracing`,
and `mint` enable geometry operations, spans, and `Vec3` conversions, respectively. Parser-free
builds, independent parsers, `format-obj,postprocess`, and the all-feature union have dedicated
consumer checks. The facade examples and benchmarks require `format-obj`.
[Feature policy](docs/adr/0007-workspace-crate-graph-feature-flags-msrv-and-ci-gates.md) · [Consumer feature matrix](scripts/check_features.py)

`Importer::new()` registers every enabled built-in format. Use
`Importer::builder_with_builtin_formats()` or `ImporterBuilder::with_builtin_formats()` to extend
that registry before freezing it. `Importer::builder()` starts an empty registry. Format authoring
uses `baozi_import`.
[Format authoring checklist](docs/contributing/format-onboarding.md)

The controlled import example combines a host-owned `CancellationToken`, a deadline, and a
progress observer on an immutable import plan. Polling is cooperative and independent of progress
delivery. Current import progress covers input acquisition, detection, validation, and final
publication. Fine-grained parser events vary by format, and unknown totals remain `None`.
Returning `ProgressDecision::Cancel` or raising the token prevents publication when observed,
including at the mandatory final gate. Cancellation checks around an opaque backend call can
observe it once the call returns.
[Controlled import example](crates/baozi/examples/import_control.rs)

```powershell
cargo run --locked -p baozi --example import_control
cargo run --locked -p baozi --example wasm_memory
```

## Geometry Preparation

With `format-obj` and `postprocess` enabled, you can lower a polygon and generate smooth normals in
one transaction.

```rust
use baozi::{AttributeDomain, Importer};
use baozi::postprocess::{
    NormalOptions, PostProcessControl, PostProcessOutcome, TrianglePreparationOptions,
    prepare_triangles,
};

let import = Importer::new()?.read_bytes(
    "quad.obj",
    b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1 2 3 4\n",
)?;
let (mut scene, import_evidence) = import.into_parts();
let target = scene.meshes().next().unwrap().primitives().next().unwrap().id();
let report = prepare_triangles(
    &mut scene,
    &[target],
    TrianglePreparationOptions {
        normals: Some(NormalOptions::default()),
        ..Default::default()
    },
    PostProcessControl::default(),
)?;
assert!(!import_evidence.matches_scene(&scene));
assert!(report.matches_scene(&scene));
let PostProcessOutcome::Geometry(preparation) = report.outcome() else {
    unreachable!("the polygon requires triangle preparation");
};
assert_eq!(preparation.reconstructed_primitive_count(), 1);
assert_eq!(preparation.field_effects().normal_writes, 1);
let primitive = preparation.resolve_primitive(&scene, target)?;
assert_eq!(primitive.normals(AttributeDomain::Vertex).unwrap().len(), 4);
```

Import evidence retains its original generation; the postprocess report identifies the output.
The nongeneric `PostProcessReport` exposes `outcome()` as `Unchanged`,
`Geometry(GeometryPreparationReport)`, or `SpaceConversion(SpaceConversionReport)`.
The geometry preparation report counts evaluated targets, reconstructed primitives, and actual
Normal and Tangent writes, replacements and removals. Read the fields from the output primitive
and the total metadata removals from `GeometryPreparationReport::removed_metadata_entries()`.
Smooth normals use Vertex, Corner or Face rows according to the topology, indices and smoothing
groups. Choose the actual field domain for a later standalone Tangent operation. Combined
preparation uses the generated field directly.
Direct operations exclusively borrow the Scene and return a report. A typed error leaves the
caller's Scene and generation unchanged; no recovery or result-unpacking step is needed.
The selected request accepts any number of current-generation primitive IDs. It plans and
reconstructs geometry once, then publishes one generation. Duplicate/stale IDs, a later target
failure, cancellation, or exhausted `PostProcessBudgets` preserve the original Scene.
`resolve_primitive` uses the input ID and the final Scene to resolve a surviving primitive, including
unchanged siblings. Lowering preserves exact strip/fan assembly and polygon Corner/Face origins.
Triangulation rejects malformed or numerically unresolved polygons. The report's `remaps()` borrows
the actual Corner/Face relation for each lowered primitive. Its checked queries remain usable after
Scene destruction while the report lives. Triangles retain separate attribute domains. The
`triangle_vertices` reader described below supplies their draw-order tuples.

Normal generation preserves authored normals by default. `ExistingNormals::Replace` explicitly
replaces them, and `TangentPolicy::Remove` authorizes deleting invalidated tangents and their
owner-local metadata. Smooth mode shares area-weighted normals by Vertex identity and Face
smoothing groups; group zero is hard per face, and UV seams do not split a shared Vertex.
Attribute lookup requires both semantic and domain, so `normals(AttributeDomain::Corner)` and
`texcoords(set, AttributeDomain::Vertex)` select the intended stream explicitly.

`NormalOrientation::StoredOrder` uses the retained triangle tuple. `SceneFrontFace` uses the
Scene's winding declaration and requires an explicit assumption when it is unknown. The request
keeps the Scene's spatial declaration and index order. `generate_normals(&mut scene, target, options,
tangent_policy, control)` and the other single-target functions use this same transaction.

`generate_tangents(&mut scene, target, TangentOptions::new(normal_domain, uv_set, uv_domain), control)`
selects the Normal and UV fields explicitly and emits dense Corner F32x4 or F64x4 according to
the widest dependency or replaced field. The Triangle UV Derivative
v1 algorithm preserves mirrored seams, uses `SignInW`, and performs no cross-face welding or
averaging. It does not claim MikkTSpace compatibility. Existing Tangents are preserved by default;
`ExistingTangents::Replace` replaces a single authored stream. Each Tangent owns its construction
and encoding declarations. Degenerate frames reject the edit. Position, Normal, Tangent and
Texcoord attributes retain their
declared F32/F64 precision; application packing is an explicit conversion.

| Tangent request | Result with morph data |
| --- | --- |
| Generate with Position-only deltas | Generate from base geometry and preserve the Position deltas. |
| Regenerate with Normal or Tangent deltas | Reject with the dependent morph semantic and preserve the input Scene. |
| Preserve an existing Tangent | Keep the authored Tangent and its morph data. |

[Tangent and morph regressions](crates/baozi-postprocess/tests/tangents.rs#L1311)

`convert_scene_space(&mut scene, options, control)` converts an entire Scene to a validated
`TargetSpace`. The target contains handedness, signed up/front axes, meters per unit, and front-face
winding. Unknown source facts need explicit `source_assumptions`; an assumption conflicting with
a known declaration fails. UV origin and tangent-generation declarations are preserved. Positions,
normals, tangents, and authored Matrix/TRS transforms follow one basis conversion; reversed triangle
lanes move all Corner tuples with their indices. Inverse binds and skin corrections use matrix
conjugation, morph positions follow unit-scaled basis conversion, and animation values and cubic
derivatives follow their target semantics without normalization. The report retains source/target
facts and actual assumptions after either Scene is dropped. Camera/light intrinsic axes transform
with the basis while node hierarchy stays fixed; projection distances and light ranges scale with
units, and photometric intensity stays unchanged. Supplemental material thickness and signed
displacement strength scale by the positive unit ratio; unchanged image and text payloads remain
shared. By default, every scaled length must be representable at its retained precision.
Set `length_rounding` to `LengthRounding::Allow` when per-field rounding is acceptable.
An inexact length or an unsupported spatial semantic returns a typed error and preserves the
original Scene. See the
[coordinate contract](docs/model/coordinate-and-render-conventions.md) for the current boundary.

After the required operations, `baozi::postprocess::triangle_vertices(primitive)` borrows one
application tuple per draw Corner of a `TriangleList`. Vertex, Corner, and Face fields keep their
semantic/domain keys and scalar types; influence rows and requested morph deltas follow the same
source Vertex. Equal tuples may repeat. Applications choose their concrete buffers and packing,
and may collect the implicit `0..corner_count` output index stream. See
[application list buffers](docs/model/reading-scenes.md#application-list-buffers) for the
borrowed lifetimes and extraction contract.

Run the import benchmark harness without collecting measurements:

```powershell
cargo bench -p baozi --bench import_baseline --no-run --all-features
```

## Design Docs

Start here:

- [Completed library delivery plan](docs/plans/2026-10-29-001-refactor-library-delivery-plan.md)
- [Offline real-asset consumer and profiling](tools/consumers/assets/README.md)
- [Real-asset integration findings and measurements](docs/reviews/2026-10-31-real-asset-consumer.md)
- [2026-10-29 library state review](docs/reviews/2026-10-29-library-state-review.md)
- [`docs/research/assimp-replication-study.md`](docs/research/assimp-replication-study.md)
- [`docs/adr/README.md`](docs/adr/README.md)
- [`docs/adr/0001-baozi-assimp-compatible-architecture.md`](docs/adr/0001-baozi-assimp-compatible-architecture.md)
- [`docs/model/scene-ir.md`](docs/model/scene-ir.md)
- [Reading a validated Scene](docs/model/reading-scenes.md)
- [`docs/model/coordinate-and-render-conventions.md`](docs/model/coordinate-and-render-conventions.md)
- [`docs/security/parser-threat-model.md`](docs/security/parser-threat-model.md)
- [`docs/roadmap.md`](docs/roadmap.md)

## Development

```powershell
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo nextest run --workspace
cargo nextest run --workspace --all-features
cargo test --doc --workspace --all-features
cargo check -p baozi --examples --all-features
cargo deny check
```

Use `cargo nextest` for tests where available. Keep parser behavior limit-aware and panic-averse.
Parser fuzzing commands and Windows sanitizer notes live in
[`docs/contributing/fuzzing.md`](docs/contributing/fuzzing.md).
GitHub Actions policy, workflow linting, and CI tool pinning are documented in
[`docs/contributing/ci.md`](docs/contributing/ci.md).

## License

Baozi is licensed under either of
[Apache License, Version 2.0](LICENSE-APACHE) or [MIT License](LICENSE-MIT) at your option. See
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) for current third-party and reference-source
policy.
