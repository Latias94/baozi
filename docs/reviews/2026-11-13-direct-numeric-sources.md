# Read numerical sources through the existing checked destination writer

This change gives glTF and the independent binary format a synchronous source-to-destination
route without complete submission-only numerical vectors. Core owns the final allocation,
finite/index checks and deferred Scene relations. Format code owns byte interpretation and its
source-specific rules. PLY keeps its row accumulators and slice constructors. The production
format set stays STL, OBJ/MTL, PLY and glTF/GLB.

The implementation is based on `0352d290d46b8d73a4f76120fe3791f7b1139db2`, which already qualifies
Rust 1.100 compatibility while retaining MSRV 1.95. This source change is measured with Rust
1.95 on both sides; the [compiler comparison](2026-11-13-rust-1.100-assessment.md) remains a
separate experiment. The user's product priority governs retention: measurements find design
costs and regressions; a ratio alone does not require an unlimited search.

## Shared responsibility and actual format calls

`GeometryValueSource<T, E>::read(scalar_offset, destination)` returns the number of scalars written.
A closure can implement it directly. Attributes expose native F32/F64/U32/I32 source constructors;
primitives accept an index source. The existing retained field factory admits the full read/write
action envelope and physical owner before the first read. Core uses a fixed 32-scalar stack block,
then its existing checked writes. A source cannot borrow the import context or mutate a final Vec.
Final tables, candidates and Scene retain neither the source/error type nor borrowed input.

E is Copy at the retained factory boundary and need not implement Debug, Error or static.
Infallible defaults keep empty and slice-only constructors easy to infer. `with_geometry` moves a
static builder to the actual geometry error type. A source count mismatch produces typed
`AttributeSourceCount` or `IndexSourceCount`; source E retains its original format-owned value.
A rejected source has no completed draft or invented Scene validation detail.

The two complete callers establish the common interface:

| Caller | Actual input and removed transport | What remains format-owned |
| --- | --- | --- |
| glTF | Bound native Accessors; both complete F32/U32 base transport pools and their consumers are deleted, including custom unsigned fields and explicit indices | Normalization, sparse order, stored/decoded bounds, color expansion, unit directions, tangent W, index restart, Accessor/source identity |
| Independent binary fixture | Checked byte spans; three complete position/index/Corner-UV vectors are deleted | Binary layout, exact first-missing-scalar truncation coordinates, typed vertex cap, dependency declarations and original failure codes |
| PLY | Actual row accumulation remains a slice input to the same checked writer | Property interpretation, variable-length lists, Face/Corner domains and declared precision |

The original operation supplies both conversion and destination work. Each bounded source chunk
adds one real returned read action to the existing write actions. `run_bounded`'s maximum cost
controls cancellation debt separately from that one work unit. Eliminated staging has no
compensating semantic counters, credits or permits. glTF pre-IO source caps remain checked before
buffer acquisition. Morph, influence and animation storage retains actual consumers.

Assimp 6.0.6's [glTF importer](../../repo-ref/assimp/code/AssetLib/glTF2/glTF2Importer.cpp) extracts
Accessor values into final `aiMesh` arrays. Its [PLY loader](../../repo-ref/assimp/code/AssetLib/Ply/PlyLoader.cpp)
interprets properties into actual mesh arrays. These ownership choices inform this cut. Baozi
retains the source precision, Face/Corner fields, fallible allocation, explicit editing and
cooperative control exercised by its own callers. No threading or async difference explains
these synchronous resident-input lanes.

## Integration findings and measured corrections

The first real source-error regression lost its format details after construction stopped.
The failure-storage entrance still required a Running service region. The original operation
now lends only failure storage after a returned KnownError and provisional Requested cause.
Its actual storage limits, polling and physical lease remain active; ordinary body execution
cannot resume. The existing first-trusted Control/Ledger/ProductGraph precedence is unchanged.
A callback panic remains contained by the original retained factory, with its ProductGraph code
`0x544f5554`, zero publication and released prior owners.

The complete first implementation passes behavior checks but exposes two new costs. These are
actual findings, not predicted savings from deleting source lines.

