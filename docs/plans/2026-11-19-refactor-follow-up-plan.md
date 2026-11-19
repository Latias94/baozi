---
title: "Close model correctness and ownership regressions from the refactor follow-up"
type: fix
date: 2026-11-19
parent_plan: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: 42ee80f14e921fe346a7b77ba5597d2824d51d11
---

# Refactor follow-up

The user supplied `docs/reviews/2026-11-19-library-refactor-follow-up.md` as
input. That independent draft stays read-only and excluded from staging. The
earlier independent draft is not part of this intake. Preserve Face normals,
completed geometry backing adoption and the measured source-work simplification.
Correct output, fixed-budget acceptance and ownership determine whether these
refactors are complete; earlier speedups do not excuse regressions.

## Execution

Main owns integration, Import, shared Core output limits, serial Rust1.95
verification, package qualification and measurements. Disjoint source workers
own selected edits/Postprocess, OBJ/MTL, glTF/material thresholds, application
evaluation/device planning, and renderer images. They cannot run toolchains or
collect measurements. Reuse workers for additional disjoint format/numeric
slices after their initial changes are reviewed. All unpublished contracts remain
v1. Delete displaced implementations rather than adding compatibility modes.

| Owner | Required behavior and acceptance |
| --- | --- |
| Core output limits | Every producer obeys `max_lights`, including a safe independent format at zero, exact and one below. glTF keeps early selected-light denial. |
| Core edits/Postprocess | Selection is consumed once and belongs to the receiving operation. Genuine no-ops retain the original generation. Tangents can select the unique normal per primitive, rejecting ambiguity. Unchanged primitives do not allocate two complete edit rows. The 4,095-point/one-triangle scene fits 2,883,584 bytes with correct skip counts. |
| Import acquisition | Accurate and stale Hint inputs fit the budget required by actual bytes. Unique streaming buffers can grow their one allocation fallibly; cache replacement retains its separate atomic protocol. No speculative hint allocation or EOF compaction is required. Growing streams and exact truncation remain correct. |
| OBJ/MTL | Effective material identity determines geometry runs and first actual bindings. Empty material changes preserve smoothing. Real material runs remain distinct. Opacity maps affect alpha mode. Library lookup uses listed order with correct within-library redefinition and provenance. |
| glTF/materials | Preserve finite nonnegative alpha cutoffs above one. Accept extra inverse binds while rejecting too few. Preserve supported signed camera magnifications and distinguish projection capability failures from schema-invalid input. |
| Application/device | Effective skin is per draw. Rigid primitives keep the placement transform. Draw lookup scales with actual draws, preserving order/ordinals and empty meshes. Blend skin matrices before points; preserve cubic quaternion residuals near cancellation. |
| Renderer images | A base-level-only view preserves minification and magnification filter choice. Assert both texel outcomes on available backends; distinguish descriptor evidence from executed Vulkan readback. |
| STL/PLY | Detection handles an incomplete CRLF probe line. PLY header dispatch accepts token whitespace without consuming binary payload whitespace. |
| Space conversion | Qualify rounded destination F32 geometry before publication; a conversion cannot silently reverse a triangle while retaining its winding and normals. |
| Import resources | Reused negative acquisition does not consume a second graph-node slot. Resource registration uses real acquisition identity and bounded label work. Native opaque-open work must not hide parser work or reject a supported 23-texture workload by default. |
| Authoring lifetime | A completed parser buffer remains session-bound until moved directly into its geometry attribute. There is no public unbranded storage escape. |
| Remaining diagnostics | Tangent errors identify source corners after lowering. Comparison eligibility examines every selected present field's scalar width. Sparse bounds avoid repeatedly transforming one default without weakening declared work/control behavior. |

Use actual source and Assimp responsibility placement to resolve design choices.
Do not add a generic proof, validation or script framework. Add regressions at
the owning public interface where feasible and exercise the real budget/error
contracts. Main reviews worker diffs, runs focused checks, then the integrated
workspace, docs, strict lint and relevant independent consumers. Build and
measurement cannot overlap. New source hashes and binaries get new receipt
prefixes; the previous source-work32+ASCII paired results remain historical.

## Intake state

The supplied report has been read in full. Its measured examples are evidence
from the independent reviewer until reproduced by this execution. The previous
2995-test run and the source-work timing candidate predate these fixes. No new
post-fix performance or package claim exists at intake. The original full110/RSS
and product completion goals remain active.

