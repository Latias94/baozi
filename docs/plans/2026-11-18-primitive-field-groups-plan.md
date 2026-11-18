---
title: Keep unchanged primitive field groups in the Scene
type: refactor
date: 2026-11-18
artifact_contract: ce-unified-plan/v1
parent: 2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: 5fc77be9
---

# Keep unchanged primitive field groups in the Scene

Replace whole-primitive edit reconstruction with reversible field-group changes.
Names, topology and secondary descriptor blocks have no independently owned
public reader or explicit source-alias contract. Their shared owners exist to
copy unchanged groups into a replacement row. Actual numeric payload references
remain shared and keep their source/shape rules.

The current native observation does not price this as the principal small-call
repair. This is an ownership simplification with an ordinary regression gate,
under parent R8/R9/R11. The parent timing goal remains unchanged.

## Concrete design

- Retain one fallible unique physical owner for each present names/topology/
  secondary block, with the same pending output reservation and header admission.
  Use the existing safe `triomphe::UniqueArc`. No mutable public storage API or
  new accounting backend is introduced.
- Replace each staged complete primitive with its changed primary descriptors,
  optional primary names replacement, changed secondary descriptors and optional
  topology replacement. Untouched groups remain in their original row.
- Primary/secondary descriptor changes still own new checked vectors. Their
  unchanged numeric fields can share the existing payload owner. Do not introduce
  an inline Owned/Shared numeric enum, descriptor permutation, placeholder field,
  dynamic Arc-count test or fine-grained undo log.
- One primitive's fixed field-group exchanges run in one admitted action.
  Nothing can call user code, allocate, fail or destroy an owner between the
  first exchange and recording the row prefix. The same delta becomes its inverse.
- Single, sparse Batch and dense Bulk all apply through the existing
  `PendingGeometryEdit` guard before terminal completion. Their final commit only
  installs cached primitive statistics and fixed nongeometry domain owners.
  All failure paths restore the original complete row groups and generation.

## Implementation sequence

1. Add the unique final-field factory and its real allocation/destruction tests.
   Change fresh names/topology/secondary construction to that unique ownership.
2. Add field-group deltas and cached-statistic calculation. Migrate Selected and
   Space writers together, preserving local order, text compaction, projections,
   generated fields and exact source provenance.
3. Unify all three publication forms and migrate actual fixtures to the same
   apply-before-finish ordering. Remove whole-row/table replacement edit paths
   and shared nonnumeric owner consumers.
4. Verify changed physical capacities, semantic/detail/control boundaries,
   backing restoration and independent numeric aliases. Run complete workspace,
   consumers, doctests, strict lint and formatting after integration.
5. Compare the accepted ordinary `eb38af8b` program against the final candidate
   in two reversed original 32-memory-path rounds, with every analytic/precision
   oracle. Investigate any repeated regression; do not claim a speedup without
   separation beyond both IQRs and one microsecond in both rounds.
6. Review and commit the complete cut. If retained, qualify its exact current
   source with original full110/RSS/archive checks. Parent U9 stays open while
   any required timing path remains unfinished.

## Required behavior

Preserve original operation/source binding, real capacity before allocation,
semantic-byte and actual work limits, bounded control, final generation
admission, original detailed failures and existing terminal precedence.
Candidate failure/drop leaves the Scene untouched. Failure during apply,
terminal cancellation, generation denial/unwind or later settlement restores
the original numeric and descriptor backing, names, secondary and topology.
Node/space/Profile changes remain staged until acceptance. New values are
destroyed before pending attribution refunds.

Unchanged groups keep their actual backing on success. Replaced descriptor
vectors may change backing; all original backing must return on failure.
Explicit numeric alias groups survive replacement of one descriptor without
rereading the source or retaining an ancestor directory. Exact source widths,
sparse defaults/presence, custom keys, original field origins, Profile remaps,
normal/tangent dependencies and selected/unselected order remain unchanged.

Assimp's field-owned arrays and direct replacement are the ownership precedent.
Its failure behavior is not used to weaken Baozi's existing original-Scene
recovery. No new production format or pre-release compatibility path is added.

## Current outcome

Implementation steps 1–3 and the integrated behavior checks in step 4 are
complete. Workspace nextest passes 2,942 tests with six existing skips; all 29
doctests, strict workspace Clippy, Assets145/one existing skip, Scene10,
fuzz16/all binaries, fmt and diff checks pass on the frozen source.

Step 5 completes both reversed original 32-memory-path rounds with every model
and precision check. The existing screen finds zero repeated gains and zero
repeated regressions; retain the ownership simplification without a performance
claim. The [implementation report](../reviews/2026-11-18-primitive-field-groups.md)
records absolute values, IQR limits, deletion and review scope.

Step 6 is complete in implementation commit `28430a9a`. Its exact `d6386fae`
executable and committed source pass current package rehearsal, ten archives
with 613 exact Rust members and ten READMEs, twelve executed configurations,
independent-format eight and glTF eight/one existing ignore. Both complete
original110 rounds pass all model/precision checks; 58/59 paths are faster and
66/66 are within 1.2x. The same three small-input paths remain above 3x.
All five prescribed whole-child RSS ratios pass. No principal small-call
latency repair is claimed. This plan's complete ownership cut is qualified;
the parent goal remains active.
