# Selected edits retain only the owners they change

Selected geometry updates no longer copy unrelated primitive owners. At 8,192
primitives with only the final two selected, the public preparation call falls
from 152.2710 to 40.1040 us in round one and 156.1040 to 39.9790 us in round two.
Both differences exceed both source IQRs. Reconstruction work falls from 8,200
to 14 actions and operation peak storage from 67,872 to 2,368 bytes. This fixes
a measured shared representation cost; it does not repair the remaining
one-primitive OBJ Prepare or STL Import first-call gap.

## Representation and failure ownership

The [plan](../plans/2026-11-16-sparse-selected-publication-plan.md) follows the
earlier [public scaling observation](2026-11-16-selected-batch-scaling.md).
Current `PrimitiveTable` already owns its directory uniquely. Retain only
actual changed owners and destination rows for a strict subset. The same
admitted row records hold displaced original owners after bounded swaps under
the original executor, while the transaction exclusively borrows the Scene.
A private guard restores the applied prefix on error, cancellation, final
rejection or unwind. Restoration allocates nothing, invokes no callback and
cannot itself require fresh budget.

The intact pending root keeps physical attribution attached throughout these
swaps. Rejection first restores original owners, then destroys candidate
payloads before its root attribution. Cached statistics, metadata and generation
remain original until acceptance. Terminal progress/control disposal,
generation admission and accounting completion still precede accepted output.
Acceptance installs final statistics and the fixed remaining domain owners,
advances generation, then destroys displaced owners. No input-sized mutation
loop moves behind the final control gate.

Assimp's independent mesh owners and direct updates provide the representation
precedent. Its postprocess exception handler deletes the Scene; Baozi retains
the original Scene on returned failure, so that destructive exception policy
cannot replace the restoration guard. No generic undo framework, overlay
lookup tree, new executor, mirrored ledger, dependency or unsafe code is added.

Three real cases use the existing storage:

- Zero changes retain nothing; one changed primitive uses the existing inline
  replacement. Planning retains the first changed selection index, deleting
  the later uncontrolled request rescan.
- A strict changed subset uses indexed changed-owner records and reversible
  preterminal swaps. Unrelated owners and the original directory stay in place.
- Complete changed coverage builds its actual final owner table with the
  existing builder, then performs the existing constant owner replacement.
  It needs no sparse destination indices or reversible row loop. Whole-space
  edits retain their real final-table route too.

Work contract v37 counts actual sparse selection inspection, changed-record
pushes and one swap action per changed row; deleted sibling copies have no
dummy charge. Complete coverage retains its actual final-table pushes. The
hidden completion type now carries dimension D and the original detailed
apply-time runtime cause beside terminal/resource facts. Postprocess preserves
that detail and any later supplemental control rejection. In particular raw
Ledger values remain invocation-local; public totals can also include earlier
read-only discovery and must not rewrite the original cause's numeric domain.

## Paired public operation

Build reference and candidate from the same absolute isolated source path and
shared root target, using Rust 1.95.0 O3/ThinLTO/CGU1/System/unwind. Reference
runtime is c5d79448; all source input hashes and executable identities are
retained. Restore only the isolated overlay after building, verify its original
1,011 inputs and all 939 candidate qualification inputs, then end all agents,
toolchains and recorders before serial collection. Production candidate source
stays unchanged around measurements.

The existing public caller imports independent OBJ objects, then times the
same `prepare_triangles` call, scalar/report identity checks and report
destruction. Import and the complete value oracle are outside that clock.
Keep those original oracles and permit the same caller to exercise complete
selection in addition to one/two selections. Run 32/128/512 one/two/all cases
plus 8,192 one/two cases. Each of the two rounds retains twenty fresh children
per source after three excluded warmups. Alternate sources within samples and
reverse case order in round two. All **1,012 children** pass the original
position/topology/normal, target, generation and unaffected-prefix assertions.
This is a source comparison, not an Assimp ratio or the original 110-path clock.

The [22-row export](2026-11-16-sparse-selected-publication-batch.csv) includes
absolute medians, IQRs, work and bytes. Selected medians follow, microseconds:

