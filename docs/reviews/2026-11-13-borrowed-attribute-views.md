# Borrow attribute descriptions; bind numerical payloads at the loop

The public attribute view now borrows its final stored descriptor and matching names pool.
Semantic, tangent and payload descriptions are projected when requested. A normal-generation
task binds the original logical count and borrowed payload once before entering its numerical
loop. This is one common representation change, independent of source format.

Retain the concrete lifetime and interface correction without a speedup claim. The first
light-view implementation causes a real repeated large-OBJ preparation regression. Its
follow-up removes a surviving per-position payload projection. Two complete comparisons of that
follow-up show **zero repeated gains and zero repeated regressions**, and the separate existing
full-asset element consumer also has no separated repeated change. Neither result establishes
the overall timing goal: 17 paths remain above 3x in both final rounds.

## Actual representation and consumers

The reference is the qualified [direct geometry reader](2026-11-13-direct-geometry-reads.md),
runtime `04a2102`, binary SHA-256
`6826c13d835c99003ffb04c19d5d7f98c5a26893d450ced1708e572438ff3d9e`.
It already removes the construction semantic-row bridge. Its `AttributeRef` still eagerly
contains semantic, tangent and data projections alongside the current-generation metadata token.
Every candidate inspected during a semantic/domain search pays those projections.

The new view stores the metadata token, `&StoredAttribute` and a borrowed names slice. The private
`from_stored(scene, row)` obtains them together, preventing independently paired descriptors,
text and payloads. Returned text and scalar slices retain the Scene lifetime independently of
a temporary view. `Clone` and `Copy` remain; manual `Debug` resolves the same useful public fields
only when formatting. No shared owner is cloned or numerical buffer copied by these reads.

The eight F32/F64/U32/I32 dense/sparse variants, original logical count, sparse explicit/default
presence and exact scalar bits remain. `element()` matches the original stored payload directly,
with the existing checked dense slices and sparse binary search. It does not build `AttributeData`
on each element read. Geometry IDs, same-generation owner/range refusal, material assignment,
instance node coordinates and namespaced tangent declarations retain the prior implementation.

There is a deliberate pre-release API change: `semantic()`, `tangent_conventions()` and `data()`
lose `const`. `metadata_owner()`, `domain()`, `lanes()`, `len()` and `is_empty()` remain `const`.
Receivers, return types and lifetimes are unchanged. There is one view representation, with no
compatibility feature, alternate backend, cache, proof registry or new public scheduling API.

The existing normal kernel's `PositionSource` implementation previously held `AttributeRef`
and called `data()` for every logical position read. With the eager view this copied an existing
description. With the light view it repeatedly rebuilt that description. The first light-view
binary's face reader calls that adapter; its 664-byte next-symbol span contains a direct call
to `AttributeRef::data`. The projection therefore survives linking. These are static call sites,
not dynamic counts or an exact time attribution.

`NormalInput` now creates its private `BoundPositions { count, data }` once. The kernel borrows
the same scalar pools through that task-local description. The old `PositionSource for
AttributeRef` implementation is replaced, including its real test/diagnostic callers. No source
positions, dense sparse expansion or decoded values are retained. No work event, action cost,
scalar validation, control frontier or output ownership changes. The final 628-byte bound reader
has no call to `AttributeRef::data`; ordinary code layout can still affect timing.

Assimp 6.0.6's [mesh representation](../../repo-ref/assimp/include/assimp/mesh.h) and
[normal generator](../../repo-ref/assimp/code/PostProcessing/GenVertexNormalsProcess.cpp) similarly
separate final fields from extraction-local loop state. The useful principle is to borrow the
stored description at the API boundary and bind the selected values for a complete loop.
Baozi preserves original precision, sparse presence, bounded control and atomic output ownership.

## First measured variant: reject its regression

The first ordinary light-view binary is
`b29674f1c4e05ffd0d86e91427d50bd1da1800520012d050076280347a863c53`.
Two reversed-order complete 110-path pairings retain every original semantic/precision check.
The [220 observations](2026-11-13-borrowed-attribute-view-first-lanes.csv) show two repeated gains
and two repeated regressions beyond both variants' IQRs. Microseconds, round one / round two:

