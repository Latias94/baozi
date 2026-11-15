# Finalize resource observations from the graph's private commits

Remove the final resource-graph structural scan. The private append/commit paths already
establish the node IDs, live origins/targets and matching relation counts that the scan
rechecks. Existing behavior, consumer and actual-package qualification passes. Two reversed
ordinary twenty-four-path rounds find zero repeated gains and zero repeated regressions;
retain the deletion for its closed writer boundary, without claiming a latency improvement.

The latest complete ordinary executable still has four repeated small-model timing breaches.
Both complete 110-path rounds pass every analytical/precision oracle, with five individual
ratios above 3x in each and 40/38 above 1.2x. Five same-method Darwin RSS cases pass. The
broader active goal remains unfinished.

## The removed responsibility

`ResourceGraph::seal` called `validate_relation_storage` to walk every node and relation,
rechecking IDs, outgoing totals, origin membership, available-target membership and count
agreement. That graph is not externally mutable. Primary/new-resource binding appends the
actual indexed node. One `commit_relation` appends its relation and installs checked counts
and adjacency without an intervening extension callback or fallible partial mutation.
The final traversal accepts no new source, dependency identity or request.

Delete that call and the forty-line method. Keep actual node/relation/revision state, request
identity and authority checks, exact cached-snapshot binding, cycle/depth traversal and
limits. Seal still rejects MissingPrimary, AlreadySealed and outstanding requests, admits
both output vectors and polls before infallible ownership transfer. Backing and string
owners still move into the real report. Scratch cleanup, parser acceptance, final cancellation
and Scene publication keep the original operation and failure precedence.

Only `crates/baozi-import/src/resource_graph/mod.rs` changes at runtime. ADR 0041 describes
the actual write/seal boundary. No compatibility validator, debug replay, new proof, cache
or trusted-format mode remains. Removed traversal work contributes no fabricated work or
polls: actual ResourceGraphWork totals and tight budget outcomes naturally change by the
work no longer performed. Existing tests retain real acquisition, incomplete request,
identity, authority, large-graph/depth, exact backing, output-admission and cancellation
coverage. No test is added merely to restate the deleted implementation.

The three fresh read-only reviews separate this shared deletion from format concerns.
STL's current numerical path already borrows fixed records and writes final finite pools;
there is no second full float-validation pass to delete. The smaller Geometry-tail summary,
temporary ResourceIdentity string and known Prepare descriptor-bridge observations remain
unpriced. They are not selected as explanations of the fixed-cost gap. Assimp's loader uses
direct final construction and its facade has no equivalent final acquisition-topology replay,
but it supplies neither Baozi's detached observations nor its invocation limits. Keep actual
Baozi obligations rather than copying absence of those features.

## Ordinary source qualification and paired result

Freeze all 880 release inputs before verification. Pass Rust 1.95.0 workspace nextest
2,878/2,878 with six existing skips; 29 doctests; strict workspace all-target/all-feature
Clippy; fmt; assets 145 with one existing skip; Scene nine, including independent-format
coverage; and fuzz library sixteen. All commands run serially with the root target.

Build at the same absolute isolated source path, O3/ThinLTO/CGU1/System/unwind. Every local
crate is recompiled without a diagnostic wrapper, preventing the preceding compiler-group
profile experiment from supplying a cached artifact. Restore only the owned isolated overlay
to its original hashes; main source is never restored. Reference SHA-256 is
`d305deab29c3732b19380c958d2aed716a4d28fc9c061aa48bac1eb501638266`, 5,681,632 bytes.
Candidate SHA-256 is `5951a16c761b0432c682cf57fc026e02bc2eef3e8c83a26203c18016f2f8c9ef`,
5,681,392 bytes. Exactly one release input differs. File size is not a working-set or time metric.

The [forty-eight paired rows](2026-11-15-resource-writer-closure-paired.csv) keep each variant's
own median, IQR and Assimp observation. Each path/engine retains twenty fresh children after
three excluded children, reference/candidate then candidate/reference. All original analytical
and precision oracles pass. Zero repeated changes means none exceeds both IQRs in both rounds;
it does not establish equality of all allocator or instruction behavior. Primary-only STL
Import is 76.7295/77.1245 us before and 84.3535/78.2920 us after; the differences do not separate
dispersion. Do not relabel the deletion as the large first-call repair.