A bounded Import review finds two additional defects in the first optional-hint
implementation: exhausting headroom prevents compacting a stale allocation, and
an optional allocator failure aborts an otherwise complete snapshot. Both paths
are removed. The chosen responsibility cut is unique consuming stream growth:
admit the new capacity on its existing reservation, use safe fallible Vec growth,
qualify/reconcile capacity and discard that owner on failure. An acquisition
cannot retry already-consumed input as a reusable cache mutation. Allocator
internal realloc behavior remains outside owned-capacity accounting and is not
a process RSS bound. Actual cache/table replacement keeps its original two-owner
admission and rollback requirements. No unsafe code, dependency or new ledger
headroom interface is added.

## Integration checkpoint

Workspace 3,045/six skips, Assets 156/one skip, Renderer CPU/default 40/26
explicit-adapter skips, Native 39 and Scene ten pass on the integrated repair
source. A subsequent packed-accessor correction passes Core/glTF 1,343/four skips
and Assets 156/one skip. The 4,096-draw case succeeds at 2,883,584 bytes with a
1,409,724-byte maximum operation peak. Many-mesh evaluation work is 17N/24N for
PositionOnly/FrozenWeight. The [repair report](../reviews/2026-11-19-refactor-follow-up-repairs.md)
records failures and scopes. Strict checks, docs, fuzz, package and final-source
timing/RSS remain separate required observations.

The serial final3 quality run now passes all 13 steps against unchanged hashes
for 1,079 inputs: workspace and three consumer strict Clippy checks, 32 workspace
doctests, 16 fuzz-library tests, all fuzz bins, formatting, and the Core/glTF and
Assets suites above. Package, GPU and final runtime/RSS observations remain open.

The user's follow-up requests official Validator/Assimp checks of glTF
overrestriction. Published glTF 2.0.1 and the Validator admit packed short tuples
whose complete element is four-byte aligned. Correct the component-width guard
rather than require a redundant source stride. Compare identical inputs against
pinned Assimp 6.0.6, retain invalid controls, and distinguish unsupported canonical
projections from invalid source. This does not authorize silent narrowing,
dropping selected data or new production dependencies.

## Validator and Assimp differential follow-up

Run the same minimal declarations through the official npm Validator
`2.0.0-dev.3.10`, pinned Assimp `a79ff6b` with no postprocess flags, and the
public Baozi importer. Preserve explicit invalid controls. Include unchanged
SimpleSkin and RiggedSimple with their real external resources; their Validator
results alone do not qualify Baozi acceptance or effective transforms.

The next bounded corrections have distinct owners:

- A texture declaration may omit `source`. Preserve that absence in the private
  schema. Omitted textures must not stop a selected scene; a selected texture
  without a supported image provider reports `UnsupportedFeature`. Present
  invalid image indices remain document errors before dependency IO.
- Camera declaration numbers retain F64 until the source-domain checks run.
  A valid source whose planes or positive values collapse after F32 narrowing
  reports a projection capability limitation, not an invalid document. No
  clamping or fabricated plane separation is allowed.
- Animation channel source indices belong to each source clip. Core checks
  increasing order within each clip while retaining global table ranges and
  metadata ownership. The glTF adapter supplies the original local ordinal,
  including gaps after omitted channels. A public two-clip regression must
  distinguish repeated source ordinals from distinct canonical owners/origins.
- FLOAT base directions use the pinned Validator's Vec3 length tolerance `0.00674`,
  replacing Baozi's separate squared-length envelope `1e-4`. Keep finite samples,
  exact tangent handedness, raw component bits, sparse replacement and the
  existing work/cancellation boundaries. This is a glTF adapter policy; Core's
  authored quaternion and effective-rotation contract is a separate change.

The retained SimpleSkin quaternion-policy rejection is an explicit compatibility
gap to measure and report alongside the successful cases. Changing its authored
versus effective rotation contract requires coherent Core and consumer behavior;
an importer-only tolerance exception is not a complete repair.

The [executed differential report](../reviews/2026-11-19-gltf-validator-assimp-differential.md)
now records 31 identical inputs, including eight unchanged official samples.
Of the 26 zero-error inputs, Baozi acceptance rises from 19 to 22; all five
invalid controls remain rejected. Two additional invalid-document failures
become explicit capability failures. Core/glTF 1,346/four skips, Assets 156/one
skip, both strict Clippy checks and the excluded glTF consumer eight/one skip
pass on the final 1,079-input freeze. The four remaining zero-error rejections
are explicit camera/image capabilities and the separate authored/effective
quaternion contract; the parent performance/product goal remains active.
