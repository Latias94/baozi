# Preparation retains only actual geometry edits

Baseline is the [qualified integrated runtime](2026-11-19-current-format-depth-qualification.md)
`1a2b82f9`. A sparse edit of 4,095 unchanged Point primitives and one Triangle
still stores all selected IDs, replays the unchanged prefix and captures full
Core edit rows for every unchanged target. Earlier compact Postprocess payloads
solve only part of that problem. The public report needs the observed selection
count; generation-wide resolution does not require those intermediate rows.

The [implementation](../plans/2026-11-19-changed-preparation-only-plan.md)
keeps that count at its actual Postprocess preparation owner and sends only
changed replacements to the existing Core transaction. There is no Core count
override, new trust mode, validation framework or parallel edit implementation.
The full selected count, exact fields, final IDs and unchanged sibling reads
retain their public meaning. Direct Core evidence continues to count its own
actual submitted requests.

## Executed capacity regression

The same public operation at the original **2,883,584-byte** storage budget:

| Actual operation fact | Baseline | Changed-only preparation |
| --- | ---: | ---: |
| Peak live bytes | 1,409,724 | 1,020 |
| Peak staging bytes | 1,409,444 | 740 |
| Observed selected targets | 4,096 | 4,096 |
| Reconstructed primitives | 1 | 1 |
| Normal writes | 1 | 1 |

The operation admits **1,408,704 fewer peak live bytes**, a **99.93%** reduction
on this fixture. A new 128 KiB regression fails on the baseline with a real
ScratchBytes request for 1,409,444 bytes and succeeds after the change. The
original fixed-budget regression still reads every unchanged Point's position,
checks the generated Face Normal, resolves every original primitive in the final
generation and verifies that a second preserve request is unchanged with zero
staging. These are admitted-capacity observations, not whole-process RSS or
elapsed-time measurements.

The complete Assets workflow retains its own coordinate-conversion budget and
checks. Its metric is the maximum across different Postprocess invocations;
that maximum must not be substituted for this one Normal operation's peak.

## Deleted responsibilities and retained contracts

The removed state is `PreparedSelection.targets`, the prefix cursor and backfill,
the discovery first-index counter, the cloned starting Scene iterator, and the
dedicated backfill fault hook/test. Payload rows now iterate directly into Core.
The report stores the selection count that preparation already observed. Normal
generation, generated-buffer transfer, storage budgets and atomic publication
use their existing implementations.

All explicit targets still resolve in caller order before duplicate/topology
checks. Canonical processing and the first changed spatial binding remain.
The revised internal test uses two consecutive actual changes and checks
ordered, reverse and whole-Scene calls, the full selection count and every
unchanged field. Surviving cleanup tests observe actual changed backing,
origins and generated normals through capacity denial, cancellation, transfer
and final rejection. They no longer recreate the deleted ID-backfill protocol.

Source/test workers are closed before main's toolchain runs. The initial
affected qualification passes Operation **244** and Postprocess **366/two
existing skips**, plus both public capacity tests. A separate correctness
repair makes a classified storage release inert after its contribution has
already retired. Two deterministic old-source tests reproduce subtraction
underflow before that repair; it changes no first-cause precedence or active
refund arithmetic. The [current native attribution](2026-11-19-integrated-primary-attribution.md)
records how both the unnecessary directory and this boundary were found.

Frozen full-workspace nextest passes **3,059/six existing skips**, run
`7d3f65b8-fdb5-4de4-a82f-8bfbde0a40a3`. All ten final steps pass: both capacity
regressions, workspace tests, **32 doctests**, strict workspace and Assets Clippy,
Assets **159/one skip**, Scene **10**, fuzz library **16**, all fuzz-bin checks
and formatting. All 1,080 frozen inputs remain unchanged. No ordinary latency
improvement, new full110/RSS qualification or
new package result is claimed yet. The last complete measurements remain on
the baseline. Parent U9 and the original timing goal stay active.

Machine-local evidence under `target/review/format-depth-execution` uses prefix
`changed-preparation-only-20261119`: `red.log`/`red.json`,
`storage-green.log`, `storage-summary.json`, `focused-verification.json`,
`integrated-source-freeze.json` and completed `final-verification.json`.
The independent retained-release red receipts use `retained-retirement-20261119-red`.
