# Own invocation lifetime in the concrete operation

`DirectStoreOperation` now directly owns its original coordinator, lifecycle cells, execution
policy and admitted terminal-storage reservation. The private `retained::DirectOperation`,
owning `OperationInvocation`, and `DirectOperationFinished` handoff are deleted. Real borrowed
execution views remain. This removes redundant ownership/delegation and the project's last
use of `scopeguard`; it establishes **no repeated timing gain or regression** in the paired
24-path comparison.

The [plan](../plans/2026-11-15-0830-refactor-sole-invocation-owner-plan.md) is complete. The parent
goal is not: current complete timing has four/three paths above 3x, with three shared identities.
The cleanup is retained for its actual source simplification and qualified behavior, not as a
claimed explanation of the remaining small-model gap.

## Ownership and behavior

The removed raw owner had no independent lifecycle, Drop implementation or production consumer.
Its sole owner forwarded execution calls and immediately unpacked raw completion. A repository-wide
consumer search confirms that all three removed owning types were private to Operation. Core,
Import, Postprocess and independent format APIs keep their actual concrete entry points.

Completion now runs in that single owner. Terminal storage remains owned by `self` through all
fallible completion steps; there is no local reservation guard that can release it before
coordinator destruction. Startup failure, consuming error, abandonment and unwind discard unused
snapshot backing, destroy coordinator ownership, then release terminal storage. Success destroys
the coordinator before exposing output and binds the same admitted reservation to the snapshot.

Foreign output still dies before its rejection is recorded. Requested failure stays provisional
under the existing first-trusted precedence. Terminal-owner closing still runs after a returned
terminal-control error, disposal precedes generation, and only a surviving candidate requests a
generation. Final-ledger failure destroys the candidate, retries once and preserves the first
ledger error on repeated failure. Snapshot residue cannot expose output. No numerical algorithm,
action vocabulary, control cadence, source fact or budget definition changes.

One destruction-order detail changes on generation-closure panic: the new local candidate unwinds
before the owner parameter; the old raw scope guard could destroy the coordinator first. At this
point output attribution is still active. Candidate cleanup destroys payload before its valid
attribution, then owner cleanup releases staging/coordinator/terminal storage. The bounded review
finds no premature refund, output exposure, underflow or leak, and no product contract requiring
the old raw guard's relative order. The existing generation-panic and escaped-scratch tests pass.

Both raw contract tests move to the actual concrete owner. The exact seven-byte scratch test
retains both returned-error and candidate-destructor-panic cases: unused terminal backing becomes
zero, scratch keeps seven live bytes and a usable ledger, and its destruction releases the final
ledger owner. Private test rewiring removes `operation.raw`, without deleting product assertions.

The source/manifest/lockfile diff removes 419 net lines before documentation. Both direct
`scopeguard` dependency declarations disappear. Seven locks change only the expected dependency
edge and unused package entry; render-wgpu retains the package for `lock_api`. No substitute
owning facade, compatibility branch or new dependency is added.

## Paired ordinary comparison

Both ordinary binaries use the same absolute isolated source path, Rust 1.95.0,
O3/ThinLTO/one codegen unit/System/unwind, original public clocks and analytical/precision oracles.
The control is the exact qualified `f793f56` runtime. Two rounds reverse reference/candidate order;
each original engine/path retains twenty fresh children after three excluded children. No builds,
tests, samplers or agents overlap timing. The owned isolated overlay is restored afterward.

All 24 memory Import/Prepare/Pipeline controls pass, with **zero repeated gains and zero repeated
regressions** beyond both variants' IQRs. Selected microsecond medians, R1 / R2:

| Path | Reference | Candidate | Reference IQR | Candidate IQR |
| --- | ---: | ---: | ---: | ---: |
| OBJ1 Prepare | 38.8755 / 34.8540 | 39.5205 / 39.5620 | 9.0215 / 11.4795 | 9.86425 / 10.5105 |
| STL1 Import | 81.2290 / 78.5625 | 73.3335 / 77.1875 | 20.45875 / 31.49925 | 28.2600 / 23.3955 |
| Grid128 Import | 10380.5830 / 10539.3335 | 10554.8750 / 10401.8545 | 190.35425 / 314.2400 | 516.4480 / 182.5940 |
| Repeated16384 Prepare | 581.6040 / 581.3535 | 590.4995 / 591.2920 | 18.9055 / 16.53125 | 17.7495 / 21.77075 |

