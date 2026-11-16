# Factory settlement: one-guard trial retired

The [first successful instruction capture](2026-11-16-processor-trace-stl.md) leads to a bounded
storage-ownership audit. The successful retained factory performs capacity reconciliation and
output classification under two successive acquisitions of the same ledger mutex, without a
callback between them. A complete one-guard replacement is implemented and passes the focused
Operation checks, but does not pass its declared ordinary-performance retention rule. Its eight
source/test paths are restored exactly. No new production mechanism is retained.

The accepted runtime remains `1beb61191ec63201501020ca167d855368c62bfe`, ordinary executable
SHA-256 `c09423e72110b4f477cc7aae9a0407a99768ec68c1f8794c54cb52c5deb756b0`. Its
[current complete qualification](2026-11-16-root-reassessment.md) still has the three repeated
over-3x identities. This trial does not complete U9 or the parent goal.

## Replacement and verification

The candidate extracts the existing resize arithmetic into one helper accepting the already
locked state. A private factory settlement calls that arithmetic and the existing positioned
classification under one guard. Independent resize/classification callers continue to use the
same arithmetic. No reserve/classify fusion, policy fusion, cross-factory lock, public API,
source precision, work unit, poll boundary, dependency or clock change belongs to this trial.

The replacement keeps these actual obligations:

- Check the admitted capacity ceiling first; update it after successful resize even if the
  subsequent classification fails.
- Preserve resize/capacity failure latching and the distinct classification failure path.
  A classification error does not add a new `self.reject` call.
- Check publication state even for unchanged byte size; zero actual backing skips classification.
- Unlock before payload destruction, reservation cleanup and attribution/Weak handoff. Nested
  factories and physical last-owner release keep their original synchronization boundaries.

Rust 1.95 Operation all-features nextest passes 228/228, strict all-target/all-features Operation
Clippy passes, and workspace fmt/check passes. The existing physical-lifetime test is extended
with positive admission settling to zero. One private ledger fixture covers publication refusal,
classification overflow after a successful resize, and zero-byte classification bypass. The
overflow fixture does not add a test-only production API or count implementation-level locks.
These checks qualify this candidate's narrow behavioral scope, not a new full-workspace or
package qualification.

The normal Rust 1.95 release builder reuses the root target and unchanged consumer source. Its
candidate SHA-256 is `f2e12792f6c2c89a2a001e3d11f64ea53584cd5cca268c43a42be03f1bf87bd0`.
The ordinary executable decreases from 5,607,648 to 5,587,072 bytes: 20,576 bytes. Executable size
does not prove a smaller executed endpoint footprint or lower latency.

## Ordinary comparison

Before measurement, save the retention rule: at least one useful ordinary endpoint must improve
by at least 1 µs in both source-order campaigns, with the absolute difference larger than both
source IQRs, and no unresolved repeated regression. This is a practical selection filter;
IQR is not a confidence interval or an equivalence test.

Use the original 32 memory endpoints, 20 retained fresh workers and three excluded warmups per
engine/endpoint. Run reference→candidate, then candidate→reference, with the unchanged Assimp
F32/F64 controls, analytical facts and precision oracle. All four 32-path reports complete with
all retained statuses successful. No agents, Cargo, tests, tracing or other collection compete
with ordinary collection.

Selected medians in microseconds follow. Full medians, IQRs, Assimp values and ratios are in the
[64-row export](2026-11-16-factory-settlement.csv).

| Endpoint | Round | Baozi reference | Baozi candidate | Reference/candidate IQR | Assimp in reference/candidate campaign |
| --- | ---: | ---: | ---: | ---: | ---: |
| STL1 Import memory | 1 | 85.6040 | 79.2290 | 31.3220 / 22.8535 | 16.4790 / 17.2295 |
| STL1 Import memory | 2 | 92.0835 | 80.2295 | 24.9165 / 28.0730 | 18.0210 / 16.6670 |
| OBJ1 Prepare memory | 1 | 35.0835 | 31.6665 | 7.6453 / 7.4893 | 5.1035 / 4.9585 |
| OBJ1 Prepare memory | 2 | 32.3955 | 32.4580 | 7.6365 / 8.6978 | 4.8545 / 4.4165 |
| GLB32 Import memory | 1 | 306.7290 | 309.9585 | 52.2503 / 57.4800 | 157.6040 / 164.7290 |
| GLB32 Import memory | 2 | 307.1045 | 311.1670 | 55.9273 / 53.6983 | 164.6460 / 161.0000 |

Zero endpoints have a repeated qualifying gain; zero have a repeated qualifying regression.
STL1's decrease does not clear either round's dispersion filter. OBJ1's direction does not
repeat. The result does not prove the two implementations equivalent or that locking costs
nothing. It does reject retaining this particular source change under the stated rule. Do not
extend the adjacent lock/layout sweep without new responsibility or cost evidence.

## Exact cleanup and authority

Before withdrawal, all 606 frozen candidate runtime inputs still match the measured source.
Verify that exactly the eight owned Operation paths are dirty under the source scope and that
their HEAD preimages match the saved baseline. Save the full owned patch, check its reverse
application, then reverse only that patch. All 606 ordinary-runtime inputs and all 937 full
qualification inputs match the accepted runtime again, including the original tests. No
candidate test, helper, stage-error adapter or alternate backend remains. Documentation changes
are kept separately. No unrelated edit is reverted.

The existing complete 110-path/RSS/archive evidence applies to that hash-identical restored runtime.
Do not call the discarded candidate a new fully qualified source, and do not claim new RSS,
archives or a full workspace rerun for this diagnostic unit. The root release executable may
still be the discarded candidate; use the saved accepted ordinary probe for future current-source
measurement until deliberately rebuilding the accepted source.

Machine-local receipts under `target/review/format-depth-execution/` use prefix
`factory-settlement-20261116`: `experiment.json`, `owned-source.json`, `verification.json`,
reference/candidate build manifests, four affected reports, `ordinary-summary.json`,
`paired-lanes.csv`, `rejected-owned.patch` and `decision.json`. The implementation had one
focused verification run and one declared two-round comparison; no near variant is retained.
