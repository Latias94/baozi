# Keep actual shared storage counters and ordinary ownership

Base is `5ee44e2`. Its preceding payload-release cut is fully checked and measured with no
separated elapsed-time gain. The actual payload and account-path source reads find no production
need for arbitrary hidden owning-T/builder-escape quarantine. Real extension callbacks retain their
separate boundaries. The user authorizes removing unnecessary account and terminal protocols.

## Account and Construction

Keep the original account identity, shared factory/account limits and six current/peak/cumulative
byte/allocation counters. Physical admission checks actual additions and limits under one counter
lock, immediately attaches a single-use rollback owner, then unlocks before allocation, building,
callbacks and reference-count operations. Unused admission rolls back; binding transfers its same
charge into the actual owner. Existing final-owner extraction preserves storage/header destruction
before physical refund and then operation attribution, independently of Scene/report drop order.

Delete application poison, first-event evidence, event ordinal/count/exactness/domain, cumulative
account actions/owners, preflight/action capabilities and account-locked numerical completion.
Snapshots contain only actual resource counters. Add no replacement health bit, fault latch,
fault-evidence type, proof trait or compatibility alias. Immutable handle cloning creates no
backing admission and uses no account health/event lock; actual same-account/source/allocation
membership checks remain.

Private counter critical sections invoke no user callback. They use native mutex/invariant
semantics: unexpected mutex poisoning fails internally. Release computes both checked subtractions
before updating either and disarms its exact lease before attempting release, preventing Drop retry.
Counter corruption is an internal programming error. Expected limit, checked-addition and allocation
failures remain typed resource rejections. No arbitrary panic or allocator UB recovery is claimed.

Hidden adapters explicitly support closed concrete builders that keep partial arrays and handles
locally owned. On Err/unwind, those locals end before unused root admission rolls back. A caught
builder panic remains a sticky local `BuilderPanicked`, with actual completed work preserved;
it does not retain a known unused root charge or quarantine sibling Scenes. Independently live
child allocations retain their own physical owners and charges. Arbitrary owning payload or unbound
allocation escape has no supported quarantine contract.

## Local Completion and Consumers

`StoreCompletionError<D>` replaces the old nongeneric preparation/containment wrappers. Its only
cases are `PublicationIdExhausted` and the original `Ledger(LedgerCause<D>)`. Core uses the actual
generic D; Import/Postprocess preserve their own typed dimensions. Import's public completion
failure and facade conversion retain the original `source()` chain, replacing static containment
codes. No terminal counter snapshot is fabricated when completion cannot qualify one.

Generation-source unwind performs ordinary private-candidate cleanup. Fixed identity exhaustion
rejects locally without wrapping/reusing an ID. Numerical completion/residue errors preserve their
actual local Ledger cause without mutating the physical account. The common ledger still ends
before returned weak-attribution owners are exposed. Final control, first-trusted cause precedence,
Validate/DraftBuilt, zero publication on rejection, exact source identities and original-Scene
preservation remain. New tests exercise cleanup followed by a real same-account operation, not
nominal health getters.

The current ADR0044 is rewritten around this smaller model. Current Core/edit/import/operation
descriptions and onboarding follow the actual APIs. Historical reports and explicit amendment
history retain their old source descriptions; they do not authorize current compatibility branches.

## Verification

The Operation library check and complete all-target/all-feature workspace check pass. The first
full workspace nextest run passes all 2,922 tests, with six existing skips, using `--no-fail-fast`
(run `f3695593-5163-4138-961b-785b9b5b3f12`). All 30 doctests pass. All twelve maintained gates
pass: strict workspace and consumer Clippy; assets 142 with one existing skip; scene nine, including
the independent format; fuzz library 16 and all fuzz binary checks; both formatting checks; and
the actual offline archive consumer rehearsal. The latter builds ten archives and runs the eight
independent-format acceptance cases against their extracted sources. All 632 frozen source hashes
still match after verification.

The bounded source review identifies no concrete implementation finding in admission, rollback,
final-owner extraction and physical-before-logical release. Generation-unwind and local-completion
regressions assert real same-account continuation, exact typed causes, unchanged source Scenes and
actual counter restoration. These source and correctness checks establish no performance conclusion.

The next ordinary reference is `canonical-payload-release-baozi-probe`, SHA-256
`16b196a78196a968e7f8eadafec739e82017bbcc27ff23d59f35adb8745cb708`. Preserve the identical absolute
isolated source path, original complete outputs/clocks/corpus/F32/F64 precision controls and fresh
children. Report actual medians, before/after deltas and IQRs. The overall1.2x goal remains active.

The normal release candidate is `ordinary-physical-account-baozi-probe`, SHA-256
`a80a3b80aaae771a999053af5ee6055a1380377c763d1fbd0d89735abcad7362`.
The same-path affected comparison and complete final-source qualification are recorded below.

## Same-path affected comparison

