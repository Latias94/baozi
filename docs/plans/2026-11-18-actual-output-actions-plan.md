---
title: "Use the original action executor for final output writers"
type: refactor
date: 2026-11-18
baseline: 63155d0f3ab3233b8dd1e9391ac9298daf4bbf75
---

# Use the original action executor for final output writers

Replace the closed final-writer forecast/exact-exhaustion protocol throughout
Operation and Core. Final writers use the same original action executor as their
preparation and nested construction. Delete the separate control type, its
remaining-work/string counters, forecast-only producer arithmetic and unreachable
factory-only errors. Keep actual allocation admission, source semantics and
completion ownership.

This is a common construction-interface and maintenance change. It is not selected
as a demonstrated repair of the small-input latency gap. The old Operation-only
actual-action trial was neutral and left Core forecasts in place; do not repeat
that incomplete cut or retain ignored forecast arguments.

## Completed implementation and qualification

The [executed report](../reviews/2026-11-18-actual-output-actions.md) records the
complete Operation/Core cut and exact intended denial-schedule change. The two
bounded review findings are fixed. Workspace 2,934/six existing skips, 29 docs,
strict Clippy/fmt, Assets 145/one skip, Scene ten and fuzz 16/all binaries pass.
Ten actual archives match 616 Rust members and ten READMEs; twelve configurations,
independent-format eight and glTF eight/one existing ignore execute successfully.

Normal `c5337688` has zero qualifying stable gains or regressions in both reversed
original 32 comparisons. Keep the complete protocol deletion as an interface and
maintenance improvement, with no elapsed-speed claim. The subsequent original
110 rounds pass every oracle, each has 57 faster paths, and the same three remain
above 3x. Five RSS ratios pass 3x. Actual medians, IQRs, nominal increases and all
failed/passing receipts remain in the report/exports. Parent U9 and the original
timing goal remain active.

## Authority and concrete behavior

The parent plan R7/R9/R11 and the user's pre-release breaking-change authority
permit removal of implementation protocols and revision of internal work units.
The original max-work budget remains an enforceable ceiling. Admission precedes
each actual bounded action or string span; only normally returned actions advance
completion, including an inner semantic/source rejection. An unwound action does
not acquire completion.

Whole-field work reservation disappears. With one remaining unit, a two-action
source-read/write field can now execute its affordable read. A read error remains
the first actual typed source error; otherwise the write can fail its own work
admission. Previous suppression of all callbacks in an unaffordable field is
withdrawn. Physical byte admission still precedes allocation/preparation.
This changes scheduling and accounting, not the existing Requested/first-trusted
terminal-cause precedence.

Attempted work records actual admitted or denied actions, rather than a prepaid
field suffix. Byte string actions retain byte-based work and weighted cancellation
cost. Semantic-byte limits remain separately admitted. Do not turn an entire
field into one action, add an unlimited route or introduce a second ledger.

The selected-edit reconstruction-work metric becomes the original executor's
completed-work delta for actual changed-geometry/Profile retention. Planning and
detached evidence construction remain outside that documented metric. Remove its
forecast producer rather than keep a reporting-only copy of the old schedule.

## Complete implementation

1. Operation removes `StoreOutputStorageBuildControl` and factory forecast
   arguments. Inline/shared prepared factories pass the original
   `StoreOutputExecution` to their final writer. Keep running/sticky/unfinished
   action checks, root unwind containment and actual capacity reconciliation.
2. Core migrates every initial/edited domain writer and retained factory caller.
   Remove work-only fields, projections and arithmetic; retain calculations that
   determine real capacities, semantic bytes, source shape or selections.
3. Selected-edit evidence records actual successful retention work. Keep real
   targets, origin maps, metadata effects, generation binding and report lifetime.
4. Migrate real boundary tests to the revised schedule. Delete tests solely of
   forecast equality; preserve exact/one-short budgets, actual partial effects,
   source errors, semantic bytes, cancellation, panic poison, cleanup and atomic
   failed edits. Update maintained interface and accounting documentation.

No compatibility control alias, old/new mode, prediction token, error side slot,
new dependency, allocation arena or benchmark-only route is introduced.

## Verification and decision

Only the parent runs Rust1.95 commands, serialized in the existing target.
Workers edit disjoint assigned files and do not run toolchains or collectors.

Start with Operation/Core/PostProcess all-target/all-feature compilation, then
the existing source/budget/control/lifetime tests and the full affected suites.
Add the concrete source-read/next-write budget collision to an existing test home.
Check exact typed causes and original-Scene/zero-publication behavior.

After implementation settles, run workspace nextest,29 doctests, strict Clippy,
fmt, Assets/Scene/fuzz and the actual package/independent-format consumers.
Associate frozen source and original executables with the results. All workers,
builds, tests and recorders end before ordinary comparisons.

Use the unchanged original32 reversed source comparisons to detect material
regressions, with absolute medians/IQRs and all original oracles. Retention is
based on complete protocol deletion and one executable action interface, not a
nominal timing reduction. Any stable regression needs explanation or correction.
The original final two110 rounds and five RSS observations still apply to an
accepted new runtime. The parent goal stays open while its three timing failures
remain; this plan neither changes that requirement nor establishes a gain.
