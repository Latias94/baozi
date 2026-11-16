# Report actual outcomes through one geometry owner

Postprocess now exposes one nongeneric `PostProcessReport` with an explicit
`PostProcessOutcome::{Unchanged, Geometry, SpaceConversion}`. All four geometry operation
families own the same `GeometryPreparationReport`; actual field effects and borrowed topology
remaps belong to its target views. Remove the duplicated owning Normal/Tangent/remap wrappers
and five universal optional kind getters. The resulting application interface is clearer, and
five ordinary no-change Prepare paths also improve by 0.542–0.939 us in both comparisons beyond
each endpoint's IQR. The main OBJ1 Prepare and STL1 Import differences remain unresolved.

The [execution plan](../plans/2026-11-16-postprocess-outcomes-plan.md) follows an actual caller
problem: a Normal request can preserve the existing Normal while generating/replacing only its
Tangent. Previously that changed result had no normal-specific report, requiring the caller to
switch to another getter. Operation identity is not an exhaustive description of actual fields.
Do not discard reports because the comparison drops one immediately. Real applications retain
them for resources, generations, remaps and field effects, including after Scene destruction.

## Application data and preserved behavior

`PostProcessReport::outcome()` borrows the actual closed result. Common operation, input/output
generation, disposition, resources and Scene matching stay. A nongeneric result supports common
logging and heterogeneous report storage without another application enum or type erasure trait.
No optional backend, compatibility getter or public generic report is added. `report_for` builds
one geometry owner directly from completed Core evidence, deleting the normal-only special case
and its post-completion target-kind inspection. Unchanged results have no invented changed owner,
reconstruction count or generation. Typed operation failures and source ownership are unchanged.

`GeometryPreparationReport` retains its target ordering/counts and adds the actual aggregate
removed-metadata count. `PreparedPrimitiveReport` exposes actual optional Normal mode, authored
Normal/Tangent replacement flags and generated-field IDs, alongside existing removal/disposition
and source-origin facts. A tangent-only Normal call is changed Geometry with no generated Normal
or mode. Individually unchanged rows remain in a changed selection with final-generation IDs.
No per-target metadata count is fabricated from the aggregate.

A lowered target yields `TriangulationRemap<'a>` borrowing the geometry report. Keep all four
checked forward/inverse Corner/Face mapping methods, generation/primitive-owner/range failures,
source counts, exact origins and Face prefix offsets. Origin/offset slices borrow the report,
so they outlive a temporary remap and either Scene while the report lives. The view owns no
second buffer or intermediate generation. Existing Vertex identity, precision and explicit
bounds-invalidation declarations remain. Source-field preservation uses actual replacement/
removal flags: adding an absent field preserves existing authored values through their origins.

This changes the common application-result boundary, not any format parser, numeric algorithm,
control scheduler, capacity/work allowance, source projection or failure frontier. It references
Assimp's direct postprocessing of the actual Scene while retaining Baozi's explicit typed remaps
and original-Scene-on-error contract. Assimp executes on `mScene` in `code/Common/{Importer,BaseProcess}.cpp`; its caught process
exception deletes that Scene. It does not supply Baozi's preserved-source-on-error guarantee or
richer report obligations. All public consumers migrate together; obsolete modules/getters are deleted.

## Review and execution evidence

The owning-code implementation is local; disjoint workers migrate nineteen integration-test
files, thirteen facade/Assets/Scene/fuzz files and six maintained documentation files. The independent Assets formatter also normalizes two
pre-existing import groups; their inspected diffs contain only formatting. All changes
are inspected and workers closed. `comparison.rs`, its clocks, fields, normal policy, workloads,
observation/oracle and buffer-copy implementation remain unchanged. Assets changes only its
metrics access to the explicit outcome. Common test-only outcome helpers do not become a
production compatibility facade. Current README/model/ADR 0032 describe the new result boundary.

The first library check and first 2,887-test workspace run pass. Bounded API review then finds a
real P2: the initial `preserves_source_fields()` treats any generated Normal/Tangent as authored
loss. Extend the existing real Strip/Fan combination with the literal preservation assertion;
its targeted run fails. Fix the method to the existing three replacement/removal flags and clarify
maintained documentation. No producer scan or extra validation is added. Preserve the original
review/red receipts. The final workspace run passes all 2,887 tests/six existing skips, including
that assertion. The report records this actual correction rather than claiming uninterrupted green.

Final main-thread sequential Rust 1.95.0 checks in the root target all pass:

- All 29 doctests and strict workspace all-target/all-feature Clippy.
- Independent Assets: 145 tests/one skip; Scene: ten including the external format.
- Fuzz library: sixteen tests; every fuzz binary check.
- Formatting for workspace and the three independent manifests; final workspace fmt and diff.

