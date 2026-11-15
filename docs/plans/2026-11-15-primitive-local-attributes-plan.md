---
title: "Own attribute descriptions at the primitive being edited"
type: refactor
date: 2026-11-15
execution: code
parent_plan: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
runtime_baseline: d7f2322bb3068fb12216e2d65f83b152e191a1b7
assimp_reference: a79ff6bbce54d3e01186a918dc6374ed55317426
---

# Own attribute descriptions at the primitive being edited

## Problem and authority

The [complete public-call reproduction](../reviews/2026-11-15-single-target-geometry-scale.md)
changes one three-vertex Normal field while unrelated primitive count grows from one to 8,192.
Actual successful work grows from 40 to 81,950 actions and invocation-owned peak from 1,412
to 3,605,452 B. Editing the final primitive has the same cost. Existing flat fields ownership
reconstructs unrelated descriptions independently of metadata suffix renumbering.

This is shared Core/authoring/edit interface work under parent R7–R11, with actual Normal,
Tangent and triangulation callers. OBJ supplies a convenient controlled source; its parser
does not own the defect. The user already authorizes pre-release breaking changes, deletion,
and deciding which ownership/accounting duties are necessary. No new permission, format,
external publication or success criterion is introduced.

The original two-round 14-case/110-path and five-case RSS goal remains unchanged and unachieved.
This refactor must not claim that its larger-scene diagnosis solves the separate small cold-call
gap. It must produce a simpler useful interface and measured current-source results.

## Ownership and interface decision

- Actual primitive attribute descriptions belong to that primitive. Keep borrowed numerical,
  topology and source facts and their actual storage lifetimes; delete the global attribute
  description vector as the mutable runtime owner. Do not add a global ordinal mirror.
- Use actual immutable attribute-owner sharing where transactional staging needs it. A staged
  bulk operation may share unchanged primitive owners; a direct one-target operation prepares
  and replaces that target's owner. Do not rebuild a complete primitive directory for one target.
  Measure the added owner/header cost in import and bulk preparation rather than assuming it free.
- Runtime attribute addresses identify the primitive and its local field, qualified by the
  existing Scene generation. Canonical stored coordinates are generation-free. Rebinding
  generation must not traverse every stored metadata owner.
- Replace the global-attribute variants in authoring/profile descriptors and the generated-field
  report methods explicitly. An authoring coordinate can name the input primitive and its local
  field without needing a published PrimitiveId. Keep real input ranges as producer input;
  normalize them once, without another persistent global-index directory.
- Preserve metadata key ordering and exact values, typed destination membership rejection,
  source-inventory identity, generated-field source absence, metadata removal with deleted
  fields, detached evidence and Corner/Face correspondence. Revise the public snapshot schema
  explicitly where its old global-ordinal encoding changes.
- Single-target publication swaps a fixed prepared owner only after all fallible work and the
  final existing gate. Bulk publication uses an actually prepared bulk owner. All size-dependent
  rewriting remains admitted/cancellable before that gate. Do not publish through an unbounded
  fallible or control-polling commit loop.

The current Scene already has unique domain headers and one direct transaction. Keep those
owners and final generation mechanism. This is not another immutable-source fork, account,
slot graph, proof cache, tombstone arena, persistent tree or fallback publication protocol.
If nested ownership needs mutable access to a uniquely owned host payload, expose only the
necessary host operation and document its capacity/lifetime obligations; do not invent a
general mutation-capability framework or weaken arbitrary extension ownership.

## Execution slices

1. **Map current coordinates and replacement slots.** Read the four actual owners identified
   by the diagnostic: GeometryFields/StoredPrimitive, profile metadata, direct attribute source
   facts and selection evidence. Fix the concrete local address and single/bulk publication
   types before parallel edits. Inspect the unique host-storage mutation needed for one fixed
   child-owner swap; establish that parent backing/capacity is unchanged.
2. **Replace actual storage and writers.** Fresh authoring writes each primitive's owned
   descriptions with actual capacity admission. Selected edits write only changed attribute
   owners. Whole-geometry/Space operations traverse their real affected domains and use the
   same checked writers. Remove flat-range destination remapping rather than layering a
   second runtime representation over it.
