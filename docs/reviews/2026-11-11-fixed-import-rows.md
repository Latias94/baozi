# Fixed Import rows on the original operation

This implements S2 of the
[ordinary Scene session plan](../plans/2026-11-11-1800-refactor-ordinary-scene-session-plan.md).
Its runtime reference is S4, commit `47a0786`. The comparison reference remains Assimp 6.0.6,
`a79ff6bbce54d3e01186a918dc6374ed55317426`. Checked construction, finite edit migration and final
acceptance remain open.

## Representation and removed code

Import now instantiates the existing executor with `ImportLedgerPhase` and `ImportDimension`.
Its runtime `StoreKeyDomain`, catalog registration, vocabulary translation, sparse Store-key
membership and terminal row projection are deleted. The same coordinator, ledger, work kernel,
control state, physical account and reservation algorithms remain authoritative. There is no
alternate accounting backend or legacy retry.

The actual admitted `RetainedStorage<LedgerSnapshot<ImportLedgerPhase, ImportDimension>>` moves
into `ImportLedgerSnapshot`. Queries read its original immutable rows. Snapshot backing receives
physical coverage under `OutcomeFinalization / ScratchBytes` before callbacks. The synthetic
`LedgerStorage` and `ScenePublications` dimensions disappear. Publication count comes from the
actual completed Scene's 0/1 result; `CanonicalOutputBytes` retains real live/peak attribution,
without treating an output count as committed bytes.

The execution, reservation and runtime-error views propagate their label types, including Core
construction rejection. Scene tables, candidates and published Scenes remain independent of
accounting labels. A closed private capability coerces the existing ledger's `Arc`/`Weak` without
allocating another owner, header or ledger. Typed reservations and this physical attribution
capability use the same checked classification and release arithmetic. Payload destruction still
precedes attribution release, pre-finish rollback remains effective, and completed outputs retain
only weak rollback edges. The private capability explicitly preserves the original mutex owner's
`RefUnwindSafe` property.

Finite edit/postprocess consumers still instantiate the same executor with Store labels until S5.
Their remaining retained entry points keep real domain checks. Common execution checks actual
ledger membership and original reservation identity. Invalid storage labels fail before polling
or admission, with phase checked before dimension. The now-unused direct `StoreLedgerEvidence`
variant and its constructor are deleted. ADRs 0044–0047 describe the implemented boundaries.

## Verification and corrected failures

Rust 1.95.0, normal build/test parallelism, one Cargo activity at a time:

| Check | Result |
| --- | --- |
| Workspace all-features nextest | 3,695 passed; 6 existing skips |
| Workspace all-features doctests | 78 passed |
| Workspace all-targets/all-features Clippy, `-D warnings` | Passed |
| Workspace cargo fmt | Passed |
| Assets public consumer, all features | 142 passed; 1 existing skip |
| Scene public consumer, including independent format | 9 passed |
| Fuzz library and every fuzz binary compilation | 16 passed; binaries passed |

The integrated passing run is `01c0b64c-5fdd-4812-9bff-a473cbb960a8`. An earlier full run passed
3,691 of 3,695 tests. It caught one actual ordering regression: ordinary storage checked an invalid
dimension before an invalid phase. Checking the original ledger's labels restores phase-first
failure before work, polling or allocation. Two old foreign-domain assertions now expect the
actual typed unknown-label error. The other failures were migrated assertions: canonical-byte
observations now assert real peak/current/committed bytes and actual Scene publication separately;
the glTF exact Scratch denial uses that dimension's frontier, excluding the two primary bytes
present only in the aggregate peak. Exact dimension/value/limit, no allocation or ordinal transfer,
and original failure before later cancellation remain asserted.

The 33 direct/Validate/cancellation/output-boundary tests pass. Their initial failure was a new
1,024-node fixture without roots; supplying its actual roots corrected the fixture without
changing production validation. The first strict Clippy run found an always-`Ok` invocation-context
helper. Removing its meaningless `Result` passed strict workspace Clippy and subsequent independent
consumers. Those checks followed the complete workspace run; the suite was not mechanically
repeated for this pure helper simplification.

A final compile-time assertion reproduced E0277 for both physical storage types after label
erasure lost `RefUnwindSafe`. Preserving that marker on the closed capability fixed it; the existing
shared physical-lifetime test, strict all-target/all-feature Operation Clippy and fmt then passed.
This adds no runtime check. Two bounded read-only audits of numerical completion and physical
attribution found no additional actionable defects; those audits do not replace the actual failing
and passing test evidence above.

