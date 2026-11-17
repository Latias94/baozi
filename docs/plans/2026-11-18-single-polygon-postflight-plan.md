---
title: "Validate each private triangulation result once"
type: refactor
date: 2026-11-18
baseline: cbdb8a02e5dc7968ef4014d64422ffa64476ed51
---

# Validate each private triangulation result once

The shared polygon adapter currently calls `triangulate_polygon` and then
`validate_polygon_triangulation` on that function's unmodified result. The private
kernel already projects and admits the source ring, then runs
`validate_projected_triangulation` before translating its checked ordinals to
source identities. The adapter's second call projects and admits the same ring,
resolves those identities back to the original ordinals and runs the same output
validator again.

This is a concrete leftover from the external-backend boundary. Current production
has one private allocation-free kernel and no caller-supplied triangulation result.
Remove the second production call. Keep one complete geometric postflight, its
bounded control and all source/destination checks. Do not replace validation with
a proof flag or add a trusted/unchecked mode.

## Completed result

The [executed report](../reviews/2026-11-18-single-polygon-postflight.md) records
two stable application gains: 64 quads take 148/156 → 115.5/107 µs, and 64 concave
rings take 489/488.5 → 320.5/317 µs. Actual work drops by 104/382 actions per face.
Independent bounded review has zero findings; all existing geometric and
cancellation tests remain. Workspace 2,934/six skips, 29 docs, strict lint/fmt,
consumers/fuzz and actual package rehearsal pass. Ten archives match 616 Rust
members and ten READMEs.

The original 32 controls retain one GLB32 Extract regression of 1.2705/1.104 µs.
Current native attribution finds identical application function instruction
counts, zero code faults and a net 402 extra instructions in the system allocator.
That supports an external allocation-path explanation without pricing the whole
elapsed difference or asserting identical machine code. Keep all raw timing
values; select no allocator/identity workaround.

Retain the complete common cut. Both original 110-path rounds pass every oracle,
with the same three paths over 3x; all five RSS ratios pass 3x. This closes the
bounded polygon plan, not parent U9 or the original first-use timing goal.

## Scope and retained behavior

This is a common triangulation change used by OBJ and PLY polygon preparation.
Original OBJ1 Prepare uses Smooth normals and preserves its already-triangular
topology; it does not execute this path. This cut is not selected as a repair of
the three original first-use timing failures, and its measurements cannot replace
the original 110-path/RSS acceptance.

The remaining kernel postflight retains triangle count/range/distinctness,
nonzero area and winding, complete corner coverage, area agreement, directed edge
incidence, Euler characteristic, output crossings/overlap, containment and disk
connectivity. The source ring is still admitted once. Actual u32 conversion,
Corner/Face origins, typed failures, cancellation, final publication and atomic
failed edits remain. Work counters describe the smaller real action schedule
under the existing v1 contract.

The independent source-identity validator remains a test-only helper for
hand-authored valid/invalid candidate tests. It is not a production alternate
entry or compatibility API. The kernel's actual shared postflight stays in
production and the adversarial geometric cases continue to exercise it.

## Verification and measurement

Use existing kernel geometry/cancellation tests, public triangulation boundary
and precision suites, joined OBJ/PLY domain assertions, affected PostProcess
tests, strict lint and formatting. Preserve all malformed-second-polygon,
work/control denial, original-Scene and source-field assertions. Only migrate a
test if it encodes work that has actually disappeared.

Measure through the existing normal release Assets application CLI, without
changing its clock, caller, compiler, allocator, work limit or extraction policy.
Generate deterministic quad and concave-ring inputs at one and 64 faces, declare
expected application geometry/counts/bounds independently and retain identical
non-time summaries across the two sources. Use twenty fresh retained children
after three excluded warmups, reverse source order in round two, and end all
agents/toolchains/recorders before timing. Report actual postprocess microseconds,
IQRs and completed-work changes. This whole application preparation interval also
contains the unchanged space-conversion operation.

Retain the complete redundancy deletion with real behavior verification and no
unexplained stable regression. Qualify an accepted runtime with the existing
workspace/consumer/package checks and original comparisons. Keep the parent goal
active while its original timing failures remain. No format expansion, dependency,
push, PR or publication is authorized by this plan.