Both releases use the identical absolute build source path, Rust 1.95.0 release O3/ThinLTO/one
codegen unit/System allocator/unwind, the original complete clocks and output, the same corpus and
F32/F64 precision controls. Each lane retains 20 fresh children after three excluded warmups; the
second round reverses candidate/reference order. Cargo, tests and other samplers do not overlap.
Every semantic/precision observation passes.

There are zero repeated gains and zero repeated regressions exceeding both sides' IQRs in both
rounds. This is a smaller ownership contract and more precise local completion error, with no
established elapsed-time improvement. The [110-row affected export](2026-11-12-ordinary-physical-account-memory-lanes.csv)
preserves all medians, IQRs and deltas. Times below are microseconds:

| Case and stage | R1 reference → candidate (delta) | R2 reference → candidate (delta) | Assimp R1 / R2 | Candidate / Assimp R1 / R2 |
| --- | ---: | ---: | ---: | ---: |
| obj-repeated-16384 import | 2909.438 → 2906.021 (-3.417) | 2918.688 → 2922.334 (+3.646) | 2572.959 / 2579.854 | 1.129x / 1.133x |
| obj-grid-128 import | 14390.083 → 14405.646 (+15.563) | 14378.500 → 14308.750 (-69.750) | 7653.542 / 7600.229 | 1.882x / 1.883x |
| obj-grid-128 extract | 848.480 → 836.895 (-11.584) | 845.375 → 841.417 (-3.958) | 564.000 / 545.730 | 1.484x / 1.542x |
| gltf-shared-32 import | 533.645 → 569.729 (+36.084) | 548.583 → 517.625 (-30.959) | 161.604 / 165.938 | 3.525x / 3.119x |
| stl-repeated-1 import | 113.375 → 109.188 (-4.188) | 111.979 → 139.062 (+27.084) | 16.438 / 19.645 | 6.643x / 7.079x |
| obj-repeated-1 prepare | 60.230 → 61.791 (+1.562) | 62.791 → 61.459 (-1.333) | 5.688 / 5.438 | 10.864x / 11.302x |

## Complete final-source qualification

Both complete 110-path rounds pass every original semantic and precision check. Paths above 1.2x
are 70/110 and 65/110, with 65 repeated. These are independent complete campaigns,
not matched causal evidence against the preceding source. The 1.2x timing target is unmet. The
[220-row full export](2026-11-12-ordinary-physical-account-full-lanes.csv) retains all absolute medians
and IQRs. Representative memory medians, microseconds:

| Case and stage | R1 Baozi / Assimp | R2 Baozi / Assimp | R1 / R2 ratio |
| --- | ---: | ---: | ---: |
| obj-repeated-16384 import | 2898.188 / 2599.792 | 2842.146 / 2548.854 | 1.115x / 1.115x |
| obj-grid-128 import | 14249.084 / 7644.958 | 14369.376 / 7709.875 | 1.864x / 1.864x |
| obj-grid-128 extract | 837.125 / 540.083 | 842.000 / 539.271 | 1.550x / 1.561x |
| gltf-shared-32 import | 550.667 / 161.458 | 496.521 / 147.292 | 3.411x / 3.371x |
| stl-repeated-1 import | 132.542 / 18.166 | 97.688 / 15.042 | 7.296x / 6.494x |
| obj-repeated-1 prepare | 58.812 / 5.229 | 58.605 / 5.333 | 11.246x / 10.988x |

Five separate Darwin whole-child RSS medians retain the original three-child method and all pass
the independent 3x memory bound. They include the process, not just heap or logical retained bytes.
No two-round matched memory improvement is claimed. Whole-child bytes:

| Case | Baozi | Assimp | Ratio |
| --- | ---: | ---: | ---: |
| obj-repeated-16384 | 16,302,080 | 26,869,760 | 0.607x |
| obj-grid-128 | 25,362,432 | 38,010,880 | 0.667x |
| gltf-shared-32 | 5,668,864 | 3,047,424 | 1.860x |
| ply-f64-neighbors | 4,145,152 | 4,456,448 | 0.930x |
| stl-repeated-1024 | 4,456,448 | 2,818,048 | 1.581x |

The current source hashes match the qualified candidate. All local verification, build, comparison
and complete-qualification receipts use `ordinary-physical-account-*` under
`target/review/format-depth-execution/`. The working source has no replacement application fault
latch, account-health protocol or compatibility alias. The runtime goal remains open.

## Next locating step

Current source reads identify a duplicated temporary detection candidate vector and a separate
native default-source representation opportunity. Neither has a measured latency claim. Before
another architecture cut, attribute current import startup, parser/authoring, concrete domain writers
and remaining relations on this qualified source. Preserve original outputs and use diagnostic
clocks only for attribution, never as ordinary release performance. Do not reopen the rejected
short-line batching, geometry-copy chunk, full-LTO or priced empty-header variants.
