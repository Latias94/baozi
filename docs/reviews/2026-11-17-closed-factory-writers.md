# Closed final-storage writers and their real failure boundary

The exact final-storage control now relies on its actual closed Core writers
to propagate errors and let an action unwind reach the existing output root.
Delete the leaf's pending-action flag, detailed-error borrow, replay checks
and caught-action-success disposition together. Record the original trusted
failure code at the same failure point and return the same typed error.
The output host retains its detailed-error latch; the event host retains
pending actions and captured control cost.

This removes an unpublished internal misuse contract. Previously a builder
could deliberately suppress a control error or catch a Core action panic,
then request recovery or return success. Supporting that premise required
the removed state. A bounded review of all 35 production factory calls finds
closed Core closures that propagate their errors. Supported Format, numerical
source, IO, progress, cancellation and evidence callbacks receive their own
interfaces, rather than the current mutable factory control. Their real
failure guarantees remain.

A numerical source may recover from a panic entirely inside its own `read`
implementation and return valid data. The enclosing Core action then returned
normally; it still completes actual work and checks source count and values.
That is distinct from a writer catching an unwind from Core's control call.
The latter continuation guarantee is the one retired.

The pinned Assimp source supplies a useful ownership reference:
`repo-ref/assimp/code/Common/BaseImporter.cpp:110` owns a partial Scene with
`unique_ptr`, invokes `InternReadFile` inside its import catch and releases
the Scene after success. Baozi similarly keeps its actual root failure and
partial-ownership boundary, while preserving its own typed source errors,
resource budgets and bounded control.

## Retained obligations and tests

Capacity, work and semantic-byte admission still precede effects. Successful
factories exhaust their admitted work and string allowance. Refused or panicking
actions complete only the prefix that actually returned. The root catches an
escaping action/source/preparation panic, and partial payloads drop before their
physical reservation is refunded. Cancellation, original first-trusted cause,
Validate/DraftBuilt, generation admission and failed-edit preservation retain
their existing hosts and rules.

Retire one private test whose entire premise is catching a leaf action panic,
optionally retrying it and returning success. In the real cancellation test,
propagate the first error while keeping its poll frontier and literal completed
prefix; remove only the subsequent replay call. The existing payload cleanup
test now propagates a prior cancellation instead of deliberately hiding it and
panicking. It retains original typed detail, work prefix and drop-before-refund
assertions alongside its escaping preparation/action panic cases.

The first focused execution passes **193 selected tests** across Operation,
Core, Import and Postprocess, including real source errors, cancellation,
direct completion and failed edits. The integrated workspace passes
**2,907 tests, with six existing skips**. Workspace all-target/all-feature
strict Clippy, all 29 doctests, independent Assets 145 tests/one skip, Scene
ten tests, fuzz library sixteen tests and all fuzz binaries pass. Final
formatting and diff checks pass; all 940 frozen qualification inputs remain
unchanged. ADRs 0044 and 0047 also migrate their current leaf recovery and
completion descriptions to this contract.

## Ordinary values and decision

The reference is Appearance `ed5eb336`, normal executable SHA-256
`43f298dd135fae7c79f17ebe11a40f03f906a90972a94c9dd6b3cbcee3891b45`.
The candidate is
`5221bb0350f666325876ca6f0113cc73cc1d9f89518adf132a34bf5880fe57cd`,
5,428,752 bytes. It is 99,216 bytes smaller as a whole file; this does not price
executed instructions, code faults or ordinary time. All three Rust files were
formatted before the focused run and normal release build. Four integrated
files match the reviewed and measured draft exactly.

Use the same original eight cases/four memory endpoints, twenty retained
fresh children per engine after three excluded warmups, and reversed
reference/candidate then candidate/reference order. Keep Rust 1.95.0
O3/ThinLTO/one codegen unit/System/unwind, original fields, caller clocks,
billion-unit allowance and Assimp 6.0.6
`a79ff6bbce54d3e01186a918dc6374ed55317426`. All agents, toolchains and
recorders end before collection. All original model/precision oracles pass
in all four collections.

The [64-row export](2026-11-17-closed-factory-writers.csv) preserves every
median, IQR, same-collection Assimp result and ratio. Selected medians,
microseconds:

| Memory endpoint | Reference R1 / R2 | Candidate R1 / R2 | Assimp in candidate collections R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 29.5415 / 34.6880 | 30.6250 / 33.9165 | 4.4170 / 5.2705 |
| STL1 Import | 62.6245 / 67.1250 | 66.0625 / 64.9580 | 15.3130 / 14.2915 |
| OBJ16384 Import | 2,412.2710 / 2,378.2500 | 2,297.0630 / 2,406.4785 | 2,407.2085 / 2,536.6040 |
| GLB32 Import | 304.6460 / 294.6875 | 307.1875 / 309.6460 | 168.9165 / 170.0835 |
| GLB32 Extract | 5.8750 / 5.7500 | 6.9370 / 7.1040 | 8.2705 / 7.9790 |

There are **zero qualifying improvements and zero qualifying regressions**
under the prespecified screen: the same direction in both rounds, at least
one microsecond and beyond both collections' IQRs in each round. GLB32
Extract increases by 1.0620 / 1.3540 microseconds; the first difference does
not exceed the reference IQR, so this repeated nominal increase does not
pass that screen. Keep both observations. IQR is not a confidence interval,
and this result establishes neither equivalence nor a speedup.

Before implementation or timing, the decision allowed retaining this complete
protocol deletion for its product simplification if correctness passed and
there was no qualifying repeated regression. The ordinary comparison satisfies
that gate. Keep the simpler closed-writer contract after integrated validation.
It does not resolve the main small-call gap and does not select further
compiler, layout, error-erasure or hint trials.

The ordinary source manifest contains 1,013 inputs; the integrated qualification
freeze contains 940, including the changed Operation README. This paired
comparison does not replace the preceding complete-110/RSS/archive authority
at [89ff7ea9](2026-11-16-sparse-selected-qualification.md). Qualify the final
current source separately. The parent goal remains active with its original
criteria and explicit remaining differences.
