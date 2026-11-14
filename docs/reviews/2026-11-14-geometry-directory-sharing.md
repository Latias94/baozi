# Share the unchanged geometry directory during local edits

Status: implementation and final qualification complete. Two ordinary comparisons
establish no repeated timing improvement or regression. The reference is commit
`1d337d0f2ff7205db1f1585cc5f6ad4892ca4fd1`, whose runtime is the accepted
independent-face implementation `7e6c551`.

## Responsibility removed

Adding only a Normal field previously planned and copied every logical-mesh row,
mesh-instance row and applicable geometry name byte. Primitive order, mesh spans,
instance references and existing names were unchanged. Their storage shared one
owner with the primitive and attribute rows that actually change.

`GeometryStorage` now directly holds two existing shared retained owners:
`GeometryDirectory` owns meshes, instances and text; `GeometryFields` owns current
primitive and attribute descriptors. Each descriptor retains its actual complete
numeric or topology payload. The result contains no ancestor geometry root.
No new public authoring API, format branch, dependency or generic owner mechanism
is introduced.

Fresh construction admits the directory and fields envelopes before any numerical
source callback. Their independently owned numeric payloads retain the same
pre-read admission. The two factories count disjoint backing capacities and their
actual headers. Fresh geometry consequently adds one real owner allocation.

Selected edits share the unchanged directory and construct current fields.
Existing field/topology owners still share according to their actual projection
requirements. Space conversion also shares the directory, while identity
conversion shares both chunks. The current action contract is
`typed-scene-preparation-actions/v25`, semantic catalog revision2.
Removed static planning, copy and text actions receive no compatibility charges.

## Text is shared only while its references remain unchanged

Builtin Normal/Tangent generation adds no text. The selected writer preserves
original text offsets and shares their actual owner. The planner uses an explicit
removed-name predicate, covering custom semantic and namespaced tangent
declarations, rather than inferring equality from byte lengths.

Deleting a named declaration rebuilds the real surviving text, custom names,
tangent declarations and mesh-name ranges. Removed bytes are not copied.
Primitive count and order remain fixed; changed attribute ranges and actual
profile-origin/metadata address closure still have to be constructed.

Assimp6.0.6's `GenMeshVertexNormals` changes the normal storage without reconstructing
mesh names, nodes or instances. Its spatial/angle grouping differs from Baozi's
identity/group semantics. This comparison informs the mutation boundary, not an
arithmetic-equivalence or latency claim. Assimp's flat-normal path may split
vertices and rebuild actual vertex fields; it is not universally a normals-only
mutation.

## Final-source request-count evidence

An isolated public caller wraps System allocation with an atomic request counter.
Input/plan creation and complete Scene snapshot capture are outside the counted
calls. Each child performs three complete new imports followed by ordinary
missing-normal preparation, retaining no prior Scene or prepared output.
All output/report owners are destroyed normally.

The reference uses a Git archive of1d337d0. Both treatments use the same driver,
absolute isolated source path, Rust1.95/O3/ThinLTO/one-codegen-unit/System/unwind
and immutable inputs. Eight inputs have five fresh children per treatment.
All120 matched import and prepared Scene snapshot pairs agree. This measures
allocation requests, including reallocations, not process RSS or elapsed time.

The final candidate is rebuilt after the concrete `BuiltGeometry` cleanup and
test migration. Its counting executable is
`e467521402ff5934de6df1339b15eb6793efc1a6f0082d669d14fddd2df4c5a4`,
with860 isolated source inputs. The driver and dependency lock are unchanged.
The earlier transitional candidate and observations remain separate. All five
children agree for every call position, including both complete Scene digests.

Counts are first / second / third complete call:

