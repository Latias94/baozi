# Release concrete canonical payloads normally

Base is `ee35e05` (runtime `006793b`). The retained payload inventory finds private numeric,
string, table and Baozi-owned handles at actual Core/Import/Postprocess consumers. Real user
destructors belong to control, readers and format-evidence producers with separate disposal
boundaries. The user authorizes withdrawing unused prerelease integration contracts.

## Contract and implementation

Hidden cross-crate generics remain visible Rust integration surfaces, but they support concrete
host-owned storage rather than arbitrary owning plugins. Explicitly withdraw their arbitrary-T
destructor quarantine contract. No no-panic marker, unsafe assertion, compatibility route,
destructor-analysis script or new storage abstraction is introduced.

Remove the retained payload's `catch_unwind(drop(value))`, payload-derived poison observation,
`StorageReleaseUnverified` outcome and its public reason variant. The actual physical counter
release is a concrete lock/checked-subtraction/update routine with no payload callback; remove its
generic outer unwind catch too. Ordinary payload destruction precedes physical release and then
operation attribution. Collapse the two remaining identical release-outcome enums into one.

Keep the original account identity, actual shared byte/allocation limits, checked admission and
release, recoverable allocator/header failures, same final-owner/header extraction, cross-thread
last-owner behavior and both Scene drop orders. Genuine counter-release failure remains typed and
keeps its original lease/attribution. Unresolved construction and terminal ownership remain separate
premises for a later account cut. Real extension invocation/destructor handling is unchanged at
its owning boundaries, including original cause/control precedence.

Retire tests whose complete premise is arbitrary retained payload Drop panic. Existing coverage
keeps storage-before-refund, ordinary host unwind, exact shared budgets, cross-thread final owner,
source/account identity and allocation failure. Failure assertions now use actual checked-counter
underflow rather than fabricating a destructor failure. Remove the now-unconstructed public
`RetainedStorageReleaseUnverified` reason and all callers; no obsolete alias survives.

## Verification and measurement

The first integrated workspace run passes2,920/2,920 with six skips (run
`c362ada6-4639-4450-9e9c-151c066152b5`). Four tests disappear because they exclusively exercise
the withdrawn arbitrary-payload destructor contract. A removed Import-only synthetic drop fixture
leaves an unused import, which is removed. During initial compilation, the parent also collapses
two identical remaining release-result enums; final strict lint and an Operation-focused nextest
run will validate that pure forwarding simplification. Thirty doctests, strict workspace/consumer Clippy, assets142/1skip, scene9, fuzz16/allbins,
formatting and the offline archive consumer rehearsal also pass. All twelve maintained gates pass.
The final Operation-focused run passes257/257 on the simplified enum forwarding. Its subsequent
normal release comparison has zero separated repeated gains/losses; no elapsed-time improvement is
established. Complete qualification follows below.

Use `source-borrowed-text-baozi-probe` as the ordinary same-path reference, SHA-256
`6642e11fb71d5a18c772f70ca40ef1dc300aa165a5abe56ee57562159ce0f4b6`. Preserve original complete
clocks, outputs, corpus, F32/F64/precision and fresh-child method. This is a structural deletion;
any timing claim requires the actual affected comparison. The overall1.2x goal remains active.


## Ordinary affected comparison

Candidate is `canonical-payload-release-baozi-probe`, SHA-256
`16b196a78196a968e7f8eadafec739e82017bbcc27ff23d59f35adb8745cb708`.
Both use the identical absolute source path, release O3/ThinLTO/codegen-one/System/unwind,
complete original corpus/output/clocks, F32/F64 precision controls and20fresh children after
three excluded warmups. Order reverses in round two; Cargo/tests/other samplers do not overlap.
All semantic and precision observations pass. There are zero repeated gains and zero repeated
losses separated by both sides' IQRs. Retain this smaller concrete ownership contract with no
elapsed-time improvement claim. The [110-row affected export](2026-11-12-canonical-payload-release-memory-lanes.csv)
preserves medians, IQRs and deltas. Values below are microseconds:

