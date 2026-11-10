# Executable first-touch attribution

Main-executable text first touch is a concrete contributor to the remaining small-path cost. An
isolated intervention that reads code pages before the first real pipeline removes most stage
faults; stack-only prefaulting removes far fewer. It does not explain the entire first-use penalty
and is not a retained performance optimization.

The accepted runtime is `abb3878`. A diagnostic consumer adds only stage fault recording and a
native helper in its own binary. Product source and the consumer library's unsafe-code prohibition
are unchanged. The helper uses the installed macOS SDK's Mach-O/dyld layouts to locate the main
executable's `__TEXT,__text`, then reads one byte per 16,384-byte OS page. It does not execute a
Baozi operation or reuse a Scene before the measured first call.

Four fresh-child modes isolate no intervention, a 256 KiB stack prefault, text-page reads, and
both. The diagnostic binary has 5,438,920 text bytes; text modes perform 332 page-spaced reads and
one final-byte read. Clock, fault-counter and diagnostic metadata setup are primed equally in all
modes. Each child performs three complete public pipelines, with a new importer, plan, import and
operation each time. All returned Scene and output owners reach their normal drops.

Three discarded fresh warmups and 20 retained fresh children per mode/case cover STL1, GLB1 and
one-face OBJ: 276 children, including 240 retained children. Mode and case order rotate. All 828
pipeline observations match the existing corpus's semantic expectations using the collector's
field tolerances. No build, test or profiler runs concurrently.

## What changes

Values are first-call median microseconds / stage fault count, with 20 observations per cell.
These values belong to this diagnostic binary and must not be compared directly with ordinary
qualification binaries or earlier diagnostic layouts.

| Import endpoint | No intervention | Stack only | Text only | Both |
| --- | ---: | ---: | ---: | ---: |
| STL1 | 199.3 / 117 | 206.9 / 110 | 152.7 / 17 | 135.8 / 10 |
| GLB1 | 409.9 / 196 | 474.0 / 186 | 341.3 / 33 | 319.0 / 22 |
| OBJ1 | 239.6 / 134 | 227.2 / 126 | 156.4 / 17 | 149.6 / 9 |

| Preparation endpoint | No intervention | Stack only | Text only | Both |
| --- | ---: | ---: | ---: | ---: |
| STL1, unchanged | 3.146 / 3 | 3.208 / 3 | 1.125 / 0 | 1.000 / 0 |
| GLB1, unchanged | 2.938 / 3 | 3.688 / 3 | 1.042 / 0 | 1.042 / 0 |
| OBJ1, generate normals | 113.9 / 71 | 129.5 / 66 | 70.8 / 6 | 67.6 / 1 |

Text-page reads eliminate about 100–163 import faults and 65 changed-preparation faults in this
binary. Unchanged preparation loses its three faults and falls by about two microseconds. Those
small preparation differences exceed both endpoint IQRs. Import and changed-preparation timings
have much wider dispersion; the exact saved time must not be inferred by multiplying faults by a
single price or subtracting medians without their uncertainty.

The residual first-use cost remains material. With both interventions, changed preparation still
takes 67.6 us on first use versus 28.0 us for the two subsequent complete operations per child,
despite only one first-stage fault. Prefaulting pages does not fully warm instruction caches,
branch prediction, allocator state or other first-use data. The experiment identifies a contributor,
not an exclusive explanation for the remaining difference.

## Consequence for implementation

Prefaulting moves work outside an endpoint. Text-only intervention itself costs about 218–227 us
and faults about 318 pages. It cannot qualify ordinary latency and must not enter product startup.
The useful implementation question is whether the real first-call code working set can be reduced
without changing semantics.

Static inspection of the accepted binary finds a 20,484-byte preparation caller with repeated
inlined control/panic-cleanup branches, including debt checkpoints that tiny operations never
reach. That size alone proves no latency cause. Together with the intervention, it motivates one
bounded experiment outlining the rare debt checkpoint while preserving its exact work frontier,
control state and failure. A smaller body or fewer faults would remain diagnostic; only an
uninstrumented ordinary comparison can retain the change. Prior mapped-error and finite-root
experiments remain rejected and are not revived by this result.

The rare-debt-checkpoint candidate was then implemented as one private helper extraction, with
the exact 256-action frontier and original control/error behavior. All 327 postprocess tests,
strict Clippy and fmt passed. It reduced the linked preparation caller to 15,252 bytes, with a
628-byte out-of-line helper. Two contemporaneous 36-lane ordinary comparisons succeeded
semantically but produced no latency improvement exceeding both endpoint IQRs in both rounds.
STL1 preparation moved from 2.792 / 2.688 us to 2.500 / 2.583 us; candidate IQRs were
0.885 / 0.666 us. The implementation was rejected and its single owned file restored after
hash verification. `cold-debt-checkpoint-*` artifacts retain the source, binary, linked sizes,
raw reports and decision. This negative result does not remove the measured first-touch effect;
it rejects this particular code-layout intervention.

## Read-only caller attribution

A separate isolated consumer splits target collection, the public preparation call, report drop,
target-array drop, and the consumer's preliminary topology gate. Five cases each use three
discarded fresh warmups and 20 retained fresh children, with three complete public pipelines per
child. All 345 observations match the corpus. The helper adds only caller timers; the library is
the accepted `abb3878` runtime. These measurements cannot replace ordinary endpoint qualification.
The capture uses the pipeline endpoint. Standalone preparation performs source-width observation
before its own stage clock, so these stage shares must not be transferred unchanged to that lane.

