# Reject the complete-inner retained-owner rewrite

The complete mandatory-inner rewrite is rejected after measurement. It passes the full semantic
qualification, but two reversed complete 110-path comparisons show **zero repeated gains and twelve
repeated regressions**. The regressions are all in `prepare` and cluster across small OBJ, glTF, STL
and PLY inputs. The previous source remains the accepted runtime; no partial version of this rewrite
is retained.

## What was tested

The source change removed the unarmed retained and Account inner states, the arm transitions, the
`FinalOwnerInnerDrop` callback trait and the inline `RetainedStorage` custom destructor. Complete
payload/state fields precede their physical/factory leases, so ordinary field drop preserves the
payload-before-refund order. The outer shared `Option<Arc<_>>`, once-only take, atomic last-owner
election and `UniqueArc::into_inner` header extraction stayed intact. Staging admission, shrink,
disarm, pending rollback, logical attribution and allocator-failure injection stayed in place.

The implementation passed Operation 258/258, workspace all-feature nextest, doctests, assets
145/one existing skip, Scene 9, fuzz 16, fuzz-bin checks, Rust 1.95 strict workspace Clippy,
Rust 1.100 library Clippy, Rust 1.100 Operation 258, independent stable Scene, formatting and
offline package rehearsal. An adversarial static review found no P1/P2 semantic issue. Those checks
establish behavior; they do not override the timing result below.

The current candidate release executable is
`ace113e30a7ed5d8c603bfde27c92a8a254118ca6c6bc29d399f21212a15f1bf` (5,872,496 bytes), built with
Rust 1.95/O3/ThinLTO/one codegen unit/System/unwind. The reference is the accepted required-crosses
executable `319d4f839caae5235bb91332fc6e8fce6b949ffa02c94c88a953f40f1557c00a`. All 610 release
inputs, original corpus, endpoints, clocks, output checks and pinned Assimp 6.0.6 controls stayed
fixed. Each round used twenty fresh children per engine/path after three excluded warmups and
reversed Baozi order.

## Measured regressions

Values are microseconds, reference / candidate, round one / round two. Each row separates beyond
both variants' IQRs in both rounds.

| Path | Reference | Candidate | Candidate minus reference |
| --- | ---: | ---: | ---: |
| `obj-grid-32/prepare/file` | 0.791 / 0.834 | 1.354 / 1.500 | +0.563 / +0.666 |
| `obj-grid-32/prepare/memory` | 0.729 / 0.626 | 1.480 / 1.438 | +0.751 / +0.812 |
| `obj-grid-128/prepare/file` | 0.917 / 0.896 | 1.708 / 1.646 | +0.792 / +0.750 |
| `obj-grid-128/prepare/memory` | 0.959 / 0.875 | 1.625 / 1.604 | +0.667 / +0.730 |
| `gltf-shared-1/prepare/memory` | 0.563 / 0.708 | 1.063 / 1.188 | +0.500 / +0.480 |
| `gltf-shared-8/prepare/file` | 0.646 / 0.500 | 1.313 / 1.438 | +0.667 / +0.938 |
| `gltf-shared-32/prepare/memory` | 0.750 / 0.646 | 1.480 / 1.458 | +0.730 / +0.813 |
| `stl-repeated-1/prepare/file` | 0.459 / 0.583 | 1.188 / 1.251 | +0.729 / +0.668 |
| `stl-repeated-1024/prepare/file` | 0.459 / 0.521 | 1.271 / 1.063 | +0.812 / +0.542 |
| `stl-repeated-1024/prepare/memory` | 0.459 / 0.583 | 1.167 / 1.313 | +0.709 / +0.730 |
| `ply-triangle-1/prepare/memory` | 0.541 / 0.480 | 1.188 / 1.209 | +0.647 / +0.729 |
| `ply-f64-neighbors/prepare/file` | 0.500 / 0.500 | 1.375 / 1.125 | +0.875 / +0.625 |

No path has a repeated gain. The candidate has 58/56 paths above 1.2x in the two rounds and
22/20 above 3x; the reference had 52/50 above 1.2x and 17/17 above 3x. The rewrite therefore
makes the aggregate parity count worse while removing no measured hot cost.

The five whole-child Darwin RSS medians remain below 3x:

| Input | Baozi bytes | Assimp bytes | Ratio |
| --- | ---: | ---: | ---: |
| `obj-repeated-16384` | 16,089,088 | 26,869,760 | 0.5988 |
| `obj-grid-128` | 25,247,744 | 38,043,648 | 0.6637 |
| `gltf-shared-32` | 5,259,264 | 3,047,424 | 1.7258 |
| `ply-f64-neighbors` | 4,063,232 | 4,440,064 | 0.9151 |
| `stl-repeated-1024` | 4,341,760 | 2,818,048 | 1.5407 |

RSS does not rescue the rewrite: it measures whole-process lifetime and does not show that the
prepare path is faster or that the retained-owner representation is a good tradeoff.

## Root-cause boundary

The A/B source identity is strong: the candidate differs from the reference in the retained-owner
implementation, and the regressions are concentrated in the preparation path that constructs and
retains typed scene storage. The candidate executable is 181,776 bytes smaller, so this is not a
simple “more code is slower” explanation. A bounded linked read shows that every instantiated
`RetainedStorageLease::try_bind_shared` body changes shape: representative reference bodies are
520/552/660/692/712/1,016 bytes while candidate bodies are 280/308/328/364/368/384/444/488 bytes.
`PhysicalStorageAccountFactory::try_create_account` changes from about 1,124 to 704 bytes in the
same symbol-address comparison. The rewrite changes the generated ownership/layout and cleanup
code across the shared construction boundary. The exact dynamic cost cannot be assigned to one
instruction from these linked sizes; no sampling result is used to overstate it.

This is enough to identify the root class: the RAII representation and its generated construction/drop
path regress the hot small preparation workload. It is not evidence that Rust is slower than C++,
that missing threads or async work caused the gap, or that the parser formats need separate fixes.
A local patch to keep only one half of the old/new representation would recreate the two-phase state
or add a second owner type; it has no measured justification and would violate the simplification's
purpose. Reject the whole candidate instead of layering a compatibility carrier around it.

The complete raw summaries, four collector reports, RSS report, source manifest, build manifest and
paired CSV remain under the machine-local `target/review/format-depth-execution/mandatory-inner-owner-*`
paths. The tracked [paired rows](2026-11-13-mandatory-inner-owner-lanes.csv) preserve every median,
IQR, Assimp value and decision bit. No new RSS run or second partial variant is warranted after this
rejection.
