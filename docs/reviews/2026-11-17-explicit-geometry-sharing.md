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
qualifies the baseline. After committing the new implementation as `dfa6373c`,
two complete original 110-path rounds also qualify this executable, as recorded
below. The original timing requirement remains unmet. Current package evidence
is recorded below.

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

## Complete current-source qualification and remaining gap

After the implementation commit and the bounded native recording below, all
recorders, agents, builds and tests end before two full ordinary rounds. The
original fourteen cases produce 110 paths in each round, with twenty successful
fresh children per engine after three excluded warmup pairs. Source hashes match
before and after both rounds. All model and precision oracles pass. These runs
qualify the same ordinary executable; native observations supply no timing samples.

Microseconds, round one / round two:

| Original endpoint | Baozi | Assimp | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 33.3125 / 31.0000 | 4.8335 / 5.2295 | 6.892 / 5.928 |
| OBJ1 Prepare, memory | 34.7500 / 32.8960 | 5.1875 / 4.5415 | 6.699 / 7.243 |
| STL1 Import, memory | 62.0420 / 70.4580 | 14.2920 / 18.0835 | 4.341 / 3.896 |
| STL1 Extract, memory | 1.4580 / 1.5835 | 0.4790 / 0.5625 | 3.044 / 2.815 |
| STL1024 Import, memory | 74.3335 / 87.8545 | 36.9165 / 40.3540 | 2.014 / 2.177 |
| GLB1 Import, memory | 169.6875 / 181.3130 | 117.3955 / 132.2080 | 1.445 / 1.371 |
| GLB32 Import, memory | 262.5210 / 266.7085 | 158.3955 / 156.5630 | 1.657 / 1.704 |
| Grid128 Pipeline, memory | 10,307.0625 / 9,751.7295 | 8,483.6455 / 8,124.3955 | 1.215 / 1.200 |
| OBJ16384 Extract, memory | 41.8330 / 40.0625 | 177.1465 / 163.2920 | 0.236 / 0.245 |

Each round has **66 paths at or below 1.2x and 44 above**; 43 identities repeat
above 1.2x. Baozi is faster on 58/59 paths. Four/three paths exceed 3x; the three
repeated identities remain OBJ1 Prepare file/memory and STL1 memory Import.
STL1 memory Extract exceeds 3x only in round one. Grid128's round-two ratio is
1.200302, so its rounded table value must not be counted as meeting 1.2x.
The [220-row complete CSV](2026-11-17-explicit-geometry-sharing-complete-lanes.csv)
preserves all medians, IQRs and ratios. This is qualification of current absolute
performance, not a new matched attribution of gains to sharing. The separate
32-path reversed treatment above still establishes no stable gain or regression.

## Current OBJ1 Prepare responsibility

One Processor Trace recording uses the exact committed ordinary binary and
original complete OBJ1 memory Prepare endpoint, including report destruction.
The worker exits successfully, the original numerical oracle passes, image UUID
matches, and the endpoint contains zero trace gaps. Its 36,593 executed
instructions include normal generation (3,804 inclusive instructions) and final
materialization (10,703 inclusive instructions). These subtrees overlap their
ancestors and are not additive removable costs.

The selection-evidence builder is partly inlined into `run_prepared`. Actual
Mach-O function starts, the current disassembly and caller PCs identify three
nonoverlapping descendant groups: evidence counts, 20 instructions; reservation,
551; buffer construction closure, 1,084. Together these located calls account for
1,655 instructions, or 4.523% of the endpoint. The closure includes real allocation,
row data and control work. Inlined parent instructions, binding, transport and
report-time target deallocation remain outside this partial attribution. It is
neither a complete evidence cost nor a microsecond or deletable-work estimate.

A private inline-one-target representation remains a possible small ownership
simplification. This recording does not establish it as the principal first-call
gap; no implementation is selected from its allocation count. The complete current
remaining latency cause is still unresolved. Registry/import initialization is
outside this Prepare clock. No missing-thread or Rust-versus-C++ explanation follows.

Machine-local `explicit-geometry-sharing-20261117-*` retains the exact build and
source associations, first failure, final checks, four paired ordinary reports,
both full reports, work observations and RSS result. `current-obj-evidence-20261117-*`
retains the native receipt, current function starts, disassembly and partial callsite
attribution. The implementation does not close the original timing requirement or
the 1.2x aspiration. No upload, push or PR occurs.