| Endpoint | Reference | First light view | Decision |
| --- | ---: | ---: | --- |
| OBJ16384 prepare, memory | 1,207.688 / 1,198.833 | 1,335.584 / 1,315.104 | Repeated regression |
| OBJ16384 prepare, file | 1,186.396 / 1,202.667 | 1,299.688 / 1,325.979 | Repeated regression |
| GLB32 extract, memory | 11.584 / 11.000 | 9.375 / 9.417 | Repeated gain |
| GLB32 extract, file | 11.313 / 11.063 | 9.521 / 9.292 | Repeated gain |

The OBJ memory increases are 127.896 / 116.271 us, versus maximum endpoint IQRs of
59.980 / 74.292 us. The variant is ineligible for retention despite its extraction gains.
Its source, build and complete observations remain preserved. The subsequent binding correction
has a separate source identity and fresh measurements; its results do not overwrite this failure.

## Final-source ordinary comparison

The bound-normal light-view binary is
`46afbe738c6ba347ac50f36528d600737321d68317fef2012534569ced623558`.
Both variants use the same main source path, Rust 1.95, O3, ThinLTO, one codegen unit, System and
unwind. Each complete report retains twenty fresh children per engine/lane after three excluded
warmups. Reference/candidate order reverses in the second paired round. There is no import
priming, instrumentation, clock change or skipped output. The pinned Assimp 6.0.6 controls retain
their separate F64 PLY build. All original analytic and precision checks pass; Cargo, tests,
profilers and other collectors do not overlap collection.

The [final 220 paired observations](2026-11-13-borrowed-attribute-bound-normal-lanes.csv) contain
all absolute medians, IQRs and contemporary Assimp results. Selected values below are microseconds:

| Endpoint | Reference | Final candidate | Candidate IQR | Contemporary Assimp |
| --- | ---: | ---: | ---: | ---: |
| OBJ16384 prepare, memory | 1,161.105 / 1,107.855 | 1,097.667 / 1,077.063 | 41.208 / 39.907 | 497.396 / 486.938 |
| OBJ16384 prepare, file | 1,164.855 / 1,113.438 | 1,100.750 / 1,080.833 | 51.041 / 25.677 | 496.333 / 501.042 |
| GLB32 extract, memory | 11.063 / 11.062 | 9.625 / 10.000 | 0.907 / 1.272 | 5.771 / 5.979 |
| GLB32 extract, file | 11.125 / 10.958 | 9.688 / 9.667 | 1.000 / 0.751 | 6.542 / 6.479 |
| STL1 extract, memory | 4.417 / 3.896 | 3.625 / 3.792 | 1.385 / 1.240 | 0.562 / 0.542 |
| OBJ1 prepare, memory | 48.896 / 48.188 | 50.042 / 49.709 | 12.302 / 15.781 | 4.855 / 5.083 |

The original OBJ regression no longer appears in this comparison, but no path qualifies as a
repeated gain either. For example, final GLB32 file extraction improves nominally by
1.438 / 1.292 us; the second reference IQR is 1.313 us. The second OBJ memory reduction is
30.792 us, below the candidate IQR of 39.907 us. Do not round these into a passing improvement.
This result does not assign the entire first variant's penalty to one source call.

Final candidate counts above 1.2 are 53 / 55; counts above 3 are 17 / 17. The complete CSV is
authoritative for individual ratios. These collections have their own dispersion and cannot be
subtracted from an earlier report's threshold count to invent a speedup or regression.

## Existing application element consumer

The ordinary comparison's dense-copy path does not exercise every public `element()` loop.
The existing full-asset CLI instead constructs the actual indexed application vertex buffers
through selected attribute streams. Its unchanged `buffers_micros` clock includes indexing and
other application extraction. Two independent rounds use BoxTextured and RiggedSimple from the
pinned consumer fixtures, three excluded fresh warmups and twenty fresh children per variant,
with variant order reversed. There are **184 successful children**. Original mesh/primitive/
instance/skin/animation/material/image counts and selected complete static output summaries agree.
Fixture file hashes remain unchanged.

