# Retire the lexical Scene construction trial

The complete seven-domain construction rewrite passes behavior checks but
does not establish a repeated ordinary latency gain. Its linked instruction
section grows by 490,812 bytes because several common builders lose their
single concrete compilation boundary. Retire the trial and keep the accepted
construction implementation.

This is a shared Core orchestration experiment, not a format-specific parser
change. Starting from clean `39975589`, it moves spatial, nodes, appearance,
geometry, deformation, animation and profile into lexical locals in the
original output-storage callback. It removes the fixed head/tail function
table, three intermediate carriers, aliases, Import's two forwards and the
310-line common module. The eleven actual test calls use the simpler signature.
Original domain order, aggregate deductions, source reads and errors, partial
destruction, real Validate/DraftBuilt, relation closure and publication remain.
There is no alternate runtime route or replacement ownership framework.

## Executed verification

The frozen 1,068-input candidate passes 2,942 workspace nextest tests with six
existing skips, all 29 doctests, strict workspace all-target/all-feature Clippy,
formatting and diff checks. Assets passes 145 with one existing skip, Scene
passes ten including the independent format, and fuzz passes sixteen library
tests with every binary checked. Existing direct, Validate and source-error
tests pass all 45 focused cases; the four affected packages pass 1,829 tests
with six existing skips.

Initial checks fail first on an unnecessary node-error conversion and then an
ambiguous callback Result type. Removing that conversion and naming the actual
`SceneConstructionRejection<D, E>` error type repairs compilation. Neither
source bounds, detailed causes nor behavior assertions are weakened. Original
failed receipts remain beside the final passing checks.

## Ordinary comparison

Reference `d6386fae804235e0a1776e444d879f7493b46a638246481af9966238b2c715dd`
is the accepted primitive-field-group executable. Candidate
`82832ea979bceac8f25ff9be06e03175f76e9ea3605ee9c289110efad1b248e2`
uses the same Rust 1.95 release configuration, absolute isolated build source,
inputs, clocks and original model/precision checks. Run reference then
candidate, followed by candidate then reference, on the original eight cases
and four memory endpoints. Each engine/endpoint uses twenty measured fresh
children after three warmups. No agent, build, test or other collector competes.
All original oracles pass.

| Memory endpoint | Reference R1 / R2 (µs) | Candidate R1 / R2 (µs) | Candidate-run Assimp R1 / R2 (µs) |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 26.0415 / 26.1875 | 27.2710 / 28.9375 | 5.0830 / 5.3750 |
| STL1 Import | 66.3960 / 61.6040 | 58.8545 / 68.5210 | 15.1045 / 15.9995 |
| GLB32 Import | 270.0625 / 268.5420 | 229.4170 / 260.4375 | 142.3335 / 152.5000 |
| GLB32 Extract | 7.0625 / 6.7705 | 6.2710 / 6.0415 | 7.4585 / 7.4380 |
| Grid128 Pipeline | 10,683.9790 / 10,735.5830 | 10,608.4795 / 10,681.8545 | 8,562.3125 / 8,528.6670 |
| OBJ16384 Extract | 41.3960 / 42.1045 | 43.0415 / 40.9790 | 175.8120 / 177.7500 |

The existing screen finds zero qualifying repeated gains and zero repeated
regressions: no same-direction difference exceeds one microsecond and both
endpoint IQRs in both rounds. This does not establish equivalence. GLB32 Import,
for example, has candidate IQRs of 43.2505 / 56.51075 µs. Its nominal decreases
are not demonstrated stable gains. The
[64-row export](2026-11-18-lexical-scene-construction-paired-lanes.csv)
preserves every memory endpoint's exact medians and IQRs in nanoseconds.

## Actual compilation sharing

| Linked observation | Reference | Candidate | Change |
| --- | ---: | ---: | ---: |
| Executable bytes | 5,350,688 | 5,920,432 | +569,744 |
| Instruction-section bytes | 3,879,332 | 4,370,144 | +490,812 |
| Deformation builder instances / bytes | 1 / 27,752 | 4 / 111,008 | +83,256 |
| Profile retention instances / bytes | 1 / 14,084 | 4 / 56,336 | +42,252 |
| Profile measure instances / bytes | 1 / 7,436 | 4 / 29,744 | +22,308 |
| Inline-build closure instances / bytes | 13 / 63,332 | 34 / 169,688 | +106,356 |

These are actual function-start ranges and section sizes, not executed bytes,
dynamic calls or removable microseconds. The selected materializer and old
head/tail ranges shrink from 155,420 to 69,848 bytes while the whole instruction
section grows. Selecting only those shrinking symbols would misrepresent the
result. The existing concrete forwards have an observed compilation-sharing
role; source-level simplicity alone does not justify deleting them.

A separate compiler layout probe reports `ImportCause` at 72 bytes,
`ValidatedScene` at 1,352, `ImportEvidence` and `ImportFailure` at 1,184, and
`ImportReport` at 2,536. It uses the candidate's actual release dependencies
and matching ThinLTO settings. These sizes do not identify source types at
native memcpy callsites or establish a transport cost. They do not support
replacing the private small error with a generic stop marker.

## Restoration and current authority

Save the exact nine-path trial patch and decision before reversing only those
owned edits with `apply_patch`. The restored files match accepted Git blobs,
all 1,069 package-qualification inputs and all 602 ordinary source inputs.
There are no production changes from this trial. No new full110, RSS or actual
archive campaign is run for the rejected candidate; unchanged accepted source
checks are not repeated after byte-exact restoration.

Machine-local `lexical-scene-construction-20261118-*` retains failed and passing
verification, per-child ordinary results, sizes, function ranges, layout,
decision, owned patch and restoration receipts. Runtime `28430a9a` and
`d6386fae` remain the complete current-source authority in the
[accepted report](2026-11-18-primitive-field-groups.md). The parent U9 and
original performance goal remain open. No inline, cold, layout or signature
variant is selected to rescue this treatment.