First-call medians below are microseconds. The remaining column is computed per observation
before summarization, after subtracting the five named children from the preparation endpoint.

| Endpoint component | STL1 | GLB1 | grid2 | OBJ1, changed |
| --- | ---: | ---: | ---: | ---: |
| Consumer topology gate | 1.167 | 1.041 | 1.250 | 1.125 |
| Target collection | 0.125 | 0.125 | 0.125 | 0.125 |
| Public preparation call | 1.188 | 1.084 | 1.042 | 143.625 |
| Report drop | 0.000 | 0.042 | 0.000 | 2.833 |
| Target-array drop | 0.042 | 0.041 | 0.041 | 0.042 |
| Remaining entry/timer work | 0.792 | 0.792 | 0.770 | 0.812 |
| Preparation endpoint | 3.271 | 3.042 | 3.229 | 148.417 |

The report/target destruction is not the dominant unchanged-path cost. The topology gate uses
real public geometry accessors before the public preparation call, so the entire endpoint must
not be labeled library execution. This does not authorize removing the gate, skipping preparation,
moving caller work outside the clock, or changing the comparison workload. It identifies another
real consumer of the same cold geometry-reading path. The changed operation remains dominated
by the public call.

The clock resolves roughly 42 ns ticks in this capture; the median of 40 empty spans per child
is zero. Zero cells in the table mean below useful resolution, not free destruction. The remaining
entry/timer contribution is not attributed to a single mechanism, and instrumented code layout
differs from the normal executable. Results and both source-overlay versions are retained under
`readonly-caller-attribution` and `readonly-gate-attribution` in the machine-local run roots. All
four isolated consumer files were hash-verified and restored or removed after capture.

## Bounded linked-code finding

Independent read-only symbol and disassembly inspection finds one surviving
`validate_node_scene_batches` body (23,392 bytes), so erasing authoring owner parameters has no
demonstrated duplicate preflight loop to remove. Materialization combines real payload and
destructor specializations; its complete instance sizes cannot be counted as control duplication.

Actual retained-geometry validation has two production bodies, 6,332 / 6,360 bytes, reached by
import and changed postprocess respectively. Both consume the same concrete table data and
return the same production error type through different control instantiations. This supports
investigating only the existing private geometry-validation control seam. A virtual boolean
action could share code but also add indirect calls in polygon/sparse loops. No implementation,
byte saving or latency benefit is established. The machine-local
`core-control-codegen-feasibility.md` records exact hashes, addresses, matched instructions,
already-shared helpers, a narrow possible interface and its static rejection gate. It does not
justify a new generalized operation port.

The KTD15 boolean-control candidate was implemented and compiled with all workspace targets and
features, then rejected at its planned static gate. Under the same release profile, ThinLTO still
emitted two geometry algorithm bodies, 4,268 bytes each, at `0x1002c9bf4` and `0x100431948`.
Import and postprocess retained separate direct calls to those bodies. Predicate thunks were
duplicated too, and the two boolean adapters occupied 264 / 268 bytes. The selected algorithm,
predicate and adapter symbols total 12,300 bytes, versus 13,736 bytes for the original two
algorithms and their matched wrappers. That narrow sum is not a complete removable-code budget;
the required single shared algorithm was not achieved.

The experiment stopped before nextest or performance measurement. No forced outlining or wider
validation framework was added. All 21 owned source/test-control files were restored after
checking frozen hashes, with full source, executable, build manifest, static inventory,
disassembly and decision retained under `shared-geometry-validation-*`. No runtime failure or
latency result is claimed for this compile-only candidate.

The separate published-geometry-view candidate subsequently replaced repeated raw storage/proof
pairing in public reads with one constructor accepting only the sealed `SceneStorage`. Independent
review confirmed the immutable-owner premise, with zero remaining P1/P2 findings. All 700 core
tests, 327 postprocess tests, 142 asset-consumer tests, nine scene-consumer tests, 16 fuzz tests,
strict core Clippy and fmt passed without changing tests. Real draft/central `try_new` checks were
preserved. The two ordinary rounds did not show a stable gain: STL1 preparation changed from
2.812 / 2.542 us to 1.771 / 2.458 us, exceeding dispersion only in the first round. No other gain
exceeded both IQRs twice. The two owned source files were restored after frozen-hash checks;
`published-geometry-view-*` artifacts retain the complete candidate, ordinary reports, review and
decision. The accepted runtime remains `abb3878`.

## Evidence and cleanup

Machine-local evidence is under `target/review/format-depth-execution/cold-text-prefault/`:
`build-manifest.json`, `probe`, `retained/report.json`, every raw child record and `summary.json`.
The executable SHA-256 is
`a774d4acbeced1aa5c494b7db58c103cedc37ac9307c882b57742207aa9ac4fd`.
Its exact four-file source overlay and cleanup receipt are under
`.git/baozi-review/format-depth-execution/cold-text-prefault/`.

Both modified isolated consumer files were restored from their verified baseline, and both new
diagnostic files were removed after checking their hashes. Main product source was never
instrumented; the checkout was clean after cleanup. The helper and raw results remain archived.