The [48-row paired export](2026-11-15-sole-invocation-owner-paired.csv) retains every path and its
own Assimp observations. Nominal changes do not establish a speedup or a priced wrapper cost.
The candidate executable is 5,698,480 bytes, versus 5,685,200: deleting these source/dependency
layers does not imply a smaller linked executable. Reference SHA-256 is
`d5382dc9807f2d6f0b181b1446380881503fc811cc0dc275e24d9a47875b4f4c`;
candidate is `c6e362690a0059a9562b0c334f758de533e5c794f6dbd4b468c0b6b447b03af8`.

## Complete current-source qualification

The two complete fourteen-case/110-path rounds pass all output/precision oracles. The
[220-row export](2026-11-15-sole-invocation-owner-lanes.csv) records every median and IQR.
Current microsecond medians:

| Path | Baozi R1 / R2 | Assimp R1 / R2 |
| --- | ---: | ---: |
| Grid128 Import, memory | 10428.7710 / 10372.2920 | 7892.4375 / 7800.4795 |
| Grid128 Pipeline, memory | 10559.9790 / 10669.7915 | 8729.7710 / 8692.4165 |
| Repeated16384 Import, memory | 2371.0420 / 2515.3750 | 2387.7505 / 2437.8540 |
| OBJ1 Prepare, file | 40.6040 / 39.1245 | 5.3750 / 5.0415 |
| OBJ1 Prepare, memory | 43.2710 / 41.5625 | 5.8125 / 5.0625 |
| STL1 Import, memory | 80.3335 / 82.8745 | 14.8130 / 14.8750 |
| STL1 Pipeline, memory | 126.0835 / 115.2500 | 35.7080 / 38.8545 |

Paths above 1.2x number 41 / 40; paths above 3x number 4 / 3. The three common 3x breaches are
the two OBJ1 Prepare IO modes and STL1 memory Import. STL1 memory Pipeline is 3.5310 / 2.9662;
its second-round crossing does not become a paired source improvement. The parent's per-path
requirement remains unmet, and the first-use/persistent-cost partition is still incomplete.

The unchanged whole-child Darwin RSS method retains three successful samples per case:

| Case | Baozi median, MiB | Assimp median, MiB | Ratio |
| --- | ---: | ---: | ---: |
| Repeated16384 | 15.265625 | 25.625000 | 0.5957 |
| Grid128 | 24.468750 | 36.281250 | 0.6744 |
| GLB32 | 4.859375 | 2.890625 | 1.6811 |
| PLY F64 neighbors | 3.812500 | 4.265625 | 0.8938 |
| STL1024 | 3.890625 | 2.687500 | 1.4477 |

All five ratios pass. These sequential qualification observations do not attribute process-peak
changes to individual owners or establish an allocation saving.

Behavioral qualification passes 240 Operation tests, 2,880 workspace tests/six existing skips,
145 Assets tests/one skip, nine Scene tests, sixteen fuzz tests and all fuzz binaries. All 29
doctests pass, as do strict workspace/Assets Clippy, four formatting scopes and Rust 1.100
workspace-library Clippy. No production correction was required after the initial source cut.

Twelve offline package consumer configurations build and execute. Independent format tests pass
eight, and glTF conformance passes eight/one existing export-only skip. Ten actual crate archives
contain 438 Rust members with exactly the frozen checkout's member sets and bytes. No package
was published. All 943 frozen verification inputs remain unchanged, with the deleted raw module
absent. The bounded independent review reports no constructible correctness regression.

Machine-local `sole-invocation-*` artifacts under `target/review/format-depth-execution/` retain
the source freeze, same-path manifests, ordinary binaries, paired/full/RSS reports, exact lock
verification, behavioral receipt and actual archive verification. The worker/ordering memos
are under `.git/baozi-review/format-depth-execution/`. Current architecture is recorded in ADR 0044.
