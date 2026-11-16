---
title: One Import work budget across detection, parsing and resource traversal
type: refactor
date: 2026-11-17
parent: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: 304dc4a2f0feb26081d233d2d349201b78c6c171
status: complete
---

# One Import work budget

The application-selected general work budget currently excludes work admitted
to DetectionWork, DecodeWork, GraphWork and ResourceGraphWork. Their counters
have real producers and independent ceilings; they do not automatically enter
WorkUnits. The current result reports only general work. This is coherent under
the old contract but makes one application work knob incomplete across these
activities and gives extension authors several overlapping notions of work.

Replace those four work categories with the original WorkUnits row. Retire
their four limits, policies, public enum variants and old consumer paths in
one change. Do not add aliases, a mode, a compatibility backend or a second
counter. Keep source-size, logical-cell/entity, text-length, dependency-count,
evidence and actual capacity policies independent.

This is a deliberate pre-release policy change under the user's authorization.
It is not a claim of redundant enforcement under the old contract, nor a
demonstrated explanation of the remaining first-call performance difference.
Applications lose independent detection/decode/source-graph/resource-graph
work ceilings. The same general allowance now covers their combined admitted
work and can reject inputs that fit the old independent ceilings. Current
default general work remains 200,000,000; do not raise it to hide the change.

## Exact work rule

1. Existing explicit parser WorkUnits, DecodeWork and GraphWork declarations
   all admit their original amounts to WorkUnits before the same processing
   boundary. Remove the two latter parser vocabulary variants and migrate
   producers. LineBytes and TokenBytes retain their local length checks, but
   their existing byte amount now enters WorkUnits.
2. Detector callbacks use the same original observed action host and admitted
   amount on WorkUnits. Returned failure/panic keeps attempted work without
   fabricated completion. Quantum limits and the before/after control polls
   stay intact.
3. Resource-graph and dependency-cache traversals admit/complete their existing
   observed amounts on WorkUnits. Existing general-work reads and Core work
   remain unchanged; do not charge any one admission twice.
4. Semantic quantity declarations such as Faces, Records, AttributeCells,
   graph nodes/edges and CanonicalStringBytes keep their own policies. They
   are not automatically summed as execution work. This change does not claim
   every declared quantity is a work unit or estimate CPU instructions.
5. DependencyAcquisitionWork remains a separate count limit on cache-miss IO
   acquisitions. It is not a traversal/decoding work budget; its admission
   before IO, completed count and failure-cache behavior remain unchanged.
6. One batch may contain several pairs that now address WorkUnits. Preserve
   each pair's original amount and caller-order failing prefix using the
   existing ledger arithmetic. No separate sum/cache/loan protocol is needed.

The original operation remains the only mutable work owner. Parser declarations
remain attempted only, whereas actual host callbacks record completion.
ResourceUsage reports that same now-expanded work row. General work never
means all semantic counters, elapsed time or CPU instructions.
Actual randomized cache probes can differ between invocations. Work observations
are not stable per-file prices; tests for cache/snapshot reuse must check the
real requests, IO and identity rather than equality between independent runs.

## Scope and ownership

- Parent: Import production and inline unit tests, ledger/limits/policies,
  detector and resource/cache hosts, text input, lifecycle/first cause and
  work composition regressions; maintained docs; final integration/verification.
- Format worker: four format crates' explicit work producers and necessary
  format tests. Preserve all actual source/pre-IO/domain/precision obligations.
- Boundary worker: Import integration tests, fuzz and external consumer sources
  that mention the retired vocabulary. No Import production or format edits.

Only the parent runs Cargo, formatting, tests, builds, traces or collectors.
Workers edit disjoint files and do not alter the index or commits. All workers
must end before source freeze and measurements.

## Migration and meaningful verification

1. Remove DetectionWork, DecodeWork, GraphWork and ResourceGraphWork from the
   Import dimension catalog and all four ResourceLimits/overlay fields. This
   yields 39 active dimensions and 48 common fields. Keep all surviving typed
   failure details and precedence. No Operation arithmetic change is planned.
2. Move every actual producer to WorkUnits, retaining its current poll/action
   and effect ordering. Scan all maintained production/consumer/fuzz paths for
   the retired names; historical reports keep their original source identity.
3. Adapt tests to the changed product contract. Tests solely for a removed
   independent ceiling no longer describe available policy. Preserve their
   distinct format/source/early-IO facts under surviving size/shape controls
   where applicable. Do not use a zero total budget that fails in detection
   as evidence of a later parser-specific frontier.
4. Add bounded original-host regressions for mixed detector, parser-attempted
   and graph/cache-observed contributions sharing one row. Check exact/one-short
   refusal before the denied callback, real completed prefix, cancellation,
   typed WorkUnits cause and no publication after denial. Include parser
   declarations that map multiple batch pairs to that same row.
5. Run affected nextest, workspace nextest/docs, strict all-target/all-feature
   Clippy and fmt, independent Scene/Assets/fuzz consumers and real archives.
   Preserve actual initial failures and repair the owner of each failure.

## Measurement and decision

Use exact saved current normal `0041225c` as the reference, and build the final
candidate with Rust 1.95.0/O3/ThinLTO/CGU1/System/unwind at the same isolated
absolute source path, reusing the root target. Preserve original endpoint
clocks, model/precision oracles, fields, normal policy and 1,000,000,000 allowance.
Changed import-work observations are intentional; model/precision facts are not.

Measure two reversed original 32-memory-path comparisons after all workers,
builds and tests end. Report absolute medians/IQRs and all repeated regressions;
do not infer a speedup from four fewer rows. The product rationale is one
work contract and fewer independent controls, not a predicted latency gain.
Any repeated regression requires explanation and repair before retention.
Final current-source qualification still requires the original two complete
110-path rounds, five RSS cases and actual package consumers. This subplan
does not relax or complete R10/U9 or the parent's original timing criteria.

The two previous survey/container candidates remain retired. This change
neither recreates them nor revisits local-pointer, inline, layout, PGO,
factory-forecast or erased-control experiments.

## Implemented result

The [implementation report](../reviews/2026-11-17-single-import-work-budget.md)
records the complete migration, initial 1,393/1,396 affected result and actual
repairs, final 2,911 workspace passes/six skips, 29 docs, strict/consumer/fuzz
checks and 512 sanitizer runs. All workers are closed. The normal candidate
is `66336865`, 5,408,992 bytes. Two reversed original32 comparisons retain every
model/precision oracle and establish zero qualifying repeated gains or
regressions. Retain the simpler contract without claiming a speedup. The
[complete qualification](../reviews/2026-11-17-single-import-work-qualification.md)
binds accepted `01e64d42` to both complete110 rounds, five same-method RSS
cases and ten actual archives/444 exact Rust members with twelve feature
consumers. This unit is complete; the same three repeated over3 paths keep
parent U9 and the original goal active.