Actual offline package rehearsal creates ten archives and verifies all 438 current Rust
members' exact sets and bytes. Twelve feature consumers build and execute. The extracted
independent-format suite passes eight tests, and direct glTF conformance passes eight with
one existing ignored test. These are current artifacts, replacing the older 1348c17 package
checkpoint for this source. No package is uploaded or published.

## Current complete comparison

The [220-row export](2026-11-15-resource-writer-closure-lanes.csv) contains the original fourteen
cases / 110 paths, including file/memory and the separate F64 PLY control. Run two complete
rounds with the unchanged runner and pinned Assimp 6.0.6. Every path/engine has twenty successful
retained children after three excluded children. No Cargo, agents or other collectors overlap.
Values below are microseconds, round one / round two; these are current ordinary results.

| Memory endpoint | Baozi | Assimp | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 Import | 124.7290 / 142.4380 | 885.0630 / 869.9375 | 0.1409 / 0.1637 |
| OBJ1 Prepare | 31.8960 / 35.1455 | 4.0625 / 4.8330 | 7.8513 / 7.2720 |
| Repeated16384 Import | 2,565.7085 / 2,399.8750 | 2,576.4170 / 2,467.3335 | 0.9958 / 0.9727 |
| Repeated16384 Prepare | 592.2295 / 582.8540 | 554.1665 / 536.9580 | 1.0687 / 1.0855 |
| Grid128 Import | 10,742.4580 / 10,057.0210 | 8,026.4170 / 7,683.8330 | 1.3384 / 1.3089 |
| Grid128 Pipeline | 10,607.3125 / 10,625.7085 | 8,693.5630 / 8,561.4170 | 1.2201 / 1.2411 |
| GLB32 Import | 292.7085 / 294.3540 | 149.7915 / 155.6870 | 1.9541 / 1.8907 |
| GLB32 Pipeline | 358.5415 / 370.1040 | 175.8750 / 188.7705 | 2.0386 / 1.9606 |
| STL1 Import | 80.7705 / 82.5215 | 15.4585 / 15.5000 | 5.2250 / 5.3240 |
| STL1 Pipeline | 132.3960 / 113.7080 | 35.9375 / 34.9795 | 3.6841 / 3.2507 |

The repeated over-3 identities remain OBJ1 Prepare in file/memory and STL1 Import/Pipeline
in memory. STL1 memory Extract is additionally above 3 in round one, and F64 PLY file Extract
in round two; neither is repeated. Those ratio thresholds are different from a paired
regression result and do not by themselves attribute an effect to this deletion.

The separate Darwin `/usr/bin/time -l` observation retains three fresh whole-child Pipeline
samples per case. This is process-lifetime peak RSS in MiB, not heap attribution or endpoint
resident memory. All five pass the prescribed ratio; values retain the original method.

| Case | Baozi MiB | Assimp MiB | Ratio |
| --- | ---: | ---: | ---: |
| obj-repeated-16384 | 15.234375 | 25.625000 | 0.5945 |
| obj-grid-128 | 24.515625 | 36.281250 | 0.6757 |
| gltf-shared-32 | 4.843750 | 2.890625 | 1.6757 |
| ply-f64-neighbors | 3.781250 | 4.265625 | 0.8864 |
| stl-repeated-1024 | 3.890625 | 2.703125 | 1.4393 |

## Consequence for the next diagnosis

The [fixed-profile localization](2026-11-15-profile-crate-localization.md) demonstrates a
compiler treatment capable of large Import improvements while preserving all source work.
Its exposure belongs to actual compiler invocations; generics and ThinLTO prevent assigning
those changes to independent business modules. Together with the current warmed OBJ capture,
it directs large-Import investigation toward real format-side compiled execution before
another central-table rewrite. It is not adopted PGO or a demonstrated removable predicate.

For tiny first calls, the existing first/subsequent and system-CPU/fault observations establish
substantial first-use state plus a smaller persistent gap. They do not isolate code pages,
allocator, cache and prediction shares or price each retained product obligation. This deletion
closes a real repeated responsibility and rejects it as a demonstrated large latency remedy.
Do not continue a generic inline/arity/accounting micro-optimization sweep from this result.
Any next source change needs a new distinguishing cost or a concrete product/interface defect.

Machine-local `resource-writer-closure-20261115-*` artifacts retain the source freeze, all
checks, exact package archive verification, ordinary build, raw paired/full/RSS reports and
reconciled exports. The maintained-source association is recorded after committing this unit.