| Scene primitives / selected | Reference R1 / R2 | Candidate R1 / R2 | Reference / candidate reconstruction work | Reference / candidate peak bytes |
| --- | ---: | ---: | ---: | ---: |
| 32 / 2 | 27.9995 / 26.6250 | 22.3755 / 22.1665 | 40 / 14 | 2,592 / 2,368 |
| 128 / 2 | 30.0210 / 28.5625 | 23.7290 / 24.7920 | 136 / 14 | 3,360 / 2,368 |
| 512 / 2 | 39.2290 / 38.2295 | 29.6665 / 35.6250 | 520 / 14 | 6,432 / 2,368 |
| 8,192 / 2 | 152.2710 / 156.1040 | 40.1040 / 39.9790 | 8,200 / 14 | 67,872 / 2,368 |
| 8,192 / 1 | 41.4375 / 40.3330 | 36.9375 / 36.8540 | 4 / 4 | 1,168 / 1,168 |
| 512 / 512 | 355.1040 / 350.0415 | 347.7295 / 346.0000 | 2,560 / 2,560 | 602,112 / 602,112 |

The predeclared screen requires repeat direction, at least one microsecond and
a difference beyond both source IQRs in each round. Two identities qualify as
gains: 8,192/1 and 8,192/2; none qualify as regressions. For 8,192/2, reference
IQRs are 6.92725/8.00975 us and candidate IQRs 2.16625/3.39575 us. Its latency
reduction is 73.66%/74.39% and peak reduction 96.51%. Full changed coverage has
exactly the reference's measured actions, reconstruction work and peak storage
at every measured size. Small nominal changes and full-coverage timing do not
establish equivalence or separately identify costs. The one-selected gain is
observed for the combined source change; it is not independently attributed to
the saved planning index or sparse swaps, which that case does not execute.

The first uniform multi-change candidate passes all 828 of its public scaling
children and broader checks, but unnecessarily adds 2N actions/8N bytes for
complete changed coverage. It has zero qualifying latency gains/regressions
at 32/128/512. The final representation reuses the existing complete table for
that case. Preserve the first source, executable, observations and refinement
decision separately; do not relabel that first candidate as the final one.

## Original path comparison and validation

The final ordinary executable is SHA-256
`defaeee1522a2d946cd1a1f9649fa12a3dff21183f909392152513abf578ce7b`
(5,544,544 bytes); the unchanged same-path control is `1602a409...`.
Two reversed original 32-memory-path comparisons use twenty fresh children
after three excluded warmups, the original fields, normal policy, endpoint
clocks, billion-unit allowance and Assimp 6.0.6 F32/F64 controls. All model and
precision oracles pass. The [64-row export](2026-11-16-sparse-selected-publication-ordinary.csv)
contains every median/IQR and same-collection Assimp value. There are zero
qualifying gains/regressions; this is not an equivalence claim. The sparse
scaling result must not be transferred to tiny one-change or import endpoints.

Final refined source passes workspace **2,904/six skips**, strict workspace
all-target/all-feature Clippy, Assets 145/one skip, Scene ten including the
independent format, fuzz library sixteen and fmt. Twenty-nine doctests and all
fuzz binary checks pass before the final internal dense-coverage refinement;
its focused/full source checks and consumers cover the changed algorithm.

Actual red/green history is retained: new test temporary-borrow and namespace
compile corrections, missing D annotations in old private helpers, one fixture
policy-shape mismatch, invocation-local versus combined-prefix assertion, one
missed fuzz v36 literal, and the dense cancellation assertion still subtracting
sparse swaps. Each is corrected at its actual owning test/helper. No production
validation is weakened to make those tests pass.

Six new guard regressions exercise nonadjacent rows, partial swap work denial,
terminal observer cancellation, generation rejection/unwind, foreign origin
and final scratch rejection. They check original owner addresses, field bits,
cached statistics, metadata owner and generation, plus successful detached
evidence and unchanged siblings. A real public preparation regression rejects
the second sparse swap, keeps exact Ledger detail and completed prefix, then
retains late observer cancellation as supplemental evidence. The bounded guard
review reports zero confirmed defects; the separate dense refinement review's
one confirmed stale private assertion is fixed and actually passes afterward.

[Complete 110-path/RSS and actual package qualification](2026-11-16-sparse-selected-qualification.md)
are recorded separately for committed runtime `89ff7ea9`. The parent goal remains active; no performance acceptance
threshold or product capability is weakened. Local
`sparse-selected-publication-dense-20261116-*` retains final input freezes,
same-path builds, restoration, all children, paired summaries and decisions.
The earlier `sparse-selected-publication-20261116-*` prefix retains the first
iteration rather than being overwritten. No push, PR or package upload occurs.
