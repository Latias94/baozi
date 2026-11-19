---
title: "Move completed dense fields through exclusive geometry authoring"
type: refactor
date: 2026-11-19
execution: code
parent_plan: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: efc15e0d93b91d46f071d7a1981504ae7f4efb7d
---

# Ownership at the actual geometry handoff

STL ASCII finishes Position and Face Normal Vec backing, and OBJ finishes a
compact Position Vec. They currently lend those completed values to Core, which
allocates another numerical backing and copies the initialized values. Binary
STL, glTF and the independent format use real borrowed decoders instead; keep
those actual routes. This change addresses a common owned-field Interface and
two concrete producers. It does not explain binary STL1 Import or OBJ1 Prepare
latency, and has no ordinary performance prediction.

Use existing `RetainedStorage` by value in the actual attribute row. Support the
two real new input shapes, F32 scalars and F32 triples; borrowed F64, integer,
sparse, projected and source-E forms keep their actual behavior. The owned row
stores `Option<RetainedStorage<Vec<...>>>`; final retention takes that original
owner exactly once. This explicit depleted state is preferable to a separate
borrowed `Cell` carrier and cached shape. A depleted direct definition rejects
with its actual attribute coordinate. Explicit shared references obtain the
already-built payload from the existing completion prefix and lanes/declaration
facts from the preserved row. No second shape directory or new sharing protocol
is needed.

Geometry receives an exclusive mutable attribute slice. Geometry and Scene
batches and `StaticSceneBuilder` lose Copy/Clone; inspection borrows them. Keep
the other six domains' borrowed representations. Separate the common-domain
and geometry lifetimes so local resource/profile completion can shorten its own
borrow without coercing an invariant mutable attribute slice. Core borrows the
request for existing admission, then moves geometry between the existing common
head and tail. Preserve primitive/material, instance and animation slices needed
for real final relation-error coordinates. Do not add a general iterator family,
drain framework, all-domain owner or compatibility entry.

This is an exclusive consuming field loan. Submitted rows remain owned by the
caller; never-reached fields remain there on error, while consumed fields remain
consumed. Ending the loan does not destroy unvisited fields. Actual producers
drop their remaining scratch before terminal completion. Ordinary slice-only
callers construct a fresh exclusive request for reuse. Do not promise whole-
request rollback or automatic linear consumption of every parser allocation.

The final owned writer checks actual cardinality, schema, source/domain/origin
and finite values at original F32 width, in the existing bounded scalar cadence
with precise scalar coordinates. Only the real new shared header is admitted;
the original Vec and original capacity move into the output root under the
existing guard. Safe triple flattening follows adoption. Original capacity
slack is charged honestly, even where a fresh tightly sized copy would fit a
smaller destination limit. No narrowing, authored-normal normalization, trusted
flag or numerical bypass is introduced. Mixed owned and borrowed sources retain
the original typed E without new Debug/Send/Sync/'static bounds.

The common ledger merge already handles ordinary as well as retained sources.
Bind the authentic ordinary parser token; do not first promote it just to undo
that classification during adoption. Replace the wrapper's retained-only
predicate with its actual scratch-position/owner/capacity requirements. Preserve
all existing merge arithmetic, destination admission, closed actions, first
trusted cause and payload-before-attribution cleanup. Direct completion already
refuses unconsumed ordinary storage. Preserve that check.

True zero-capacity buffers need no fabricated reservation. Provide only a
concrete empty Vec storage constructor if required by the shared handoff, and
accept an unattributed empty Vec only when it owns no physical capacity bytes.
An attributed zero-byte source still undergoes original owner checks. Nonempty
capacity without attribution remains an error. Empty length with real capacity
must adopt and charge that actual capacity. Do not expose a generic unchecked
`RetainedStorage` constructor or mutable Vec extraction.

Import checks its existing session, terminal/reentry, actual scratch dimension and exact
capacity/token before consuming the original MeteredVec. Keep this a narrow
bridge for the two real numeric shapes. Relax `MeteredVec::as_mut_slice`'s Copy
bound where required: the slice cannot grow the outer allocation, and existing
pop/swap/owned traversal already move non-Copy elements. Preserve the outer
backing/token pair; introduce no new growth/mapping service.

STL single/multiple ASCII solids and both OBJ Position materialization paths
move their actual completed owners into rows. Restructure the actual producer
borrows rather than add interior mutability or copy the values again. Reuse the
existing final descriptor directory; do not add an owner catalog. Keep OBJ
Corner expansion, groups, color presence, smoothing, source ordering, sidecars
and metadata. Adapt glTF/PLY, facade, public consumers and the independent format
to exclusive rows without changing their source-reading/numerical semantics.