| Measurement | Base 0352d29 | First complete implementation | Corrected implementation |
| --- | ---: | ---: | ---: |
| Linked machine code, bytes | 3,957,300 | 5,250,076 | 4,402,536 |
| Copies of each inspected deformation/profile/node algorithm | 1 | 4 | 1 |
| glTF AttributeStorage, bytes | 96 | 352 | 88 |
| glTF PrimitiveStorage, bytes | 536 | 672 | 536 |
| Shared1024 requested heap peak, bytes | 4,312,229 | 5,362,053 | 4,143,109 |

Typed source E initially specialized unrelated common construction through each format-local
submission root. Core now orchestrates an E-free head, geometry with E, and an E-free tail.
Import defines two concrete forwarding functions once. They move actual owners and the live node
compiler under the same execution; Core still owns domain order, remaining limits, Validate,
producer-coordinate recovery and candidate construction. There is no extra stage allocation,
error/output slot, registry or second materializer. The three inspected large algorithms each
return to one linked body, saving 847,540 bytes relative to the first implementation. The corrected
binary still has 445,236 more machine-code bytes than the base.

A reader embedded in each small glTF field initially outweighed the removed pools. Fields now
store a compact source-table index. Only the same actual Accessor plus interpretation/role reuses
a binding. Position, Normal, Tangent, Color, data and index-position-domain roles remain distinct.
Reading offset zero rewinds that binding for another real field. The temporary sorted lookup is
admitted for its actual capacity and insertion work, then dropped before submission. Final field
payloads remain independently owned; there is no decoded-value cache or equality-by-pointer rule.

Requested-heap diagnostics execute the existing full comparison call, including setup, preload,
import, observation and Scene destruction. Four cases, three repetitions and both variants give
24 successful original semantic/precision observations. These are requested allocation figures,
not phase RSS or latency:

| Input | Peak bytes before / after | Requests before / after | Remaining after Scene drop |
| --- | ---: | ---: | ---: |
| GLB32 | 163,607 / 161,143 | 625 / 626 | 3,808 / 3,808 |
| Shared1024 | 4,312,229 / 4,143,109 | 10,560 / 10,561 | 3,808 / 3,808 |
| Unique256 | 2,198,459 / 2,472,091 | 2,893 / 2,916 | 3,808 / 3,808 |
| STL1 | 26,316 / 26,348 | 236 / 236 | 3,349 / 3,349 |

Unique256's 273,632-byte peak increase and 23 extra requests are a remaining binding/capacity
cost. Total requested bytes rise from 4,004,026 to 4,655,546. Shared1024 saves 169,120 peak bytes;
GLB32 saves 2,464. The STL control's extra 32 bytes are recorded without a staging-saving claim.
The initial ordinary paired corrected-source experiment finds no repeated gain or regression
beyond both endpoint IQRs. A final post-format build then finds a repeated Unique256 regression:
import 2,377.917 / 2,383.292 us becomes 2,491.792 / 2,498.104 us, and pipeline increases by
95.230 / 112.646 us. These differences exceed both endpoint IQRs in both rounds. No speedup is
claimed, and the initial unseparated result does not override that later finding.

One bounded correction removes a redundant host storage entrance in glTF binding construction:
reserve only when the actual table has no spare capacity. Existing work admission, session-bound
reserved writes and real growth admission remain. An already admitted insertion previously called
reserve on two capacity-fitting vectors, which still polled the host. All 538 glTF tests and nine public facade control tests pass after this one-file correction,
as do strict glTF library Clippy on 1.95 and 1.100 and final formatting. The final paired
comparison has no repeated gain or regression by the declared both-IQR rule. Unique256 import
is 2,431.333 / 2,248.583 us in the contemporaneous base and 2,457.520 / 2,457.396 us in the final
candidate. Its +26.188 / +208.812 us differences are not separated in both rounds. The earlier
stable regression remains recorded; this result neither assigns all of it to polling nor proves
a final speedup.

## Final source qualification

The corrected frozen source has the following executed results:

