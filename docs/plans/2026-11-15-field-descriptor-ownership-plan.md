---
title: "Keep unrelated attribute declarations out of spatial field edits"
type: refactor
date: 2026-11-15
execution: code
parent_plan: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
runtime_baseline: 5deae527af0c08348dddf18000870abdfc4a88da
assimp_reference: a79ff6bbce54d3e01186a918dc6374ed55317426
---

# Keep unrelated attribute declarations out of spatial field edits

Generating one three-vertex Normal must not reconstruct thousands of unrelated
custom-field declarations. The [name-owner repair](../reviews/2026-11-15-primitive-name-ownership.md)
already shares unchanged numerical values and text. Its complete public reproduction
still records `7M + 30` Core actions, about 0.55 ms and 1,573,948 invocation-owned
bytes at M8192 for the same nine new F32 Normal scalars. This is a shared Scene
representation problem exposed through glTF application fields. It does not explain
the original four small first-use timing failures.

Use the checked canonical semantic/domain order as the storage boundary. Keep the
bounded Position/Normal/Tangent prefix directly in each primitive. Give its remaining
declarations an independent immutable retained owner. Each block resolves text against
its own existing immutable name owner. A Normal/Tangent edit with unchanged topology
reconstructs only the bounded prefix and shares the other declarations once. An actual
topology projection still rewrites its affected Corner/Face fields. Retired Normal or
Tangent payloads must not survive inside a hidden override or old primitive owner.

The public borrowed iteration and generation-qualified local field addresses remain
prefix followed by remaining declarations. Replace the private contiguous-slice
assumption with one borrowed view; do not build a flattened mirror. Exact semantic/domain
lookup can search the already checked order. Preparation and Core dependency checks
inspect spatial fields and the requested UV dependency, rather than unrelated custom
precision. Preserve existing multiple-Normal/Tangent rejection, morph dependencies,
relevant wide-to-narrow rejection and original source-error coordinates.

Fresh authoring and Space use the same actual ownership. Admit every descriptor, text
and new block header before allocation, retain original source write order, and use
actual data headers for semantic bytes. The extra owner for a nonempty secondary block
has a real fresh-import cost that must be measured. No secondary owner or text owner is
allocated for an empty block. Preserve the separate text-sharing repair during actual
descriptor projection.

Execution proceeds through the following bounded responsibilities:

1. Audit actual read, metadata, source-origin, precision, morph and Assimp field-edit
   consumers. Freeze the concrete private block/view contract before parallel writes.
2. Replace physical primitive storage and fresh construction. Migrate semantic readers
   and test fixtures explicitly; remove the obsolete one-slice/one-text assumption.
3. Change selected planning and writing to share unaffected declarations. Migrate Space
   and actual dependency discovery to the same representation, without a fallback path.
4. Preserve behavior, exact physical admission and terminal ownership. Extend the
   independent public repeated-edit test so both name length and unrelated field count
   leave edit resources unchanged. Assert unchanged actual backing owners internally.
5. Run the existing complete-call scaling driver against the frozen baseline and final
   source; report absolute values, actual actions and physical memory. Run the ordinary
   reversed comparison separately, then qualify retained source and its consumers.
   Remove superseded implementation and make one precise Conventional Commit.

Only the parent executes Cargo, formatting, builds and performance collection, using
the existing root target. Source workers have disjoint ownership and run no executables.
All agents close before collection. Existing literal-value, numerical-address,
generation/report, source, cancellation and failure-original-Scene checks remain.

The parent goal remains active. Assimp 6.0.6 is the mature implementation reference;
there is no fabricated custom-field comparison where it does not retain the same task.
The original full 14-case/110-path timing, five RSS cases and 1.2x ambition retain their
original methods and limits. No timing result is claimed before it is collected.

## Execution receipt

All five implementation/qualification slices are complete on the frozen source. The
[measured report](../reviews/2026-11-15-field-descriptor-ownership.md) and its five exports
retain 384 complete scaling calls, two reversed ordinary 32-path rounds, 220 original
full-path rows, five RSS cases and the targeted extraction CPU/fault diagnostic.
At8192 custom fields, subsequent calls change558.334/567.042→14.667/11.250us,
57,374→31actions and1,573,948→1,400 invocation-owned bytes. Small calls have explicit
fixed costs: M0 actions30→31 and peak1,368→1,400B. No synthetic work remains for deleted
descriptor reconstruction; actual projection and changed metadata retain their obligations.

The retention decision follows the user's product priority: improve field ownership and
extension behavior, using performance to expose design mistakes. Retain the independent
declarations with its measured large-OBJ Extract tradeoff42.4165/44.229→53.8535/53.0625us
versus contemporary Assimp187.396/183.875us. Independent input/source and linked-loop
checks exclude extra numerical copying/traversal;276 matched-boundary observations reproduce
the cost in user CPU with zero median faults. The specific execution cause remains unresolved.
This is an explicit tradeoff decision, not a fixed-regression or general-speedup claim; no
layout/warming treatment is adopted to conceal it.

Workspace2890/six existing skips,29docs, strict checks, independent consumers and ten actual
archives/441 exact Rust members pass; all937 frozen inputs match. Both original110-path
rounds pass every oracle, with six paths above3x and41/43above1.2x; all five RSS ratios pass
the original3x limit. The parent goal remains active. Small-first-use execution and the
specific extraction cost remain causal work, not grounds to restore the obsolete flat owner.
