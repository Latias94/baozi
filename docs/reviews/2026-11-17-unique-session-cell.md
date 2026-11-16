# Retire the unique session cell performance candidate

Replacing the actual one-element Import session vector with one fallibly
allocated unique value produces **zero qualifying repeated gains and zero
qualifying repeated regressions** in two reversed sixteen-path comparisons.
The original model/precision oracles pass. Retire the candidate; no production
source, dependency, lockfile or allocation-hook change is integrated.

The [current complete qualification](2026-11-17-confirmed-detection-qualification.md)
and its unmet timing target remain attached to runtime `4491346b`. This follows
the [whole-survey counterfactual](2026-11-17-geometry-survey-counterfactual.md),
which also did not select a performance repair.

## Concrete current execution question

The [current original STL trace](2026-11-17-confirmed-detection-stl-attribution.md)
observes real `AccountedVec<ImportStoreSessionData>` and `Vec<ImportStoreSessionData>`
destructor PCs in two distinct faulted main code pages. Their self instruction
counts are 69 and 62. The normal terminal path has already popped the only
state value before destroying its vector backing. This motivates testing the
actual single-value ownership requirement instead of retaining general vector
growth, indexing, pop and empty element-drop machinery. It does not price the
two code pages or prove that the storage representation is slow.

One isolated candidate changes Import's session cell to the already locked
workspace `triomphe::UniqueArc<ImportStoreSessionData>`. The state never becomes
shared. Keep the same original operation, pending Scene, importer boundary,
submission rejection and terminal control. Admit the actual header/value layout
before allocation, retain the original ScratchBytes reservation, and order
fields so value/backing destruction precedes that reservation's release.
Consuming extraction uses the library's safe `UniqueArc::into_inner`, which
moves out the single value and frees its containing allocation before final
control/publication. There is no additional ledger, local allocator or unsafe
code in Baozi.

The inspected locked `triomphe` 0.1.17 implementation represents `UniqueArc<T>`
as one uniquely owned `Arc<T>`, with Box-like Send/Sync bounds, fallible
construction, mutable dereference and consuming extraction. Its actual allocation
layout has an atomic count followed by T. Import adds a direct dependency edge
to this existing package; no package or version is added. Three relevant isolated
lock entries change. An existing allocation-failure hook becomes crate-visible
for the same real allocation; no hook or test framework is introduced.

Actual layout admission replaces the vector element envelope, so this is not a
claim of byte-policy identity. Genuine budget, stack, trait and lifetime tests
would be required before production adoption. Those broader tests are not run
for this retired candidate, and the successful model oracles do not substitute
for them.

## Same-path build and complete endpoint price

Production source remains `4491346be9d4f9e0c01a253a03aab710bf8697c6`;
documentation HEAD at candidate entry is
`6c12722d6a7bab8fc9452fb10df294fc5e13e6e1`. Reference is the exact current
normal executable `0041225c40aa39b9f3408a5943a11aeb5830d9ca65ec47b797d81bdf050a7876`,
5,409,024 bytes. Eight isolated paths comprise three session Rust files, the
existing allocation hook's visibility, the Import manifest and three lockfiles.

The first release compile fails with E0614: a mechanical field conversion leaves
`&*self.storage.pending` instead of `&self.storage.pending`. Preserve its actual
compiler diagnostics and exact isolated restoration. Fix that one borrow, then
the release build succeeds with the unchanged Rust 1.95.0 / O3 / ThinLTO / CGU1 /
System / unwind recipe, same absolute isolated source path and root target.
Candidate SHA-256 is `5823c920ea6dfb385059d828bf700d00e988ead9b71827bdab1d00ad53a87e66`,
5,392,096 bytes. No instruction, page or latency saving follows from file size.

Verify the eight candidate input differences against their private draft. Restore
all 1,011 original isolated input hashes before collection; verify all 1,068
distinct ordinary/qualification production inputs remain unchanged. All agents,
builds, tests and recorders are closed. Collect the eight original cases' Import
and Pipeline memory endpoints, twenty retained fresh children per engine/path
after three excluded warmups. Use the original fields, normal policy, clocks,
billion-unit allowance and Assimp 6.0.6 F32/F64 controls. Run reference then
candidate, followed by candidate then reference. All four sixteen-path collections
complete and all original analytic/precision oracles pass. Recheck the source
and binary identities afterward.

The [32-row paired export](2026-11-17-unique-session-cell.csv) contains every
median, IQR and each collection's own Assimp values. Selected memory Import
medians follow in microseconds, rounds one / two.

| Endpoint | Current vector reference us | Unique value us | Assimp with unique value us |
| --- | ---: | ---: | ---: |
| OBJ1 | 118.8745 / 113.6875 | 113.5625 / 107.7295 | 748.3750 / 785.2500 |
| STL1 | 59.5830 / 63.0215 | 57.6460 / 64.7500 | 14.7705 / 15.1670 |
| GLB32 | 290.8750 / 300.4375 | 310.1880 / 295.5415 | 169.3540 / 163.6665 |
| Grid128 | 10,320.3955 / 10,132.5415 | 10,185.8335 / 10,152.6665 | 7,772.9165 / 7,800.0835 |

The declared screen requires a repeated direction, at least one microsecond and
a difference beyond both variants' IQRs in both rounds. No path passes in either
direction. STL1 Import changes direction; reference IQRs are 18.31225 / 20.563 us,
candidate IQRs 20.79125 / 29.88575 us. Nominal OBJ1 Import reductions remain within
large IQRs. IQR describes spread; this is not an equivalence proof or evidence
that singleton ownership costs nothing.

No candidate native capture or broader integration follows the failed ordinary
price gate. In particular, this experiment does not establish that either
observed destructor code page disappeared. Keep that unresolved distinction
separate from the negative endpoint result. The unique-value draft remains
only as machine-local experimental evidence; current production continues to
use its original accounted session vector. The first compile failure, successful
build, eight-path inputs, exact restoration, complete raw observations and
retirement decision use `unique-session-cell-20261117-*` under the existing
local review directory. The parent goal remains active and unfinished.
