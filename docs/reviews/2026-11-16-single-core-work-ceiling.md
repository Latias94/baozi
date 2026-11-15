# Use the original operation for Core's work allowance

Fresh Scene construction now narrows the original operation's work row by the requested
additional Core allowance, as finite edits already do. Remove the second Core work-accounting
path: per-domain predicted Work refusals, seven `construction_work()` projections, cumulative
domain work subtraction, relation-work preflight totals and redundant edit post-checks. Keep
the actual action budget and factory forecasts. This is a shared architecture change across
formats and edits; it has no established principal latency claim.

The [plan](../plans/2026-11-16-single-core-work-ceiling-plan.md) starts at qualified `b4f9765c`.
Its [preceding measured unit](2026-11-16-host-local-work-admission.md) has zero repeated gains or
regressions. The forecast source reader establishes that an Operation-only removal leaves Core's
independent cumulative choreography. This change removes that duplicate ceiling by assigning its
responsibility to the existing actual row, rather than retrying the retired per-action factory
experiment or removing all storage planning.

## One enforced allowance and concrete surviving responsibilities

`StoreOutputExecution::tighten_remaining_work` adds the allowance to the original attempted
prefix and intersects it with existing policies. A stricter original attempted or consumed limit
remains in force. The lifetime of an admitted factory row excludes competing changes; ordinary
authoring, source reads, writers, sizing, scratch initialization and relations all use this row.
Unused attempts are not refunded. A zero allowance denies the first action before its closure.

Core's remaining aggregate subtraction still covers entities, edges, references, semantic cells,
canonical bytes and scratch bytes. Capacity plans, actual sparse sizing, bounded control,
source width/bits/coordinates, finite/unit/shape checks, destination references, physical owners,
final cancellation, generation and failed-edit preservation remain. Exact factory work/string
exhaustion and public selection reconstruction metrics retain their existing scope. No alternate
backend, proof inheritance, trusted input mode, temporary ledger or new work-scope object is added.

Remove the domain `AuthoringLimit::Work`, aggregate Work and public `SceneValidationLimit::Work`
categories whose producers disappear. A real budget denial carries the original typed runtime
Ledger cause. Forecast-only refusal timing may change: relation sizing can now complete its
admitted prefix before the next action denies. It still begins after the actual Validate event;
such failure retains DraftBuilt and publishes zero Scenes. Earlier construction denial retains
the truthful earlier boundary. Edit commit and physical destruction order are unchanged.

This source has less duplicated work arithmetic, not one fewer numerical-payload validation
pass. It is distinct from format-local representation fixes such as OBJ Corner source expansion.
Assimp's direct builders provide the useful ownership comparison, but have no equivalent exact
action budget to copy. Baozi's existing actual admission supplies that additional protection.

## Integration and verification

The typed-storage worker changes nineteen production files. The independent test worker changes
twenty-nine test files, retaining actual semantic/source/shape/byte/lifetime/cancellation checks.
Private mixed tests lose only deleted Work-refusal branches. The sole retired standalone case
checks the former independent deformation sizing quota; actual sizing, initialization and
relation interruption tests remain. Fresh, Space and Selected operation-boundary tests exercise
zero, exact and one-short allowances, nonzero prefixes, original strict policies, typed Ledger
details, zero publication and original Scene identity. Test baselines read actual execution
counter deltas rather than recreate the removed seven-domain forecast.

The main thread integrates construction, aggregate, relation and edit entry. Core/Import/
Postprocess all-feature library checking passes. Initial compiler warnings identify dead profile
work/sort projections and an unused import; remove them rather than suppress the warnings. The
first workspace test compile finds one old private `materialize_request` call with a removed
limits argument. Correct that test caller; this compile failure runs no behavior tests.

The bounded correctness reader identifies no concrete budget bypass or weakening of the original
stricter policy, necessary field check or failure gate. It runs no toolchain or sampler, and its
report is read before closure. All workers/readers are closed. Workspace nextest passes 2,881
tests with six existing skips. All twenty-nine doctests and all-target/all-feature strict Clippy
pass. The fresh/edit zero/exact/one-short and original-policy tests execute successfully. The
independent asset consumer passes 145 tests/one skip, Scene passes ten including the external
format, fuzz passes sixteen library tests and checks every binary, and fmt/diff checks pass.

## Ordinary comparison: neutral

Freeze all 937 current Rust/manifest/lock inputs and verify all 606 ordinary build inputs before
and after building. The reference is the exact qualified `b4f9765c` ordinary executable,
SHA-256 `e007a1500a0186db8674a662c08fefa195c8bf51eaa392e3c557ebc6dd0866a0`. Candidate SHA-256 is
`c09423e72110b4f477cc7aae9a0407a99768ec68c1f8794c54cb52c5deb756b0`, 5,607,648 bytes. No caller,
input, fields, normal policy, analytic/precision validator, compiler/profile, allocator or clock
changes. All workers/readers are closed, and builds/tests finish before sampling.

Run the same eight cases/four memory endpoints, with twenty retained fresh children after three
exclusions, reference/candidate then candidate/reference. All original oracles pass. The
[64-row export](2026-11-16-single-core-work-paired.csv) retains absolute medians, both IQRs and
contemporaneous Assimp results. Zero paths have a repeated change larger than both IQRs in each
round: **zero repeated gains, zero repeated regressions**.

Microseconds, R1 / R2. These are paired source-comparison values, not a new full 110-path matrix:

| Memory endpoint | Reference Baozi | Current Baozi | Contemporary Assimp with current Baozi |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 37.1880 / 41.6875 | 35.5210 / 35.6670 | 5.3545 / 5.0410 |
| STL1 Import | 77.6040 / 73.2290 | 81.4380 / 74.8335 | 14.9790 / 16.1045 |
| GLB32 Import | 299.9795 / 332.0210 | 320.4375 / 306.6460 | 163.4380 / 163.2085 |
| Grid128 Pipeline | 10,430.8120 / 10,347.0625 | 10,348.0210 / 10,338.4375 | 8,623.9585 / 8,729.2495 |
| OBJ16384 Extract | 43.1045 / 42.5830 | 42.5625 / 41.8130 | 181.6460 / 181.6875 |

Keep the single enforcement owner and deleted obsolete code as an architecture simplification,
without claiming a stable elapsed improvement or a resolved principal latency cause. The latest
complete 110-path, RSS and archive qualification remains the
[preceding `b4f9765c` result](2026-11-16-host-local-work-admission.md). Do not carry its complete
qualification onto this new source. No complete campaign is repeated for this intermediate
cleanup. The parent goal remains active; original small-model timing failures remain unresolved.

Machine-local receipts under `target/review/format-depth-execution/` use prefix
`single-core-work-20261116-`: `first-lib-check.json`, `full1-verification.json`,
`full2-verification.json`, `source-freeze.json`, `candidate-source-inputs.json`,
`candidate-build-manifest.json`, `ordinary-verification.json` and `ordinary-summary.json`.
The bounded static review is
`.git/baozi-review/format-depth-execution/single-core-work-correctness-20261116.md`. Its original
production-diff digest precedes cargo fmt; the main thread reviews the formatted final diff and
executes the final tests/strict checks. The immutable review report is not rewritten as a final
source execution receipt.
