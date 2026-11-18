---
title: "Qualify selected geometry once at its source owner"
type: refactor
date: 2026-11-19
execution: code
parent_plan: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: 3b5b4ae8f0693307763c30f5b12b2fed7c1f002b
---

# One source qualification and mapping pass

Current OBJ1 memory Prepare is 28.166/28.292 us versus pinned Assimp
4.979/4.708 us. Current Processor Trace records 28,480/7,790 total instructions,
while normal-generation subtrees are 3,802/4,343. These diagnostic counts
locate the difference outside the normal mathematics; they do not price a
removable phase or predict a gain.

Core currently qualifies every replacement against its Scene source, then
resolves the same target rows again for per-object shape and mapping. Primary
descriptor dependency decisions are also repeated. The only actual production
replacement producer is Postprocess, whose public explicit-selection path
already resolves all requested IDs in caller order. Assimp's established mesh
processes make local prerequisite/output decisions per mesh; no separate hidden
all-mesh semantic-priority barrier is needed to copy that responsibility boundary.

## Decision

Move source qualification into the existing `GeometrySelectionPlan::try_new`
loop. Pass its actual geometry, deformation and Scene generation directly.
Resolve each captured target once, qualify its affected morph/precision/tangent
dependencies and plan its destination mapping in canonical replacement order.
The transaction layer maps typed errors and binds the resulting plan. Delete
the standalone all-selection qualifier and its pass-only accessor.

No new source abstraction, callback framework, cached schema, compatibility
mode, algorithm substitution, generated-buffer adoption or scalar-check
bypass is introduced. Existing capture, destination enumeration, immutable
writes, pending output and reversible publication remain at their actual owners.

## Breaking private order and preserved public behavior

Sequential construction reports an earlier replacement's failure before a later
replacement's failure. This deliberately replaces hidden whole-batch priority,
including earlier shape versus later dependency or invalid target. The user
authorizes breaking v1 changes and removal of obsolete implementation mechanics;
no additional permission is needed to retain an unpublished private tie order.
Update any affected internal assertion to the new explicit canonical rule.
Do not keep a second target sweep merely to reproduce that old tie.

Keep same-target dependency-before-shape decisions, the public explicit-request
ID lookup sweep and its documented caller-order behavior, typed rejection detail,
first observed trusted terminal cause and its existing Requested precedence,
actual logical work, bounded cancellation and physical capacity. Every rejection,
including final cancellation, must leave the original Scene and generation intact.
Do not change the normal algorithm, selected fields, precision or ordinary clocks.

Remove actions belonging to deleted work rather than charging dummy units.
Tight-budget boundaries and completed prefixes must reflect the new real order.
All unpublished Baozi contracts remain v1; do not introduce a v2 alias or route.

## Bounded implementation and verification

The coupled production scope is the existing typed-storage `edit/selected.rs`,
its `storage.rs`, transaction `selected.rs` and its selected-only morph helper.
Migrate real direct-constructor test callers and maintained selected-edit/work
documentation. Use a concrete selection-plan error in its owner and map it to
the existing Scene rejection; preserve Control/Ledger details without recoding.

Main alone runs the toolchain. A source-only worker may implement in an isolated
checkout while main preserves the qualified baseline and prepares comparison.
Run existing Core/Postprocess precision, dependency, exact-budget, cancellation,
publication and rollback tests, public Assets consumers and strict/fmt checks.
No broad new test or validation framework is required.

Compare the same original affected Prepare/Pipeline endpoints and original32
memory controls in two reversed release-binary orders with twenty retained fresh
children after three excluded children. No agent, build or competing collector
runs during timing. Retain the architecture only if the entire separate qualifier
is gone, current behavior checks pass and no stable regression is found.
Call any speed result only from that pairing; a neutral result is not a speedup.
The original complete110/RSS requirement remains unchanged and the parent goal
stays active until it is actually satisfied.

## Execution checkpoint

Implementation and ordinary comparisons are complete. The standalone all-selection
qualifier is removed; one existing planning loop resolves, qualifies and maps each
target in canonical order. Workspace 2,964/six skips, thirty doctests, strict
workspace/Assets checks, Assets 146/one skip and ordinary release build pass.
Two reversed original32-memory comparisons pass every original oracle and show
zero stable gains and zero stable regressions. Retain the complete responsibility
cut without a latency-repair claim. The [report and exact values](../reviews/2026-11-19-selected-source-single-pass.md)
keep the original goal open. Complete110/RSS/packages will qualify the final
source after the independently discovered required edit-index detail correction;
no intermediate full-campaign result is implied.
