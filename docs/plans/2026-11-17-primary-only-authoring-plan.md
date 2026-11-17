---
title: Reuse host primary-resource completion in STL
type: refactor
date: 2026-11-17
parent: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: 9f5afef5
status: complete
---

# Keep resource policy in the actual parse host

STL's single- and multiple-mesh authoring paths still construct a primary
resource label, select fallback policy and rebuild a static FormatId. The
actual parse host already owns the selected registered identity and primary
bytes, and its existing completion path supplies resources for source-only
or image-backed authoring. Reuse that path rather than introducing another
registry, source-coverage table, builder protocol or format-specific service.

Expose the selected FormatId as a locally owned value copied from the
registered entry. This permits synchronous mutable submission while the
producer's fine source declarations borrow that value. Do not parse its
string again or expose the registry.

Within the existing automatic-completion predicate, use fixed one-row
resource/snapshot descriptors when there are no acquired dependencies.
Construct and meter the primary identity through the same existing policy.
Keep it alive through checked publication. The acquired-resource path retains
its current ordering, snapshot identity, vector owners and budget behavior.
Explicit profile tables and empty profiles keep their current paths.

Migrate both STL routes to `StaticSceneBuilder` and actual host completion.
Delete their explicit primary-resource arrays, static FormatId reconstruction,
format-specific fallback constant/helper and unrelated empty-domain assembly.
Preserve resource zero, original Mesh source ordinals, LogicalMesh/Primitive
origins, facet domains/precision, material semantics and owned output lifetime.
Do not synthesize a Document source or unrelated owner origins.

STL adopts the host's existing suitable-label, reserved-prefix and generated
ordinal policy. Real allocation or admission failures are terminal; they do
not retry a fallback label. Explicit callers may continue to author their
own SessionFallback rows. All Baozi-owned contracts remain v1.

This contains one shared host allocation improvement and one format migration.
OBJ already registers actual resources; PLY needs no new profile row; glTF's
resource/source projection and URI policy require a separate complete design.
Do not change those formats in this slice.

Verify source-only automatic completion, existing primary-image and acquired
resource cases, STL single/multi/binary source identity, ordinary/rejected/
reserved labels, exact live-byte admission, cancellation and typed failure
ownership. Use focused Import/STL nextest and strict checks, public asset and
independent format consumers, and formatting. Then run two reversed original
32-memory-path ordinary comparisons with unchanged oracles and Assimp 6.0.6.
Report absolute values and regressions; do not claim a principal latency fix
from source simplification or fewer temporary tables alone.

The parent goal and final current-source full 110-path/RSS/archive acceptance
remain open. The retired inline-state and cold-helper trials stay retired.

The [completed implementation report](../reviews/2026-11-17-primary-only-authoring.md)
records both migrated STL routes, deletion of the local resource/format policy,
the shared fixed-row host path and the observable label/admission changes.
Import/STL565, strict affected checks, OBJ197,18docs, Assets145/one skip,
Scene10 including the independent format, fuzz16/bins and formatting pass.
Two reversed original32-memory comparisons pass every oracle and establish
zero stable gains or regressions. This closes the responsibility cut, not the
remaining ordinary performance differences or the parent goal.
