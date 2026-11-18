# Baozi

Rust-native model import facade with validated immutable Scenes, borrowed typed
readers, structured errors, and explicit postprocess operations. This is the
application entry point; parser authoring uses the experimental `baozi-import`
extension API, and backend/storage mechanisms remain internal.

Baozi is an experimental asset import and processing library requiring the Rust standard library.
`default-formats` enables STL and OBJ/MTL; `default-features = false` selects no
built-in formats. `all-formats` additionally enables PLY and the selected glTF/GLB
profile. Individual `format-stl`, `format-obj`, `format-ply`, and `format-gltf`
features select each backend. Format declarations are `Unverified`, with no
assigned Baozi maturity; enabling a feature does not imply full format coverage.

Default selection confirms strong declared-extension matches before content fallback; an explicit
Preferred format is tried first. Weak or incorrect hints still permit other detectors. A selected
parser failure is terminal. Failure detection evidence records only actual completed calls;
success retains the selected outcome. This replaces the pre-release all-detector global ranking.

The [glTF/GLB restrictions](https://github.com/Latias94/baozi/blob/main/docs/formats/gltf.md) apply, including selected
scene closure and limited extension support, and encoded images without pixel decoding. Import
retains all seven glTF primitive modes; triangle preparation accepts only its documented topology
profile. Optional `postprocess` provides atomic selected-primitive triangle preparation,
flat/smooth normals, explicit tangent generation, and whole-Scene coordinate/unit conversion including skin
matrices, morph deltas, TRS animation curves, camera projections, and light definitions.
Camera/light reference frames include reflection without adding placement nodes.
Material thickness and signed displacement strength scale with units while image/text payloads
remain shared. The allocation-free `triangle_vertices` reader exposes complete draw-Corner tuples
for application-owned vertex/index buffers, preserving attribute domains without deduplication.
Geometry retains admitted F32/F64 widths. Primitive material assignments distinguish an authored
binding from a generated format default, and bounded owned Scene relations support parent and
node-to-instance navigation without repeated full-Scene scans.

Postprocess operations return one nongeneric `PostProcessReport`. Match its `outcome()` as
`PostProcessOutcome::{Unchanged, Geometry, SpaceConversion}`. Every geometry entry uses the same
owned `GeometryPreparationReport` with actual field counts and borrowed topology remaps.
Resolve input primitive IDs through the report and read fields from the updated Scene.
Common operation, resource, generation and disposition methods stay on the report.
An unchanged result or any returned error preserves the caller's Scene and generation.
Reports and typed error source chains own their evidence independently.
See the [postprocess report contract](https://github.com/Latias94/baozi/blob/main/crates/baozi-postprocess/README.md)
for field counts and borrowed remaps.

Use memory or custom asset IO with `Importer::read_asset` for portable imports.
Byte-only imports deny dependencies; sidecars require an asset IO/resolver path.
The [host bundle example](https://github.com/Latias94/baozi/blob/main/crates/baozi/examples/import_host_bundle.rs)
shows bounded application-owned file snapshots composed with memory IO and explicit import options.
Repository native IO experiments live in the unpublished, standalone
[`baozi-native-io-candidate`](https://github.com/Latias94/baozi/tree/main/candidates/baozi-native-io)
package. Its callers explicitly open a `NativeDirectoryCapability`, construct a
`FileSystemAssetIo`, and pass that backend and a relative `AssetPath` to
`Importer::read_asset`. No target has release-registered native filesystem support.

Start with the [repository quickstart](https://github.com/Latias94/baozi/blob/main/README.md#quick-start) and
[Scene reading guide](https://github.com/Latias94/baozi/blob/main/docs/model/reading-scenes.md). See the
[support matrix](https://github.com/Latias94/baozi/blob/main/docs/formats/support-matrix.md),
[native IO boundary](https://github.com/Latias94/baozi/blob/main/crates/baozi-io/README.md),
[API tiers](https://github.com/Latias94/baozi/blob/main/docs/adr/0006-public-api-versioning-and-crate-stability-policy.md), and
[repository](https://github.com/Latias94/baozi).

Licensed under [MIT](https://github.com/Latias94/baozi/blob/main/crates/baozi/LICENSE-MIT) or [Apache-2.0](https://github.com/Latias94/baozi/blob/main/crates/baozi/LICENSE-APACHE), at your option.
