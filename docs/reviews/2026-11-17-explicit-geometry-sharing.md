# Share final geometry payloads through ordinary authoring

Core now accepts explicit sharing of a previously authored immutable numeric payload.
glTF uses it for repeated accessor/role bindings with the same declared shape. The
original 32-path reversed comparison finds **zero stable gains and zero stable
regressions**. Keep this as a tested ownership and extension capability; do not
describe it as a repair of the remaining first-call performance gap.

The baseline is runtime `9db5d290`, executable SHA-256
`230cc8fb421bf9ae8b56d65862ccf3486807aac1647aea18081041f210a06450`.
The new ordinary executable SHA-256 is
`f5b340dcc48fd5cc0aac6327382aeb80aae17680bc1d2753b3108a8dae86f787`.
The [bounded plan](../plans/2026-11-17-explicit-geometry-sharing-plan.md)
owns this change. The [preceding complete qualification](2026-11-17-current-runtime-qualification.md)
continues to own the latest full 110-path evidence; it is not relabeled as full
timing qualification of this new executable. Current package evidence is recorded below.

## One optional input reference

`GeometryAttributeLocalId` names a row in the current flat authoring batch.
`GeometryAttributeAuthoring::shared(semantic, domain, target)` refers to an earlier
direct definition. Self, forward, absent and reference-chain targets produce a
typed `SceneValidationError::AttributeReference` with the original coordinates.
The target supplies scalar width, lanes, element count and dense/sparse form.
Each consumer keeps its own semantic, domain, source origin and tangent conventions.
Its schema, cardinality and projected-source restrictions remain checked.

One conditional scratch Vec indexes completed payload owners during construction.
The original operation admits and reconciles its actual backing; handles and backing
drop before its reservation. A batch with no references allocates no such table.
Final descriptors keep existing immutable owners. Scenes retain neither local IDs,
input readers, a lookup table nor the original source error type. Removing or
replacing a defining descriptor in a later edit cannot invalidate another owner.

glTF records the first actual attribute ordinal on its existing admitted binding
row. Reuse requires the same `(accessor, BindingRole)` and equal current lanes/count.
A mismatching declaration keeps its original independent source path. Position,
Normal, Tangent, Color, float data and integer data retain distinct interpretations;
indices keep their position-count domain and independent payloads. Each descriptor's
origin and tangent declarations remain independent. The first-use metadata is
immutable, with no submitted-state cache. Existing source-restart assertions cover
the real synchronous reader frontier; a ParseContext still accepts only one Scene.

The original GLB32 shape has 96 descriptors using three attribute interpretations.
The producer now emits three definitions and 93 references. Initialized attribute
numeric bodies therefore fall structurally from 3,072 to 96 bytes, with 93 fewer
payload-header/backing constructions. All 96 descriptors, their logical cells,
32 topology/index payloads and both instances remain. These are representation
counts, not a measured RSS reduction or a price for the earlier inclusive retention
span. The sampler reports 1,805 original work actions versus 1,808 with sharing in
both rounds; real prefix writes and lookups are not free scalar-copy credits.
GLB1 remains at 362 actions.

Assimp 6.0.6's `glTF2Importer::ImportMeshes` creates an `aiMesh` per primitive and
extracts Position and Normal arrays for each one. Its current destination does not
offer this final-array sharing on that path. Baozi reuses its existing immutable
owner rather than introducing a separate payload pool, parser-buffer adoption,
implicit byte deduplication, global cache, new operation service or compatibility mode.
All Baozi-owned contracts remain the current unpublished v1.

## Behavior and cleanup

Current-source verification passes:

- Workspace all-features nextest: **2,930 passed, six existing skips**.
- Workspace all-features doctests: **29 passed**.
- Workspace all-target/all-feature Clippy with `-D warnings`: pass.
- Assets **145 passed, one skip**; Scene **ten passed**, including the independent
  format's eight cases; fuzz library **16 passed**, all fuzz binaries compile.
- fmt and diff checks pass.

New and strengthened assertions exercise actual payload addresses across primary,
secondary and primitive boundaries; one bounded source pass per definition; native
sparse F64/U32/I32 bits, selectors and defaults; consumer schema, cardinality,
projection and source-origin behavior; precise public reference errors; zero-scratch
controls; denial before source callbacks; cancellation after aliases; and edits whose
surviving owners outlive the old Scene. The original borrowed, non-Debug source error
still survives a later failure after an earlier alias has completed.