| Case and stage | R1 reference → candidate (delta) | R2 reference → candidate (delta) | Candidate / Assimp R1 / R2 |
| --- | ---: | ---: | ---: |
| obj-repeated-16384 import | 2929.375 → 2869.646 (-59.729) | 2877.500 → 2831.625 (-45.875) | 1.126x / 1.135x |
| obj-grid-128 import | 14988.417 → 14773.666 (-214.750) | 14559.938 → 14623.938 (+64.000) | 1.872x / 1.901x |
| obj-grid-128 extract | 856.125 → 849.021 (-7.104) | 846.958 → 853.042 (+6.083) | 1.545x / 1.563x |
| gltf-shared-32 import | 505.688 → 545.812 (+40.125) | 504.521 → 533.854 (+29.333) | 3.315x / 3.445x |
| stl-repeated-1 import | 130.375 → 125.000 (-5.375) | 120.709 → 129.896 (+9.188) | 6.913x / 7.641x |
| obj-repeated-1 prepare | 57.395 → 58.249 (+0.854) | 59.375 → 59.333 (-0.042) | 10.512x / 11.081x |

## Complete final-source qualification

Both complete110 rounds pass every original semantic/precision check. Paths above1.2x are68/110
and66/110, with65 repeated. These independent complete campaigns are absolute qualification, not
matched causal evidence against another source. The goal remains open. The
[220-row complete export](2026-11-12-canonical-payload-release-full-lanes.csv) retains all110
paths per round. Representative memory medians, microseconds:

| Case and stage | R1 Baozi / Assimp | R2 Baozi / Assimp | R1 / R2 ratio |
| --- | ---: | ---: | ---: |
| obj-repeated-16384 import | 2843.854 / 2537.396 | 2877.896 / 2516.896 | 1.121x / 1.143x |
| obj-grid-128 import | 14366.709 / 7615.270 | 14504.354 / 7680.104 | 1.887x / 1.889x |
| obj-grid-128 extract | 837.396 / 522.208 | 840.125 / 526.812 | 1.604x / 1.595x |
| gltf-shared-32 import | 519.042 / 159.292 | 514.292 / 158.270 | 3.258x / 3.249x |
| stl-repeated-1 import | 120.249 / 18.521 | 125.896 / 19.125 | 6.493x / 6.583x |
| obj-repeated-1 prepare | 63.500 / 5.833 | 61.771 / 5.604 | 10.885x / 11.023x |

Five separate Darwin whole-child RSS medians keep the original three-child method and pass the
independent3x memory bound. These values are charged neither as logical bytes nor as heap-only
memory. Actual whole-child bytes:

| Case | Baozi | Assimp | Ratio |
| --- | ---: | ---: | ---: |
| obj-repeated-16384 | 16,351,232 | 26,869,760 | 0.609x |
| obj-grid-128 | 25,395,200 | 38,043,648 | 0.668x |
| gltf-shared-32 | 5,685,248 | 3,063,808 | 1.856x |
| ply-f64-neighbors | 4,243,456 | 4,440,064 | 0.956x |
| stl-repeated-1024 | 4,554,752 | 2,818,048 | 1.616x |

Actual source hashes still match the qualified candidate. Local receipts use
`canonical-payload-release-*` under `target/review/format-depth-execution/`. No later account
protocol change is included in these timings.

The next coherent cut removes account action/preflight/event-domain quarantine after withdrawing
arbitrary hidden builder escape/generation callback containment. Keep the original shared counters,
actual limits, checked admission, single-use rollback and final-owner release. Parent chooses native
Rust mutex/invariant semantics rather than adding another application fault latch. Expected budget
rejections stay typed; local completion/residue preserves its original Ledger cause. This next cut
is not implemented and has no performance claim.