| Input | Import reference → candidate | Prepare reference → candidate |
| --- | --- | --- |
| OBJ1 | 83/82/82 → 84/83/83 | 18/18/18 → 15/15/15 |
| OBJ16384 | 135/134/134 → 136/135/135 | 19/19/19 → 16/16/16 |
| STL1 and STL1024 | 52/51/51 → 53/52/52 | 0/0/0 → 0/0/0 |
| Authored-normal GLB32 | 444/443/443 → 445/444/444 | 0/0/0 → 0/0/0 |
| PLY triangle | 77/76/76 → 78/77/77 | 18/18/18 → 15/15/15 |
| Nonindexed missing-normal GLB32/1024 | 116/115/115 → 117/116/116 | 17/17/17 → 15/15/15 |

The new import allocation must be priced alongside edit savings. These counts
alone do not establish that the complete pipeline becomes faster. The
[24-row export](2026-11-14-geometry-directory-counts.csv) retains every call
position, both digests, actual preparation actions and ledger peak bytes.
OBJ1 preparation actions decrease61→50 and new operation storage peak
2044→1916bytes; these are ledger observations, not process RSS.

## Ordinary request savings do not establish latency savings

Both ordinary executables use the maintained public consumer and the same
Rust1.95/O3/ThinLTO/one-codegen-unit/System/unwind profile. Each lane has20 fresh
children and three excluded warmups. Two rounds reverse the reference/candidate
order. All original geometry and precision checks pass.

The20 original affected memory lanes cover Import, Prepare, Extract and Pipeline
for OBJ1/16384, STL1/1024 and authored-normal GLB32. None has a repeated gain or
regression exceeding both treatments' IQRs in both rounds. The
[40-row export](2026-11-14-geometry-directory-lanes.csv) retains both absolute
medians, both IQRs and the contemporaneous Assimp controls.

| Original memory lane | Reference us, R1/R2 | Candidate us, R1/R2 | Candidate's Assimp us, R1/R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 42.8125 / 42.8120 | 45.2285 / 44.4790 | 5.4165 / 5.3125 |
| OBJ16384 Pipeline | 3306.8125 / 3327.3540 | 3269.7710 / 3261.8545 | 3358.6250 / 3353.8545 |
| STL1 Import | 79.6665 / 82.0625 | 83.3125 / 89.9795 | 16.6460 / 14.8540 |

A separate supplementary corpus has32/256 distinct named meshes, each containing
one missing-normal nonindexed triangle and sharing the Position accessor. Its
four Prepare/Pipeline lanes also show no repeated qualified gain or regression.
It changes no original14-case input or acceptance gate. The
[eight-row export](2026-11-14-geometry-directory-meshes-lanes.csv) preserves those
observations.

| Supplementary lane | Reference us, R1/R2 | Candidate us, R1/R2 | Candidate's Assimp us, R1/R2 |
| --- | ---: | ---: | ---: |
| Named-mesh GLB256 Prepare | 353.4165 / 357.2505 | 337.7290 / 342.7500 | 43.3955 / 45.0625 |
| Named-mesh GLB256 Pipeline | 1651.3330 / 1674.8130 | 1645.4790 / 1622.6040 | 529.8330 / 524.8955 |

Keep the concrete separation because it removes unchanged directory copies,
reduces real edit allocations and allows obsolete fields to retire independently.
The extra import header is included in the observations. This cut does not fix
the principal remaining preparation latency. Subsequent
[native CPU attribution](2026-11-14-preparation-residual-cpu.md) distinguishes
many-mesh profile remapping/sorting from large-primitive normal generation and
small-scene fixed/first-use costs.

## Verification

The first library check and strict library Clippy pass. The first all-feature
Core test build exposes six fixture migration errors: two old `as_ref` callers,
three raw-fixture dense-field calls and an unconstrained test error parameter.
The parent fixes those test-only sites without changing production behavior.

The first executable Core run has723 passes, two failures and four skips.
Identity conversion's old whole-wrapper pointer assertion is replaced with
identity checks for both actual retained chunks. The repeated replacement test
now counts its admitted old field header/two backings plus the obsolete Normal
header/backing: five allocations. It additionally checks shared-directory
identity, fresh-field identity, original numeric bits and final zero storage.
Both corrected targeted tests pass. The subsequent complete all-feature workspace
run passes all2902 tests, with six existing skips. Strict Core all-target/all-feature
Clippy passes. No production behavior is changed to repair these fixture assertions.

