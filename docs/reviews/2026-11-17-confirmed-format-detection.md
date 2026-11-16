# Confirm source hints before global content fallback

Default selection now treats a strong preferred or extension-cohort match as
confirmation. It invokes unrelated formats only when those hints remain
unconfirmed. This deliberately retires the pre-release promise of a global
highest-confidence contest and all-detector execution for every read.

## Product and mature reference

Assimp 6.0.6 `Importer.cpp:628–685` selects a unique extension claimant directly,
uses `CanRead` for shared extensions, then performs signature fallback if none
was selected. `Importer.cpp:711–755` preserves the selected parser's failure
without trying another parser. This is a concrete routing reference, not a
timing estimate or a reason to adopt its input/evidence semantics wholesale.

Baozi still calls a detector before accepting a hint. Preferred `Likely` or
`Certain` confirms that exact format. Otherwise every remaining extension
claimant runs in stable ID order; its unique strongest strong match confirms
the cohort, while a strong tie is typed ambiguity. Without confirmation,
remaining detectors run once and content ranking resolves the real results.
An extension-only `Maybe` cannot hide strong content in a mislabeled file.
Weak ambiguity names only the eligible extension IDs. Forced behavior remains.

This differs from the rejected Certain-only shortcut, which attempted to keep
the old global winner. The new policy intentionally accepts a hinted `Likely`
without asking an unrelated format whether it would claim `Certain`. The
earlier borrowed-ranking, Certain-only and single-loan timing results remain
historical rejections, not evidence for this source.

## Representation and retained obligations

`ReadHint<'source>` borrows the session's original `AssetPath`. Remove its
per-read path clone and scratch reservation. Direct registry test callers lend
named sources or call-local temporaries. The helper cannot escape a callback
with a borrowed source.

The frozen registry supplies each cohort directly; remove the temporary Vec
of owning entry clones and its reservation helper. The actual evidence Vec
grows before each reached cohort. It retains only completed real outcomes in
invocation order. This is a deliberate difference from the read-only policy
report's optional sorted-evidence recommendation: preserving the actual prefix
requires no post-failure ordering pass or second transcript. Registry insertion
still cannot change a cohort's stable order or deterministic selection.

Automatic/Preferred Detect progress counts actual completions with unknown
total; Forced has one known candidate. Preserve pre/post polls, the original
scope latch and host health dispatch, real work and physical storage admission,
original first cause and final publication control. A progress cancellation
after the deciding detector retains its completed row and prevents selection
completion. An aborted callback does not fabricate an outcome.

All submitted typed options still compile before input IO. Effective selected
limits, immutable primary bytes, dependency authority, parser/source precision,
Validate/DraftBuilt and publication ownership stay on their original paths.
Parser failure is terminal. Skipped extensions produce no fault/poison result;
a scheduled poisoned registration still returns its actual host rejection.

## Behavior and review

The independent production review covers the new selection helper, session,
hint, public contract comments and supporting real storage/health/control
paths. It finds zero reproducible defects; its source hashes remain separate
from execution evidence. It does not certify unreviewed test or consumer code.

The first Import execution passes 473 tests. The expanded six-package run
passes 1,476 tests, including actual callback counts, Preferred/confidence
registration permutations, all-extension-cohort resolution, weak/wrong-hint
fallback, strong and weak ambiguity, deciding-event cancellation and real
post-selection failure causes. Public facade tests also read exact triangle
positions through all four builtins with absent, unknown, wrong recognized and
mixed-case suffixes. No false detection outcome is created for skipped work.

The fuzz oracle independently computes reached Preferred/extension/content
cohorts and actual failure order, then compares forward/reverse registry
insertion. It no longer computes the old winner and merely filters evidence.
Current whole-workspace nextest passes 2,910 tests with six existing skips.
All 29 doctests, strict all-target/all-feature workspace lint, independent
Assets 145 tests/one skip, Scene ten tests, fuzz library sixteen tests,
every fuzz binary check, strict fuzz lint and workspace/fuzz formatting pass.
All 944 frozen qualification inputs remain unchanged. The installed
`nightly-2026-11-06` address-sanitized registry target also completes 512 runs
from nine explicit route seeds with a fixed seed and no oracle failure.
This diagnostic execution is separate from ordinary Rust 1.95.0 timing.

## Normal comparison and decision