| Scope | Result |
| --- | --- |
| Rust 1.95 workspace, all features | 2,871 passed, six existing skips, 167 binaries; run `b6303975-3847-4a09-835f-12385daba64e` |
| Rust 1.95 workspace, all targets/features, strict Clippy | Pass |
| Workspace doctests, warnings denied | 29 passed |
| Independent assets consumer, all features | 145 passed, one existing skip |
| Independent Scene consumer, all four formats plus external parser | Nine passed |
| Fuzz library and all fuzz binaries | 16 passed; all binaries compile |
| Rust 1.100 workspace libraries, strict Clippy | Pass |
| Rust 1.100 independent Scene consumer | Nine passed |
| Standalone Scene strict Clippy and workspace/Scene formatting | Pass |
| Actual offline archives | Ten crates, 445 exact Rust source members; all twelve feature consumers pass |
| Archive-based external format and direct glTF conformance | Eight passed each; one existing glTF exporter skip |

The source freeze covers 939 Rust inputs and manifests, including untracked new modules; their
hashes remain unchanged across these checks. The first complete implementation's 2,870-test
receipt remains historical. Corrective Core tests initially confused Core declared construction
metrics with operation consumed actions. Their baselines now use the existing actual domain
metrics; the exact-success/one-less-failure and Validate/cancellation assertions remain. No
production work limit was changed to make them pass.

The original source-error tests verify scalar 73's format details without Debug on E and the
factory-contained panic. Core covers native widths, borrowed error/input lifetime, count
mismatches, finite/index rejection, storage cleanup and the original cancellation frontier.
glTF covers repeated bindings, role/index-domain separation, sparse values and scalar blocks
crossing tuple boundaries. The external parser retains precise partial-scalar truncation offsets,
nested declaring-resource IO, loss authority, zero publication on failure and detached buffers.
Three initial facade assertions expected a removed Vertices emission. They now assert actual
output backing equals the successful fixture and its literal position minimum, retaining the
original control, milestone and release assertions.

Four bounded independent reviews cover the initial writer, source/format mapping, failure-storage
loan and corrective common-stage/binding cut. They report no unresolved confirmed findings in
those scopes. They are source reviews; execution and measurements are the separate evidence
above. Their original receipts, including in-progress execution context, are not rewritten.

The package rehearsal resolves the actual extracted archives, without substituting checkout
dependencies. Source member sets and bytes match the frozen source, including new Core common
construction and glTF source modules. This qualification is for aarch64-apple-darwin; it adds no
publication, native-backend or other-platform claim. The unchanged Assimp F32/F64 controls retain
their previous 10/7 passing CTest receipts.

The final executable has SHA-256
`c3203f0636b092786bbe90f349bc40aaffd8a5662eed5eccc70379f19775ba98`.
The earlier corrected pre-format executable `9b61d69f…` and post-format executable `15f72456…`
keep separate receipts, including the latter's Unique256 finding. The final executable has
4,401,976 machine-code bytes, 444,676 above the base. The earlier heap/layout/algorithm-instance
diagnostics above remain identified as the corrective implementation before final formatting
and the one-file reserve follow-up. They are not final ordinary latency or RSS observations.

The full 2,871-test workspace qualification precedes that final one-file change. Hash comparison
confirms the other 938 inputs are unchanged; the final changed glTF source is covered by the
538-test suite, public control tests, both-compiler strict library checks and a repeated actual
archive rehearsal. Ten final archives again contain the exact 445 current Rust source members.
All twelve feature consumers, external format eight and glTF conformance eight pass; the same
export-only test remains ignored. No source change follows the final ordinary build/collection.

## Ordinary comparisons and remaining differences

Both ordinary executables use the main checkout path, Rust 1.95/O3/ThinLTO/one codegen unit,
System and unwind, with source hashes checked around builds and collection. Reference0352d29
SHA-256 is `2d794a10f52163972eac28d1c5d5549345f96f263ccdaae1dc9c0644e12296d2`.
No imported-scene priming, allocation instrumentation, service omission, clock change or workload
change enters ordinary timing. Each lane retains 20 fresh children after three excluded warmups.
The two-round paired comparison reverses reference/candidate order in round two; the existing
Assimp F32/F64 controls preserve all original analytic and precision checks.