Machine-local receipts under `target/review/format-depth-execution/` are
`fixed-rows-final-verification-2.json`, `fixed-rows-unwind-traits-red.log` and
`fixed-rows-unwind-traits-green.json`. The bounded review reports are
`.git/baozi-review/format-depth-execution/fixed-rows-{numeric,physical}-review.md`.

## Ordinary performance

The affected comparison uses two rounds of all 55 existing memory endpoints, alternating reference
and candidate order. Each endpoint/engine uses three warmups and twenty fresh retained children.
The corpus, precision/semantic checks, Assimp f32/f64 binaries, build-source path and release profile
are unchanged. Builds, tests and collection do not overlap.

The first S2 binary, `023ac249ea5a219dcb7bfc445b4116e8103ccea6fe3aa803317fb2414117c68c`, passed
all semantic/precision checks but had zero repeated gains and four repeated OBJ regressions.
Repeated-16,384 import changed from 3,841.063 to 4,112.604 us and from 3,809.772 to 4,136.334 us;
grid-128 import changed from 18,801.542 to 20,053.563 us and from 18,637.500 to 20,105.959 us.
Both corresponding pipeline endpoints also regressed. Every listed delta exceeds both binaries'
IQRs in its round. The first result therefore does not qualify S2 for performance acceptance.

The first causal contrast restores the existing kernel's indexed service admission: generic
execution forwards caller-provided hints, and Import supplies its actual zero-based enum position.
The original kernel still checks each hint against the actual label and falls back to lookup for
sparse or wrong hints. S2 had replaced every hint with `usize::MAX`, causing a binary search on
each parser service admission. OBJ calls that boundary repeatedly for records, attributes and
mesh construction. This contrast adds no catalog, trait, mode, owner or second arithmetic path.
The affected Operation/Import/OBJ all-features run passed 1,743 tests
(`a27039e5-3521-41e7-96c4-9f62dc24d582`) before collection. The final strict workspace Clippy and
fmt receipts follow that narrow change.

The final indexed candidate, compared afresh with S4 in both orders, has **zero repeated gains
and zero repeated regressions**. A repeated change requires the same direction and a delta larger
than both Baozi binaries' IQRs in each round. The four earlier OBJ regressions do not reproduce.
This supports restoring indexed admission; it does not qualify S2 as a latency improvement.
Medians are microseconds:

| Memory endpoint | S4 -> final S2, round 1 | S4 -> final S2, round 2 |
| --- | ---: | ---: |
| OBJ repeated 16,384, import | 3,838.438 -> 3,785.604 | 3,852.396 -> 3,844.292 |
| OBJ grid 128, import | 18,728.521 -> 18,503.084 | 18,810.875 -> 18,444.541 |
| One-facet STL, import | 172.500 -> 173.833 | 175.500 -> 164.000 |
| Shared GLB32, import | 660.875 -> 642.354 | 659.042 -> 633.396 |

The candidate still exceeds 3x Assimp in **23/55 endpoints in round 1 and 22/55 in round 2**.
One-facet STL import remains 9.16x / 8.97x; shared GLB32 import remains 4.39x / 4.43x. S1's
inherited one-face OBJ extraction issue is also unresolved: final S2 is 2.792 / 3.000 us,
or 3.83x / 3.79x. Its contemporaneous change from S4 is within the measured dispersion.

| Binary | SHA-256 |
| --- | --- |
| S4 reference, `resource-observations-baozi-probe` | `556227f6b71f53ef2b8486f48dbdab0a5bf37445e0dcce2d2cec92561098673b` |
| Final S2, `fixed-rows-indexed-baozi-probe` | `cfcaca865a7719174382b9db413b658dc2fbfe6f512eba1dc6b1808dd06bbdc1` |

Both candidates use Rust 1.95.0, opt-level 3, thin LTO, one codegen unit, the system allocator and
unwind. The build verifies all 1,671 actual source inputs before and after compilation and restores
the isolated source's original 1,666-input baseline. It never rolls back the main tree. All four
final campaigns pass every endpoint's semantic/precision checks and all twenty measured children
for each engine.

The [complete final subset export](2026-11-11-fixed-import-memory-lanes.csv) contains all 55
endpoints, both medians, IQRs and Assimp ratios in each round. Machine-local `fixed-rows-*` artifacts
retain the failed initial comparison; separate `fixed-rows-indexed-*` artifacts retain the final
build manifest, full source hashes, candidate patch, summary and four campaign reports. Their
identities are not interchangeable. No new full 110-endpoint or RSS campaign ran for S2. S3/S5 and
both complete timing rounds plus five same-method Darwin RSS comparisons remain required.