Build exact committed `f64e8404` control and candidate through the same absolute
isolated source path, with the normal Rust 1.95.0 O3/ThinLTO/CGU1/System/unwind
recipe. Original primary names, fields, normal policies, clocks, billion-unit
allowance and Assimp 6.0.6 probes remain. Neither compiler nor parser receives
an experimental mode. Restore only the isolated source overlay after builds.

The two reversed comparisons cover all original 55 memory paths, including
Prepare and Extract. Prior rejected detector changes had unrelated downstream
regressions, so measuring only Import would be insufficient. Each engine keeps
twenty fresh-child samples after three excluded warmups, with no concurrent
agent, toolchain, test, trace or timed collector. Qualifying movement requires
the same direction in both rounds, at least one microsecond and a difference
greater than both collections' IQRs in each round; IQR is descriptive spread.

The exact control is SHA-256
`fcc62169aaf592bc0301b103e0a43482fad28956e8d77a7f15e10c9667e1f12b`,
5,409,648 bytes. The candidate is
`0041225c40aa39b9f3408a5943a11aeb5830d9ca65ec47b797d81bdf050a7876`,
5,409,024 bytes. A 624-byte whole-file difference does not measure executed
code, page faults or saved time. Both builders restore only the original
1,011-input isolated overlay; current production remains unchanged.

All original model/precision oracles pass in all four collections. The
[110-row paired export](2026-11-17-confirmed-format-detection.csv) preserves
every median/IQR, contemporaneous Assimp value and ratio. Selected medians,
microseconds:

| Memory endpoint | Exact control R1 / R2 | Candidate R1 / R2 | Assimp with candidate R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Import | 128.6875 / 123.0835 | 116.2090 / 122.2915 | 804.8330 / 794.2080 |
| OBJ1 Prepare | 33.8545 / 36.2915 | 33.0205 / 34.2085 | 4.9375 / 4.8960 |
| STL1 Import | 68.0420 / 59.3750 | 64.9580 / 65.9795 | 14.6665 / 15.8335 |
| STL1024 Pipeline | 118.3545 / 110.4585 | 132.9580 / 112.3960 | 96.0000 / 85.2710 |
| OBJ16384 Import | 2,434.3960 / 2,295.8335 | 2,416.9790 / 2,422.8540 | 2,500.3750 / 2,515.7295 |
| Grid128 Pipeline | 10,817.7710 / 10,798.8745 | 10,140.9165 / 10,246.2500 | 8,593.7290 / 8,735.1670 |
| GLB1 Import | 193.4375 / 174.6040 | 202.1250 / 192.4585 | 136.3130 / 129.0415 |
| GLB32 Import | 297.4375 / 283.7500 | 291.1045 / 292.1880 | 160.5835 / 161.7085 |

There is **one qualifying repeated gain and zero qualifying repeated
regressions**. Grid128 Pipeline decreases by 676.8545 / 552.6245 microseconds
(6.257% / 5.117%). The respective control/candidate IQRs are 309.6563 / 557.9795
and 350.1670 / 356.0935 microseconds. Same-collection candidate/Assimp ratios
are 1.180 / 1.173. These are integrated endpoint observations. The format
parser and numerical algorithms are unchanged, and this campaign does not
attribute the full difference to skipped detector instructions, allocations
or another specific mechanism. It does not establish the principal small-call
latency cause.

Keep repeated nominal increases visible: GLB1 Import increases by 8.6875 /
17.8545 microseconds and STL1024 Pipeline by 14.6035 / 1.9375; neither exceeds
both IQRs in both rounds. STL1 Import improves nominally in round one and
increases in round two. OBJ1 Prepare remains over six times Assimp. No small
call improvement or equivalence is claimed.

Retain this complete default-policy replacement after the declared correctness
and no-qualifying-regression gates, with its narrower dispatch/evidence
contract and the one observed integrated gain. No global-competition mode,
candidate mirror, source-path clone or compatibility constructor remains.
The original source, precision, budget, control and publication obligations
pass; selected-parser rejection is still terminal.

The current full-110/RSS/package authority remains
[runtime dbf8a27f](2026-11-17-layout-byte-quota-qualification.md) until the
changed source is separately qualified. Machine-local `confirmed-detection-20261117-*`
keeps the policy/production reviews, initial compile-import correction,
complete checks, sanitizer result, exact builds/restoration, frozen inputs
and all four ordinary reports. The original parent goal remains active and
unachieved; no historical native trace is relabelled as this candidate.
