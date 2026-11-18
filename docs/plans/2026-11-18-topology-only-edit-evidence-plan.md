---
title: "Retain topology correspondence and summarize geometry field edits"
type: refactor
date: 2026-11-18
baseline: f08eeecadc014f3b631d6cbfb67199ced6b58d90
---

# Retain topology correspondence and summarize geometry field edits

The asset pipeline consumes disposition, operation resources and reconstruction
count, then reads the edited Scene. The public Scene consumer also verifies
Corner and Face correspondence. Assimp's `ApplyPostProcessing` returns its
edited Scene. Baozi can use final Scene readers for field queries and retain
detached correspondence for callers translating their own Corner and Face data.

## Shared interface

Expose selected and reconstructed counts, actual Normal and Tangent write and
replacement counts, Tangent removals, and removed metadata. Count these effects
while planning the checked replacements. Use final Scene field IDs and readers
for field-specific details. `resolve_primitive` qualifies the input and final
generations and looks up the same surviving primitive in the final Scene.

`remaps` iterates actual topology changes in canonical order. Each remap owns its
source bounds, Corner origins and Face offsets through the geometry report. Keep
range and owner errors and verify the relation after both Scene owners are gone.

Delete the all-selected report rows, their generated field ordinal copies and
the prepared Normal mode flag. Count topology capacities in the existing
selection plan. Only topology edits enter the detached evidence writer and admit
its storage. Carry field facts and any admitted remap buffers into the original
finish. The operation still qualifies its real writes, polls at completion,
admits a generation and publishes atomically.

Migrate the public Scene and Assets consumers, facade tests and fuzz lifecycle.
Callers who need per-target field history can record their input fields and read
the final Scene. The geometry report owns aggregate effects and detached topology
correspondence.

## Verification

Exercise field-only edits with a zero detached-evidence budget and real topology
edits with exact admission and denied capacity. Verify generation-qualified
lookup, mixed selections, actual Tangent-only writes, detached remaps and original
Scene recovery after failure. Run the workspace and independent consumers before
the ordinary release comparison. Use the existing Assimp 6.0.6 endpoint and
same-method paired runs for attribution. Full current-source qualification uses
the parent plan's original timing and RSS paths.

## Result

Field-only edits pass at zero evidence capacity. The exact topology budget
and one-byte-under denial pass with original Scene retention and typed Ledger
details. Workspace, doctests, strict Clippy, independent consumers and ten
archives pass. The paired gate finds zero repeated latency changes. Both
full rounds retain three paths above 3x. All five RSS cases pass.
[Implementation and measured results](../reviews/2026-11-18-topology-only-edit-evidence.md)