Pinned reference: Assimp 6.0.6 `a79ff6bbce54d3e01186a918dc6374ed55317426`.
Its ASCII STL copies temporary vectors into aiMesh; binary STL writes final
arrays. OBJ projects source declarations into final arrays. Keep real format
projection in adapters and model ownership in Core, while using compatible Rust
Vec movement where available. No C++ raw-array copy is a compatibility duty.

Main owns Operation physical adoption/empty storage, integration, documentation,
serial toolchains and measurements. Disjoint source-only workers may own Core,
Import/caller migration, and STL/OBJ producers. Workers do not run toolchains,
benchmarks, GUI, other models or nested agents. Preserve the user's independent
review draft. Close every agent before timing; reuse root target serially.

Exercise existing semantic/precision/source-error/explicit-sharing/control and
publication suites, with focused actual pointer/capacity, ordinary-source merge,
destination-denial, empty/depleted, later source-E and failure-cleanup cases.
Run the necessary complete workspace/docs/strict and real consumers after
integration. Compare both actual owned producer workflows' physical storage;
keep the existing reversed original32 timing and all model/precision oracles.
Retained source needs final actual packages, two original110 rounds and five RSS
cases. Report all absolute values and neutral outcomes. Existing goal remains
active; this is not a small-call latency claim or an additional format/version.

## Checkpoint

The complete Core, Import, four-format and independent-consumer migration is
integrated. Attribute rows own original scalar/triple backing; ordinary/retained
scratch transfers through the same merge without early classification. The
physical boundary passes 21 tests. STL/OBJ pointer tests and existing source-E,
sharing, precision and control assertions are included in the workspace runs below.
All implementation workers are closed and their exact patches/hashes preserved;
their three verified isolated worktrees are removed.

The first real compiler run found stale type exports, old tests replaying moved
requests, and outer descriptor borrows still coupled to inner source lifetimes.
Those are corrected: the geometry row lifetime also covers outer table slices,
while the source lifetime covers inner values/names. Scene forwards common,
geometry-row and source lifetimes. Tests construct a fresh exclusive request per
attempt. All-feature workspace libraries pass. Remaining Postprocess test
fixtures now use exclusive attributes as well; the first two nextest attempts
stopped during compilation and are not runtime acceptance.

The first executed workspace run passes 2,986 of 2,989 tests, with six existing
skips. Actual STL single/multiple-solid pointer tests and Core owned-field tests
pass. The three failures expose one actual OBJ producer ordering defect when
Color-presence Custom and SmoothingGroup coexist, and two new Import success
fixtures that omitted primary-resource binding. The OBJ construction order is
corrected directly and its combined regression passes the targeted run. Both
Import fixtures are corrected through existing real primary binding; production
sealing is unchanged. The full current-source workspace rerun passes all 2,989
tests across 168 binaries, with six existing skips, run
`6ac3b0f7-d921-47f4-9381-36183a9ad2b3`.
A bounded six-file source review finds no actionable issue, with unchanged
reviewed blobs; it does not claim runtime acceptance. Every agent is closed.
The completed measurements and exact source qualification below supersede this
implementation checkpoint. All contracts remain unpublished v1.

Thirty doctests, strict all-target/all-feature workspace Clippy, Assets 146/one
skip and strict Assets Clippy pass on that same source. Before measurements,
remove a newly introduced nominal-class restriction: BackendDecode and
FormatNormalization use the same actual ScratchBytes row and own real Vec
backing. Binding now checks that dimension, preserving distinct decoded-text
and line-index budgets. The existing successful pointer/capacity case covers
both actual scratch classes; the rejection uses genuinely separate decoded-text
storage. This two-file Import correction has a separate final freeze and
affected Import/strict checks; it is not relabeled as another full workspace run.

The final correction passes 503 Import tests and strict Import Clippy. Scene ten,
fuzz sixteen/all bins and consumer formatting pass. Both reversed original32
controls and the two separately declared ASCII Import cases pass all model and
precision checks, with zero stable gains/regressions. Actual ASCII Import peaks
fall 262,749 to 219,544 and 4,133,470 to 3,475,865 bytes; Grid128 stays at
19,401,542. Retain this common ownership cut with real storage benefit and a
neutral elapsed result. No raw-copy count is relabeled as a timing gain.

Final packages pass ten archives with 615 exact Rust members/ten READMEs, twelve
feature configurations and both external suites. The final executable passes
both complete110 model/precision rounds, with 44/44 paths above 1.2x and 12/10
above 3x, ten repeating. All five whole-child RSS ratios remain below 3x.
The [final report](../reviews/2026-11-19-owned-dense-geometry-authoring.md)
records absolute values and every limit. This implementation unit is complete;
the original timing goal and U9 remain active.