Freeze 936 qualification Rust/Cargo inputs and the two newly deleted report modules. The four
previously deleted retained-factory files stay absent. The ordinary build has 603 inputs.
Reference is fully qualified runtime `048c1bc3`, SHA-256
`f16e9c39043ccfa5aee4e15cf022ccca50cc39123cf41ad92cc8d675731f289e`, 5,505,024 bytes.
Candidate SHA-256 is `33bbe7f18b682d110a5a337c32ad0f5248519214af09be773a1e884ca5914d83`,
5,504,928 bytes. O3/ThinLTO/CGU1/System/unwind, compiler, input bytes, clocks, work allowance,
precision, fields, normal policy and validators remain. All agents/builds/tests/recorders end
before ordinary sampling. File size is not a latency estimate.

## Two original ordinary source comparisons

Retain the original eight cases/four memory endpoints, twenty fresh retained children after
three excluded warmups. Run reference/candidate then candidate/reference. Every original model/
precision oracle passes. The [64-row export](2026-11-16-postprocess-outcomes-paired.csv) retains
all medians/IQRs, contemporary Assimp values and deltas. Keep the original descriptive screening
rule: same direction, at least 1 us and beyond both endpoint IQRs in both rounds. Its result is
zero qualifying gains/regressions. This is not a confidence interval.

Do not suppress the five smaller repeated reductions that do exceed both IQRs in both rounds.
Their absolute costs matter despite being below that fixed screen:

| No-change memory Prepare | Reference us, R1/R2 | Current us, R1/R2 | Reduction us, R1/R2 |
| --- | ---: | ---: | ---: |
| obj-grid-128 | 1.6460 / 1.7090 | 0.8125 / 0.7705 | 0.8335 / 0.9385 |
| gltf-shared-1 | 1.2500 / 1.2085 | 0.6250 / 0.6665 | 0.6250 / 0.5420 |
| gltf-shared-32 | 1.3540 / 1.1880 | 0.6045 / 0.4790 | 0.7495 / 0.7090 |
| stl-repeated-1 | 1.2495 / 1.0210 | 0.4370 / 0.3750 | 0.8125 / 0.6460 |
| ply-f64-neighbors | 1.2915 / 1.1870 | 0.4795 / 0.5410 | 0.8120 / 0.6460 |

No repeated increase exceeds both IQRs at any magnitude. STL1024 Prepare also decreases nominally,
but round one's delta is below reference IQR, so it is not included in the five. GLB32 Extract
falls nominally in both rounds but does not separate in round two. Retain those limits.

Current absolute values, microseconds R1 / R2:

| Memory endpoint | Current Baozi | Contemporary Assimp |
| --- | ---: | ---: |
| OBJ1 Prepare | 33.6045 / 30.8750 | 5.2080 / 5.3540 |
| STL1 Import | 77.5830 / 71.6665 | 15.8755 / 17.6665 |
| STL1 Prepare | 0.4370 / 0.3750 | 0.3750 / 0.3750 |
| GLB32 Import | 307.1250 / 302.3335 | 155.9790 / 148.0210 |
| GLB32 Prepare | 0.6045 / 0.4790 | 1.0000 / 1.0000 |
| Grid128 Pipeline | 10,389.8750 / 10,344.5625 | 8,645.3960 / 8,689.9790 |
| OBJ16384 Extract | 41.8960 / 42.6460 | 179.1035 / 178.4170 |

The major changed-preparation and small-import medians do not establish a principal repair.
This result closes the located no-change temporary-report mechanism without pretending that
all remaining Assimp differences share it.

## Current native mechanism

Record one standard Processor Trace of the original ordinary candidate STL1 memory Prepare,
using identical copied owned binary/synthetic bytes outside Documents for the established launch
privacy boundary. Recorder/worker exit zero; the original oracle, actual main-image UUID,
function-start endpoint range and zero-gap checks pass. Resolve XML references and sum self
instruction columns once for the actual endpoint/descendant frames, not nested inclusive costs.
The two endpoint intervals have deliberately unresolved display names; their main-image offsets
are matched to the binary's actual function range rather than guessed from nearest symbols.

The current no-change endpoint has **206 exported instructions**, all in two main wrapper
intervals, no report-destructor call, and no recorded VM fault. The preceding `048c1bc3` capture
has 260 wrapper plus twelve report-destructor instructions and one code Page Cache Hit. Current
wrapper range is 7,480 bytes, versus 7,848 before. Actual traces and disassembly support restored
elimination of the discarded unchanged report. The ordinary source comparisons independently
measure the improvement. These are single native executions, not a native latency distribution;
no traced duration or page-fault cost is subtracted to manufacture ordinary savings.

The previous lifetime-only change removed an inactive ledger edge but left that report work.
This actual result-interface consolidation removes it without a report-free operation, padding,
forced outlining, prefaulting, clock changes or workload specialization. Do not infer that an enum
variant count alone predicts compiler behavior, or that all such interface changes must speed up.

No complete 110/RSS/archive campaign is inherited for this source. The most recent complete
qualification belongs to `048c1bc3`, with four repeated over-3x identities. Current final-source
qualification and parent U9 remain open. Machine-local prefix `postprocess-outcomes-20261116`
retains source freezes, all check/red/review closure references, ordinary build/input manifests,
all four paired reports, summary/export and native receipt/summary/function starts/disassembly.
The source interface/necessity/review records are under `.git/baozi-review/format-depth-execution/`.