| Buffer endpoint | Reference us | Candidate us | Reference IQR us | Candidate IQR us |
| --- | ---: | ---: | ---: | ---: |
| BoxTextured | 23.0 / 20.5 | 19.5 / 19.5 | 4.5 / 3.0 | 3.0 / 4.5 |
| RiggedSimple | 94.5 / 93.0 | 96.5 / 93.5 | 7.25 / 12.5 | 13.25 / 11.25 |

Neither case has a repeated separated change. This is neither an Assimp comparison nor a
scalar-only cost estimate. Aggregate output summaries do not replace the existing literal
tuple tests. Sparse behavior is covered by actual functional/control tests; no sparse-only
latency claim is added. Ordinary machine text is 4,400,020 bytes versus reference 4,398,176;
this is not a footprint reduction claim.

Five separate whole-child Darwin pipeline/memory observations retain three fresh children per
engine and zero warmups. They include setup, final output and destruction:

| Input | Baozi bytes | Assimp bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 16,187,392 | 26,869,760 | 0.6024 |
| Grid128 | 25,296,896 | 38,043,648 | 0.6649 |
| GLB32 | 5,308,416 | 3,031,040 | 1.7514 |
| PLY F64 neighbors | 4,079,616 | 4,472,832 | 0.9121 |
| STL1024 | 4,358,144 | 2,818,048 | 1.5465 |

These are final-source whole-process observations, not a paired heap-saving claim.

## Verification and retained failures

The six original Core element tests now obtain their views through real authoring, construction,
validation and publication. Pointer expectations refer to the retained Scene pools. Independent
authored float-bit, integer-extreme, sparse-index and default-value assertions supplement those
pointer checks, addressing a valid P3 found during static review. The original review remains
unchanged; a separate correction receipt records the added independent value oracles. No test
function, test-only compatibility view or storage-layout snapshot is added. Scene creation is
outside the existing zero-allocation element-read measurement.

The first strict lint finds eleven redundant slice expressions in the migrated tests. Those
expressions are corrected without dropping assertions. Replacing the normal source adapter
then exposes one stale manual diagnostic caller as a real E0277; that caller is migrated to
the actual bound payload. No old adapter is restored for compatibility. Both red logs remain.

The corrected source first passes all 1,048 Core/Postprocess tests with six existing skips and
strict all-target/all-feature lint. Final frozen-source qualification then completes with all
eleven serial command groups returning zero:

| Scope | Executed result |
| --- | --- |
| Rust 1.95 workspace, all features | 2,871 passed, six existing skips; run `b37e0287-0c13-459a-9b3d-cd49876df9f9` |
| Rust 1.95 workspace, all targets/features, strict Clippy | Pass |
| Workspace doctests, warnings denied | 29 passed |
| Independent assets consumer | 145 passed, one existing skip |
| Independent Scene consumer, four formats and external parser | Nine passed |
| Fuzz library and all fuzz binaries | 16 passed; all binaries compile |
| Rust 1.100 workspace libraries, strict Clippy | Pass |
| Rust 1.100 independent Scene consumer | Nine passed |
| Formatting | Pass |
| Offline archive sources | Ten archives, all 617 packaged Rust members match current bytes |
| Actual archive consumers | Twelve feature executions, external format eight and glTF conformance eight passed; one existing exporter skip |

The 610 ordinary-build inputs and 886 qualification inputs/manifests remain unchanged through
their corresponding measurements and checks. The actual package rehearsal verifies registry
identity and archive source selection before consumer execution. This is local
aarch64-apple-darwin evidence; no publication, other-platform or native-backend claim is added.

Machine-local `borrowed-attribute-view-*` and `borrowed-attribute-bound-normal-*` artifacts under
`target/review/format-depth-execution/` retain both implementations, initial/corrected checks,
source hashes, binaries, linked inspections, complete ordinary reports, application observations
and RSS records. Drafts, the original static review and its value-oracle closure remain under
`.git/baozi-review/format-depth-execution/`. The overall timing goal remains open.