[All 24 paired observations](2026-11-13-direct-numeric-lanes.csv) contain exact medians, IQRs,
absolute/percentage deltas and contemporary Assimp values. Zero gains and zero regressions exceed
both endpoint IQRs in both rounds. Selected import medians below are microseconds, round one /
round two; signs and separation in the CSV govern interpretation.

| Input | Before | Final | Difference |
| --- | ---: | ---: | ---: |
| Shared1024 | 3,321.542 / 3,217.792 | 3,180.833 / 3,174.562 | -140.709 / -43.229 |
| Unique256 | 2,431.333 / 2,248.583 | 2,457.520 / 2,457.396 | +26.188 / +208.812 |

The [220-row complete comparison](2026-11-13-direct-numeric-full-lanes.csv) contains two full
14-case / 110-path rounds. All original semantics and precision checks pass. Ratios above 1.2
number 55 / 52, with 50 repeated paths; ratios above 3 number 17 / 18, with 17 repeated. These
are final-source values, not a paired estimate of any individual deletion. Neither the 1.2
aspiration nor the earlier timing ceiling is achieved. Representative memory-import medians:

| Input | Baozi us R1 / R2 | Assimp us R1 / R2 | Ratio R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ repeated16384 | 2,579.833 / 2,579.042 | 2,497.583 / 2,491.833 | 1.033 / 1.035 |
| Grid128 | 11,007.979 / 11,004.896 | 7,567.959 / 7,419.959 | 1.455 / 1.483 |
| GLB32 | 338.146 / 325.750 | 152.105 / 151.188 | 2.223 / 2.155 |
| STL1 | 111.834 / 105.396 | 19.188 / 17.708 | 5.828 / 5.952 |
| STL1024 | 141.250 / 145.958 | 43.895 / 42.167 | 3.218 / 3.461 |
| PLY F64 neighbors | 126.646 / 128.792 | 137.895 / 139.812 | 0.918 / 0.921 |

Five separate Darwin whole-child pipeline/memory observations use three fresh children per
engine, zero warmups and the collector's unchanged native measurement. They are not stage heap
or paired before/after results:

| Input | Baozi median bytes | Assimp median bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ repeated16384 | 16,187,392 | 26,869,760 | 0.6024 |
| Grid128 | 25,313,280 | 38,027,264 | 0.6657 |
| GLB32 | 5,406,720 | 3,031,040 | 1.7838 |
| PLY F64 neighbors | 4,145,152 | 4,440,064 | 0.9336 |
| STL1024 | 4,407,296 | 2,818,048 | 1.5640 |

All five satisfy the existing 3x memory criterion. This does not identify the source of all
resident-page differences or prove that every workload uses less memory.

## Remaining concrete design cost

A bounded source audit reconciles Unique256's request delta with the actual growth paths.
Its 768 attribute bindings grow to 1,024 slots in nine allocations, 256 index bindings grow in
seven, and the 1,024-row temporary lookup grows in nine: 25 allocations versus the old two
pre-reserved numerical pools, matching the observed +23. Replacement growth keeps old and new
backing live together. Each persistent binding also keeps mutable observed extrema, a partial
tuple and iterator progress although actual fields are consumed sequentially. Nested shape and
numeric enums make each table slot large enough for their largest alternative. This explains a
concrete storage mechanism; it does not independently price every added peak byte or microsecond.

Assimp's extraction-local working state suggests a bounded next glTF change: retain checked
immutable descriptors and give only the active field a cursor and observed bounds. That is a
format-local lifetime correction, not a new Core source interface, decoded cache, scheduler or
validation bypass. Its net effect must include any adapters and activation costs. It remains
unimplemented in this commit. Public source usability and complete transport removal are
established here; the remaining metadata cost and timing differences stay visible.

Local receipts under `target/review/format-depth-execution` include corrected/final validation
inputs, original failed attempts, four independent source reviews, paired/full collector reports,
heap/layout diagnostics, exact archive/member identities and ordinary build manifests. Final
names use `direct-numeric-binding-capacity-*`; earlier candidate prefixes are historical and are
not overwritten. The tracked CSVs retain the shareable numerical observations.
