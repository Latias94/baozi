# Retire source-error payload factoring at the linked-code gate

Private helper extraction does not materially change the current linked payload writers. Four
`write_payload<C,E>` instances remain, their combined next-symbol ranges decrease by 500 bytes,
and no extracted helper remains as a separate named symbol. Retire the one-file candidate before
tests or timing. This result rejects the proposed factoring as a demonstrated performance repair;
it does not establish the cost of every generic parameter or every alternative builder design.

Documentation baseline is `9d1cf392`; its runtime is qualified `1beb6119`, ordinary executable
SHA-256 `c09423e72110b4f477cc7aae9a0407a99768ec68c1f8794c54cb52c5deb756b0`. The
[preceding source comparison](2026-11-16-single-core-work-ceiling.md) is neutral. No production
change from this experiment survives, and no new timing/RSS/acceptance claim follows.

## Inspect the actual dependency before writing another control abstraction

The bounded source reader establishes zero complete cuts for erasing runtime control across all
Core builders. An exact retained writer can borrow a narrow admitted row, but ordinary authoring
has per-action admission, node compilation returns a real scratch reservation, and geometry
orchestration creates nested retained owners. Erasing just the factory control would omit these
actual consumers; erasing all of them would require a broader allocation/error/lifetime service
system. Do not introduce that framework from a generic-type count alone.

There is one narrower dependency boundary. Only the four Source payload arms use original
reader error `E`, while all eight ordinary dense/sparse arms and final capacity qualification
also pass through `write_payload<C,E>`. The existing numerical helpers already return
`GeometryBuildResult<_,C::Error>`. It is feasible to keep direct source results at their existing
bridge and remove `E` from complete ordinary write/finalization helpers. No error side slot,
erased callback service, second payload enum, public API change or new ownership protocol is
needed. This source-level observation motivated the one bounded experiment, not a speed forecast.

Actual ordinary symbol inspection locates four payload instances of 16,164/15,100/15,100/15,100
bytes, and three attribute-block closure ranges of 13,556 bytes. The common head is already one
13,440-byte symbol; its source-independent sharing is not proposed again. These are ranges to
the next real text symbol, including possible alignment and inlined callees. They neither prove
which generic axis generated a copy nor establish CPU weight, executed-page cost or removable time.
Direct disassembly confirms each payload instance is called by an attribute-block closure, but
does not identify their dynamic frequency or make them a complete timing root cause.

The current F32 reader uses F32 scratch; there is no F64 widening/staging premise. Source error
`GltfFailure` carries bounded reason/range data, but no exact error size, stack cost or error-copy
cost is measured here. Those facts must not become an invented explanation of the latency gap.

## One owned-file treatment and a gate set before implementation

A worker changes only `crates/baozi-core/src/canonical_scene/store/typed_storage/geometry/build.rs`.
Move eight ordinary dense/sparse arm bodies into private helpers taking their actual plans,
slices, selectors, counts and control. Move final backing qualification into `finish_payload<C>`.
The four Source arms and original `append_source_chunks` are unchanged. Preserve direct source
errors, outer control-result precedence, allocation/check/write order, full source projection
qualification, sparse defaults, forecasts, cancellation debt and physical lifetime. The parent
reads the patch; the worker runs no toolchain or sampler and is closed before the build.

The private cut records a cheap gate before writing the patch: named Core typed-storage plus
factory-host/build-control ranges must shrink by at least 8,192 bytes, with no growth in the actual
Mach-O `__text` section. This is only a screen for further investigation, not a definition of fast
code. If it passes, existing behavioral qualification and an unchanged reversed endpoint comparison
would follow. A neutral elapsed result would retire the extra helpers. Do not add inline/cold
hints, a second reader protocol or layout parameters to rescue a failed ordinary factoring trial.

The main thread runs fmt, the ordinary release build in the same absolute main source path/root
target, then the static gate. No build/test/measurement overlaps, no compiler/profile/allocator
change, and no consumer or endpoint change. Candidate SHA-256:
`371b9b3d963810365e6f4a49a9c3a25a711d0b24c78603d91b8d66298ea52e9a`.
The original and candidate executable files are both 5,607,648 bytes; file size is not the gate.

The [two-row export](2026-11-16-payload-source-boundary-linked.csv) retains the exact static values:

| Observation | Reference | Candidate | Change |
| --- | ---: | ---: | ---: |
| Actual `__text` bytes | 4,055,164 | 4,054,664 | −500 |
| Selected typed-storage/factory ranges | 497,532 | 497,032 | −500 |
| `write_payload` instances | 4 | 4 | 0 |
| Combined `write_payload` ranges | 61,464 | 60,964 | −500 |
| Separately named extracted helpers | 0 | 0 | 0 |

The object does not retain the intended separate code boundary. Absence of helper symbols is
consistent with inlining/elimination; it is not exhaustive optimizer-pass attribution. The
predeclared gate fails. Do not run a benchmark merely to turn this 500-byte difference into a
latency claim, and do not report unrun tests as green.

## Exact retirement and current authority

Before retiring the patch, verify that the only dirty source is the owned file, its current SHA
matches the built candidate inputs, the saved original bytes match HEAD, and the index is empty.
Reverse only that exact owned diff. The restored file SHA-256 is
`5a41ffc09190c41f83ddccc2e938719dce3e3f89786202eab3cb1e2c90d5aa0f`. All 606 ordinary runtime inputs
and all 937 frozen source inputs match their accepted hashes again; the worktree is clean before
these evidence documents. No unrelated or user change is discarded. No source/error-slot/control
adapter or candidate-only test remains.

Candidate semantic tests, ordinary timing, full 110-path timing, RSS and package qualification
are deliberately not run after this failed gate. The accepted runtime remains `1beb6119`; its
existing qualification is unchanged. The latest complete timing/RSS/archive source remains
`b4f9765c`. The original three repeated small-model timing failures remain unresolved and the
parent goal stays active. This negative result closes helper/code-generation speculation as a
selected treatment; it does not claim that all remaining work is necessary.

Machine-local source review:
`.git/baozi-review/format-depth-execution/typed-builder-control-erasure-necessity-20261116.md`.
The predeclared cut is `payload-source-boundary-20261116-cut.md` in that directory. Receipts under
`target/review/format-depth-execution/` use prefix `payload-source-boundary-20261116-`:
`candidate-source-inputs.json`, `candidate-build-manifest.json`, `first-linked-verification.json`,
`linked-gate.json`, `retired-owned.patch` and `restoration.json`. The original linked inspection
uses `current-builder-control-20261116-linked-summary-v2.json` and `payload-callers.json` in that
directory. The earlier raw-name grouping was corrected before reporting; the gate itself joins
demangled names to actual text-section membership by address. All agents are closed.
