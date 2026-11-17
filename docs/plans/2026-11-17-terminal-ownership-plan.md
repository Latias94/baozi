---
title: Keep terminal ownership with its actual consumers
type: refactor
date: 2026-11-17
parent: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: ab0e52e8420046373a81ce824334f309d7762db7
status: complete
---

# Narrow terminal ownership

Two bounded current-source reviews identify complete terminal responsibilities
to simplify. Neither establishes the price of a change or the complete cause
of the remaining small-call gap.

## Import terminal fields

`ImportSessionData::stage_execution` has transferred report owners and released
transient resources before terminal completion. Its consuming `finish`,
`finish_success` and `finish_failure` methods nevertheless transport the whole
session. Only `staging`, `report`, `source` and `last_completed` are read after
`finish_scene`; the other fields travel only for destruction.

At the original outer finish point, complete `finish_scene` first. Then move
only those four fields into the existing success/failure composition and leave
the remaining partial session local until public return. Use private functions
with the actual necessary arguments, without a terminal wrapper, placeholder
path, new allocation, error slot or weakened report.

Keep source/error detail, the finalization error path, terminal-cause selection,
all original report fields, actual staging and cleanup, final control and
publication atomicity. The admitted single session cell, Scene representation
and necessary public return storage are outside this cut.

The qualified historical `4491346b` STL trace shows 8,270 named memmove
instructions under `run_import_session`, including two 3,536-byte whole-session
copies. These are historical instructions/operands, not current latency.
The current `4f9b9381` executable still contains three constant 3,504-byte
copy-call sites in its 30,488-byte session body. The source cut should eliminate
the two consuming-boundary whole-session transfers. Before a full candidate
campaign, inspect the normal linked body: at most one remaining 3,504-byte
site, attributable to another actual producer, is the locating gate. Do not
substitute an inline/layout/compiler-hint treatment if that gate fails.

## One terminal control closure

The first `try_prepare_terminal_control` already delivers mandatory final
progress/control and takes both control extensions before disposing them.
The sole direct finisher then calls `close_terminal_owners` through a second
coordinator path, disposing the same now-empty owners and recording the same
result again. Both take-before-drop and first disposal failure remain true
when either destructor panics.

Remove the second close path and its private adapters. Keep the first gate and
its precedence/result ordering. Immediately after recording that gate, call
the original ledger's actual `close_work`, preserving numeric closure and its
ordering after disposal. The earlier direct seal remains before output
admission; the additional private coordinator seals are redundant.
No ordinary checkpoint, weighted debt, configured control, pending completion,
Requested/first-trusted precedence or disposal attempt is removed.

## Verification and measurement

Only the parent runs Cargo and collection; all read-only agents are closed.
Keep all unpublished contracts at v1. Verify existing session/terminal disposal,
original-Scene preservation, budget, cancellation and completed-prefix tests;
do not weaken assertions or create a verification framework.

Build the normal candidate with unchanged Rust1.95/O3/ThinLTO/one-codegen-unit/
System/unwind settings and the same absolute isolation path, restoring its
original source after building. Compare against saved normal `4f9b9381` on
the original reversed memory controls, retaining all original model/precision
oracles and absolute values. The combined treatment cannot price either cut
alone. Complete current-source tests/strict checks, full110/RSS and actual
archive consumers before acceptance. Retain negative findings and failures.
The parent's timing requirements remain active and unchanged.

## Executed checkpoint

Both cuts are implemented without an additional protocol. The linked
pre-cleanup discriminator passes: three constant 3,504-byte whole-session copy
sites become zero. Current-source behavior, strict checks and consumers pass;
the [result](../reviews/2026-11-17-terminal-ownership.md) preserves both initial
compiler/lint failures and their corrections.

Final normal `9ba20096` is rebuilt after the unused re-export cleanup.
Its new reversed original32 comparison has zero qualifying gains/regressions.
Both original110 rounds pass all oracles, with the same three repeated timing
failures; five same-method RSS cases pass 3x. Accepted runtime `5a153ec6` also
passes actual archive rehearsal: ten archives, 442 exact Rust members, twelve
executed feature configurations, independent format eight and direct glTF
eight/one skip. All 1,068 distinct ordinary/verification inputs match committed
Git bytes. The ownership simplification is not presented as the principal
remaining performance repair; the parent goal remains active.