The first focused run passed 148/149. Its new denial test incorrectly required all
operation-internal allocations to be absent, including lazy administrative ownership.
The corrected assertion observes the entire operation lifetime, keeps zero source
callbacks and checks zero remaining allocations after completion. No production
limit or cleanup rule was relaxed. The full run above includes that correction.
Four internal-comment lines in three files were subsequently deleted; reconstructing
them reproduces every hash in the 1,070-input verification freeze. Executable logic
and protected tests remain unchanged. The ordinary build freezes and verifies
its own 1,013 inputs and restores only its saved isolated source.

The completed code review returns `status: complete`, `Ready to merge`, and zero
findings across correctness, testing, maintainability, performance, API and reliability.
Its scope is this sharing change, with the ordinary measurement gate subsequently
closed by the actual comparison. It does not complete the parent performance goal.

## Actual archives and extension

The current-source offline package rehearsal passes with Rust 1.95. Ten actual
archives contain exactly 616 matching Rust members: 443 under `src/` and 173
integration-test, example and benchmark files. The frozen member sets and bytes
all match; all ten packaged README files also match. Twelve extracted-package feature
configurations build and execute. The independent format/application passes eight
cases, and the direct extracted glTF conformance consumer passes eight with one
documented skip. The source remains unchanged through the run and member checks.
No package is uploaded. This replaces the older archive evidence for this code,
without replacing its separate full-matrix timing requirement.

## Same ordinary caller, measured outcome

Use Rust 1.95/O3/ThinLTO/CGU1/System/unwind, the established absolute isolated build
path, original models, fields, precision and endpoint clocks. Assimp stays 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`, with separate F32/F64 controls.
The normal build may overlap read-only source review. All agents, builds, tests and
other recorders end before sampling. Each series retains 20 successful fresh
children after the original three excluded warmup pairs. Round one runs reference
then candidate; round two reverses that order. Every model/precision oracle passes.

Microseconds, round one / round two; all rows use memory input:

| Endpoint | Reference Baozi | Sharing Baozi | Same candidate-run Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 33.5835 / 37.4165 | 33.1455 / 30.6665 | 4.854 / 4.646 |
| STL1 Import | 69.2085 / 72.1665 | 71.7915 / 72.229 | 16.0415 / 17.438 |
| GLB1 Import | 184.5205 / 191.4995 | 193.729 / 177.4585 | 127.083 / 125.2085 |
| GLB32 Import | 273.3335 / 270.417 | 270.4795 / 272.250 | 159.146 / 159.3125 |
| Grid128 Pipeline | 9,829.396 / 9,918.7505 | 9,992.8125 / 9,991.083 | 8,255.479 / 8,295.896 |

The [64-row paired CSV](2026-11-17-explicit-geometry-sharing-paired.csv) retains
all medians, IQRs, deltas and contemporaneous Assimp ratios. No path changes by at
least one microsecond beyond both sides' IQR in the same direction in both rounds.
That is the established comparison screen, not proof of statistical equivalence.
GLB32's nominal changes are -2.854 and +1.833 microseconds, against candidate IQRs
of 61.250 and 43.136 microseconds. They support no ordinary speedup claim.

The unchanged five-case Darwin whole-child process-peak method also completes,
with three successful children per engine, no warmups and the original Pipeline
endpoint. MiB:

| Input | Sharing Baozi | Assimp | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 14.984 | 25.641 | 0.584 |
| Grid128 | 24.281 | 36.328 | 0.668 |
| GLB32 | 4.641 | 2.906 | 1.597 |
| PLY F64 neighbors | 3.563 | 4.234 | 0.841 |
| STL1024 | 3.656 | 2.688 | 1.360 |

These are complete process peaks, not isolated Scene capacity. They establish no
measured whole-process memory saving from the smaller attribute bodies. The
[RSS CSV](2026-11-17-explicit-geometry-sharing-rss.csv) preserves the original bytes.

Machine-local `explicit-geometry-sharing-20261117-*` retains the exact build and
source associations, first failure, final checks, four original ordinary reports,
work observations and RSS result. The implementation does not close the original
full-matrix timing requirement or the 1.2x aspiration. No upload, push or PR occurs.
