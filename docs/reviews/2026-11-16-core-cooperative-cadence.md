# Give the original operation the sole Core cancellation cadence

Remove Core's second periodic scheduler from all seven authoring domains. Appearance,
deformation and profile lose their `DescriptorMeter` wrappers; node loses `work_since_poll`;
spatial, animation and geometry lose their scheduling-only counters. Geometry's successful exit
always checkpoints. The original Operation already admits and completes these same actions and
owns their shared weighted debt. Its 256-credit bound remains, including scratch resets and
mixed-cost actions. No second counter, alternate backend or replacement proof protocol is added.

This is a uniform construction/edit responsibility reduction, not a format optimization. It
follows the [unused work category deletion](2026-11-16-core-work-categories.md). Remove the
duplicate public `SCENE_VALIDATION_POLL_INTERVAL`; actual callers use Operation's
`MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS`. All action closures, costs, ordering, physical admissions,
shape/source/semantic checks, entry/scratch/exit checkpoints, Validate/DraftBuilt and final
control remain. Assimp has no equivalent exact cooperative action budget to copy; Baozi's
existing operation supplies that additional responsibility.

## Deliberate rejection ordering and real-executor tests

An already observed runtime failure wins. Otherwise a normally completed action's semantic
rejection returns before a later checkpoint. Appearance/deformation already used this order;
node/profile previously sometimes polled first on their private action 256. Their historical
private schedule is retired explicitly, without adding a post-error poll. Terminal cancellation
still withholds publication, preserves semantic detail and uses the existing first-trusted-cause
rule. No global Requested/control precedence changes.

The source audit supplies a concrete distinction: roots-presence plus 254 node scratch fills
and an invalid root reach Core's former local count 256 but the shared debt only 255, because
scratch admission reset the latter. The real-operation regression now checks node counts
254/255/256: the first two complete and return `RootOutOfRange`; the last observes cancellation
before the root action. Exact attempted/completed totals are 256/257/257. A profile metadata
case returns its exact two-byte/one-byte-limit semantic error on completed action 256 before
unobserved cancellation. Both then complete with zero output and final control evidence.

Periodic descriptor tests now cross the actual `ScopedAuthoringControl` and original Operation,
with exact completed prefixes 256 and 512, no scratch or allocation. The node test checks 257
completed actions, actual scratch allocation, full release and zero publication. Existing mixed
debt 0/255/256 tests and Import Validate/DraftBuilt regressions remain and pass. Private node
tests keep linear work, canonical ordering, exact scratch limits and physical release; only
their former standalone periodic scheduler assertions move to the real execution interface.

The first focused run has three passes and one new test failure: its allocation-counter scope
ends while the original operation still owns its lazily promoted shared storage. Move the
complete operation lifetime inside that physical cleanup measurement. Production logic does
not change. The second focused run passes all four regressions. Preserve both receipts.

## Verification

Rust 1.95.0, normal root target, main-thread sequential commands:

- Workspace nextest: 2,886 passed, six existing skips.
- All 29 doctests and workspace all-target/all-feature strict Clippy: passed.
- Independent Assets: 145 passed/one skip; Scene: ten passed, including the external format.
- Fuzz: sixteen library tests passed and all binary checks passed.
- Workspace fmt and diff checks: passed.

All 938 qualification Rust/Cargo inputs and 606 ordinary build inputs are frozen and checked.
The candidate ordinary binary SHA-256 is
`ae762d9ae7daa6460b78f35f78617aa307a690647af4bbe663c8d5633d61094e`,
5,590,880 bytes. The reference is qualified runtime `c95d8e7d`, SHA-256
`5b9ebbfc23f5daa837930da624f60b03beeab72d3dcfe16f69c68356b34da59a`.
All workers/readers close and every build/test/recorder ends before sampling.

## Two ordinary source comparisons

Keep the same eight cases/four memory endpoints, twenty fresh retained children after three
exclusions, original model/precision oracles, fields, clocks, compiler, allocator and profile.
Run reference/candidate, then candidate/reference. Every original oracle passes.
The [64-row export](2026-11-16-core-cooperative-cadence-paired.csv) retains both medians/IQRs
and each campaign's contemporary Assimp values. The descriptive screen requires a same-direction
change of at least one microsecond, larger than both IQRs, in both rounds. It is not a confidence
interval or an attribution method. It finds one qualifying gain and zero qualifying regressions.

Microseconds, R1 / R2:

| Memory endpoint | Reference Baozi | Current Baozi | Assimp with current Baozi |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 36.1875 / 36.0625 | 31.5205 / 37.2915 | 5.0205 / 6.0000 |
| STL1 Import | 82.0410 / 75.3125 | 76.8960 / 72.5415 | 14.7500 / 16.0625 |
| GLB32 Import | 303.3130 / 332.8750 | 315.7710 / 314.1460 | 166.7085 / 164.6040 |
| GLB32 Extract | 7.1880 / 7.5415 | 5.6460 / 5.8130 | 7.8125 / 8.2090 |
| Grid128 Pipeline | 10,379.0415 / 10,134.6460 | 10,352.3960 / 10,234.5205 | 8,653.8335 / 8,564.0835 |

GLB32 Extract decreases 1.5420/1.7285 us, above both IQRs in both rounds. Its extraction
implementation does not change; no causal explanation is established. This observation does
not erase the [preceding extraction regression](2026-11-16-primary-resource-owners.md).
Small Prepare/Import changes do not separate from dispersion in both rounds. Keep the sole
scheduling owner without claiming a principal latency repair.

No full 110-path/RSS/archive campaign is repeated for this intermediate unit. The
[latest complete qualification](2026-11-16-primary-resource-qualification.md) remains tied to
`c95d8e7d`; its four repeated over-three-times paths are unresolved. The parent goal is active.

Machine-local receipts under `target/review/format-depth-execution/` use prefix
`core-cooperative-cadence-20261116-`: `first-verification.json`, `final-verification.json`,
`consumer-build-verification.json`, `source-freeze.json`, `candidate-source-inputs.json`,
`candidate-build-manifest.json`, `ordinary-verification.json` and `ordinary-summary.json`.
The bounded necessity audit and selected cut are under `.git/baozi-review/format-depth-execution/`
as `core-cooperative-cadence-necessity-20261116.md` and
`core-cooperative-cadence-cut-20261116.md`.