A bounded independent physical review has no confirmed P1/P2 finding.
Its original receipt remains intact; an addendum covers four subsequently
changed source blobs. The parent verifies all six current primary blobs against
that combined review. This is static evidence, separate from executed tests.

An initial ordinary build is rejected by its source-hash guard because the worker
changes source during compilation. No timing observation uses that executable.
Both the rejected build and initial count artifacts are preserved separately.
The production source is now frozen. Its ordinary Rust1.95 candidate builds as
`82ed284d1a826e91d2a3a64a440c0bfcbf217a66b866387b9d3042c2f68deb78`,
6138048bytes. The ordinary affected comparisons above are complete. Assets145/one
skip, independent Scene9 and fuzz16 also pass on this frozen source. Strict
workspace/assets lint,29 doctests, all fuzz bins and root/assets/Scene/fuzz
formatting pass. Rust1.100 strict workspace-library lint also passes; the ordinary
performance baseline remains1.95.

Offline package rehearsal runs all twelve fixed feature consumers, eight
independent-format cases and eight glTF cases with one existing skip. All ten
actual archives match446 Rust source members. The integrated verification records
948 frozen source/manifest/script inputs. The serial final runner exits0 after
all eight declared steps. No source changes during final qualification.

## Complete current-source checkpoint

Both original fourteen-case/110-path rounds complete all maintained semantic and
precision checks. The [220-row export](2026-11-14-geometry-directory-complete-lanes.csv)
contains every median and IQR. These are current candidate prices, separate from
the paired affected-lane experiment above.

| Original memory lane | Baozi us, R1/R2 | Assimp us, R1/R2 |
| --- | ---: | ---: |
| OBJ16384 Import | 2446.7915 / 2413.8545 | 2417.3330 / 2383.9380 |
| OBJ16384 Prepare | 579.0000 / 584.2500 | 529.0210 / 533.9375 |
| OBJ16384 Pipeline | 3316.7085 / 3244.3540 | 3412.7500 / 3349.7085 |
| OBJ1 Prepare | 41.9380 / 42.7710 | 4.9165 / 4.5835 |
| STL1 Import | 77.3750 / 81.0000 | 15.1250 / 15.9370 |
| GLB32 Import | 314.9375 / 323.8335 | 151.3540 / 146.3125 |
| GLB32 Pipeline | 404.1045 / 407.1870 | 188.3335 / 185.5205 |

Each round has16 paths above3x, with exactly the same16 repeated identities as
the prior independent-face checkpoint. Twelve are small-model file/memory
extraction paths; two are OBJ1 preparation; STL1 memory import and pipeline
are the other two. Paths above1.2x number41/45, with41 repeated identities.
Different absolute checkpoint prices or threshold counts do not establish a
source-treatment gain. The original performance goal remains open.

The five same-method Darwin whole-child RSS cases complete. Values are MiB,
using1MiB=1048576bytes; they are process observations, separate from allocation
requests and ledger peaks.

| Case | Baozi MiB | Assimp MiB | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15.4531 | 25.6250 | 0.6030 |
| Grid128 | 24.1250 | 36.2656 | 0.6652 |
| GLB32 | 5.1094 | 2.9062 | 1.7581 |
| F64 PLY neighbors | 3.9062 | 4.2500 | 0.9191 |
| STL1024 | 4.0156 | 2.7031 | 1.4855 |

Machine-local `geometry-directory-final-{receipt,verification}.json`,
`geometry-directory-final-archive-source-verification.json`,
`geometry-directory-complete-summary.json` and
`geometry-directory-final-rss-summary.json` retain commands, source associations
and original results. The subsequent profile-sort deletion and concrete
dense-F32 reader experiment are not part of this qualified source or its numbers.
