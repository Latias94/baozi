# Keep normalized glTF geometry in flat owner tables

Normalized glTF geometry now owns one primitive table and one attribute table.
Logical meshes and primitives store ranges into those tables. This removes
primitive-owned attribute vectors, mesh-owned primitive vectors, and the
submission survey that counted nested records before flattening them.

The two-round complete-call experiment finds a stable GLB32 subsequent-call
reduction of 2.854/3.354 microseconds. It does not establish a first-call gain
or resolve the remaining Baozi/Assimp difference.

## Ownership and remaining work

Previously each of the original GLB32 model's 32 primitives created a separate
attribute container. Submission traversed the nested containers to count
records, allocated flat authoring tables, and traversed them again to project
descriptors.

Construction now appends descriptors to the actual shared tables. Derived
host-sized ranges preserve mesh/primitive membership and source order.
Submission reserves from the tables' actual lengths and projects each table
once. It discovers real influence presence during primitive projection.
There is no additional count directory, compatibility path or public interface.

The final descriptor projection still earns its place: it borrows the stable
accessor bindings for synchronous submission. This change does not introduce
self-references or share final canonical numeric payloads. Global declaration
checks, selected geometry preflight before dependency I/O, resource/origin
association, actual ledger limits, cancellation and checked numeric writes
remain. Existing source fixtures move to the same range representation.

## Measured result

Use the same uninstrumented private complete caller, source path, dependencies,
Rust 1.95 release profile and original GLB1/GLB32 inputs as the
[adjacent-checkpoint reference](2026-11-17-gltf-adjacent-checkpoints.md).
Each variant/case/round runs 23 fresh children, excludes three and retains 20.
Each child performs first, four excluded, 128 subsequent and last complete
calls. Round two reverses variant and case order.

All **184 children, 24,656 complete calls and 368 first/last semantic and
precision checks pass**. All non-time observations match, including the
reported import work: GLB1 is 362 and GLB32 is 1,805 in both versions.
The comparison allowed that work field to decrease when removing actual work;
it did not decrease in these observations.

Microseconds, round one / round two:

| Input and call | Reference | Flat tables |
|---|---:|---:|
| GLB1 first | 129.771 / 124.521 | 125.271 / 126.333 |
| GLB1 subsequent | 24.469 / 25.032 | 24.292 / 24.198 |
| GLB32 first | 213.376 / 205.334 | 210.355 / 210.313 |
| GLB32 subsequent | 91.427 / 91.490 | 88.573 / 88.135 |

GLB32 subsequent medians improve by **3.12% / 3.67%**. Reference IQRs are
0.907/0.521 microseconds; candidate IQRs are 1.370/0.672 microseconds.
Both reductions exceed 1 microsecond and both versions' IQRs. No other
first/subsequent/last series qualifies in both rounds, and none establishes
a stable regression. The [CSV](2026-11-17-flat-gltf-normalized-geometry.csv)
keeps every median and IQR.

These are diagnostic caller results, not new ordinary CLI timings. Assimp
is not retimed. Do not replace the original 110-path qualification or compare
these medians to another executable's Assimp measurements.

## Verification and next responsibility

glTF all-features nextest passes **539/539**; assets pass **145**, with one
existing skip; fuzz library tests pass **16/16** and all fuzz binaries compile.
Strict glTF all-target/all-feature Clippy, formatting and diff checks pass.

Reference binary SHA-256:
`d91ef636e76dc556e8be3aece607abf26369434c035e59ee6f8050ca9b89badb`.
Candidate SHA-256:
`a8f61f8e5909f108c60e1f4cdff8110b44935f086b44ac5ad37152cbd93c7dee`.
Machine-local `gltf-flat-normalized-geometry-20261117-*` retains the exact
1,073-input source manifest, build, verification and complete observations.

The declaration decoder still owns a general attribute map per primitive.
A separate source audit finds that its post-sort semantic duplicate scan
duplicates decoded-key uniqueness plus canonical semantic naming. Fixed
POSITION/NORMAL/TANGENT slots and a document-owned ordered variable tail are
the next concrete format representation candidate. They are not implemented
or priced by this result. Baozi-owned contracts remain v1.