3. **Migrate actual interfaces and consumers.** Change profile owner coordinates, attribute
   metadata/source readers, Normal/Tangent/preparation reports, semantic snapshot schema,
   built-in authoring callers, the independent format and fuzz/consumer expectations.
   No deprecated global-index accessor, fabricated compatibility count or old-number projection.
4. **Close real behavior.** Keep current semantic/precision/source rejection tests, original
   Scene/generation and numerical-allocation preservation on every failure, exact control/ledger
   first-cause rules, real Validate/DraftBuilt, actual capacity and detached-result lifetime.
   Add public single-target first/final regressions with unrelated primitives, asserting actual
   affected owners and truthful work. Replace tests of superseded layout facts.
5. **Measure, simplify and qualify.** Re-run the same seven scaling workloads for both engines,
   then two reversed ordinary comparisons including original import, selected/unchanged
   preparation, extraction and Pipeline. Report raw values, dispersion and owner-memory tradeoffs.
   Resolve material regressions before final integration. Complete workspace nextest, docs,
   strict lint/fmt, real consumers, ten actual archives, independent formats and the unchanged
   final 110/RSS gates on the retained source. Delete superseded code and commit precise units.

Only the parent runs Cargo, builds or collection, serially. Source workers have disjoint write
sets, no nested agents and no execution. Freeze interfaces before dispatching them; no worker
creates an independent compatibility bridge.

## Evidence and limits

The original reproduction covers 42 children / 336 complete operations, with all full-Scene
value, allocation identity and Baozi generation/report checks passing. Implementation slices
1–4 are now complete. The address contract is committed in `f0b14f7`, fixed retained-child
replacement in `8eb0dcd`, and coordinate/report/snapshot migration in `63a8e2e`. The physical
primitive owners and selected metadata query are integrated and undergoing slice 5.

The first physical-only measurement removed the growing edit allocation but retained `2N + 37`
actions. A fresh independent source analysis identified the unrelated metadata planner. A public
regression then observed 1,097 actions at 512 primitives versus 75 at one primitive before the
metered owner-range query. That regression passes after the repair. This follow-up adds no
persistent metadata index or cached ownership proof.

Formal review is complete. Its two confirmed findings were reproduced before fixing: the Space
attribute preflight skipped 513 empty-primitive actions, and the fresh geometry canonical limit
included 56 B of retained attribution. The fixes preserve topology-before-attribute rejection
order, actual physical admission, exact budget rejection, original Scene generation and numerical
owners. Both the new empty/mixed Scene regression and the independent empty/nonempty budget
regressions pass. All 2,889 workspace tests, with six existing skips, pass on this final source.

Slice 5 is complete on the retained source. The
[final report](../reviews/2026-11-15-primitive-local-attributes.md) and four exports retain
all scaling calls, 64 paired ordinary rows, 220 complete rows and 30 whole-child RSS samples.
Consumers, strict checks, 29 doctests and ten actual archives with 440 exact Rust members pass.
All 882 runtime input hashes match before and after the fifteen serial verification/collection
steps. Both review findings are fixed; the original review receipt remains unchanged.

At 8,192 primitives, final subsequent calls are 24.416/23.583 us versus the original
1,265.167/1,273.917 us and contemporary Assimp 26.500/30.584 us. Work is 51 actions and
invocation peak 1,500 B. Two reversed 32-path ordinary comparisons find no repeated gain or
regression beyond both endpoint IQRs. Both complete 110-path rounds pass every oracle, and
all five prescribed RSS ratios pass. Four small-model identities still repeat above the
original timing gate; the parent goal remains active. Baseline first-use results remain noisy;
subsequent-call scaling medians are diagnostic, not substitutes for original cold qualification.

For the controlled single-target fixture, retained work/storage should stop growing with
unrelated primitive count. Count real required metadata work where input metadata actually
changes. Do not turn that expected ownership locality into a fake zero-work report or remove
bounded cancellation to meet it. The parent goal remains active until its full requirements
are proved on the final implementation.
