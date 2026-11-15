# Own attribute descriptions at the edited primitive

A single Normal edit rebuilt descriptions for every unrelated primitive. Moving those
descriptions to their actual primitive removed the growing edit allocation. A second
independent cause remained: the metadata planner walked every descriptor just to establish
that no metadata owner changed. It now queries the selected Attribute-owner range in the
existing owner-sorted rows. These are common Scene representation and edit-planning problems;
the OBJ fixture supplies a controlled input rather than owning either defect.

The [original diagnostic](2026-11-15-single-target-geometry-scale.md) changes exactly one
three-vertex Normal while preserving every other position and authored Normal allocation.
Work was `10 * N + 30` and invocation-owned peak was `440 * N + 972` bytes. At 8,192
primitives, subsequent complete calls took 1,265.167 us for the first target and 1,273.917 us
for the final target. The same cost at both ends rules out suffix renumbering as the sole cause.

The implementation follows the useful ownership precedent in Assimp's `aiMesh::mNormals`
and `GenVertexNormalsProcess::GenMeshVertexNormals`: attributes belong to the mesh being
changed. Assimp's public dispatcher still visits all meshes; it does not reconstruct all
their attribute descriptions. Baozi keeps its real precision, source identity, metadata,
cancellation, budgets and failure-preserving publication around the local change.

## Actual ownership and interface

Each `StoredPrimitive` owns its attribute descriptions and local names. Numeric and topology
payloads remain independently retained. `PrimitiveTable` holds the actual immutable child
owners. One changed primitive prepares one child and replaces one existing fixed slot after
the final gate. A bulk edit prepares its replacement handle table and shares unchanged children.
Size-dependent work remains admitted and cancellable before publication.

Runtime `AttributeId` contains primitive/local coordinates and the existing Scene generation.
Authoring metadata uses generation-free input coordinates; generated-field reports return the
same qualified ID accepted by `ValidatedScene::attribute`. Snapshot revision 3 expresses these
coordinates explicitly. Its known semantic byte vectors remain unchanged by physical relocation.
Rebinding a published generation does not rewrite metadata owners.

Delete the global attribute description vector, global ordinal readers, prefix/inverse mappings,
whole-name-directory rewrite and compatibility projections. Actual attribute totals and eight
topology occurrence counts support bounded summaries and removal of the final occurrence.
No per-attribute lookup cache, persistent metadata index or ownership proof graph is introduced.

For selected metadata, binary search and matching/boundary row reads use the existing fallible
control lane. If owners stay unchanged, keep the original metadata state and payload owners.
Actual remapping or removal still uses the complete planner/writer, payload sharing or compaction
and destination checks. A public independent regression first failed with 1,097 actions at
512 primitives versus 75 at one primitive; it passes after this query repair.

Fresh construction now follows primitive source order: this primitive's attributes, topology
and retention precede the next primitive. An observed earlier primitive failure precedes an
independent later failure. The old all-attributes-before-all-topology order was incidental to
the removed global layout and is deliberately not emulated with another staging pass.

## Correctness and review closure

The full review covers the committed address/slot/snapshot layers and the physical migration
against `7a8845b`. Its original receipt remains unchanged. Both confirmed findings were
reproduced before their fixes:

- Space's second attribute preflight skipped control actions across empty primitives. A checked
  513-empty-primitive Scene completed 513 actions instead of 1,026. One existing action now
  covers each empty visit; nonempty attribute/numeric actions and topology-first error order
  remain. Empty and mixed Scenes reject the first, middle and final empty visits in the second
  pass with their exact control causes, original generation, numerical values and owner address.
- The geometry canonical-byte formula included 56 B of surrounding retained attribution.
  Independent empty/nonempty data formulas observed 168/826 B versus charged 224/882 B.
  Count the real Vec data header and fixed statistics, excluding the surrounding attribution;
  full handle row widths and physical storage admission remain. Existing tests now succeed
  at the exact independently computed data budget and reject one byte below it.

Earlier nested semantic cursors also exposed a real empty-primitive cancellation hole. Its
runtime regression and missing geometry-control hook were fixed without advancing rejected
reads. The tests preserve direct origins, metadata keys/values, custom precision, detached
evidence, unchanged payload addresses and actual physical release.

All final-source 2,889 workspace tests pass, with six existing skips. The 29 doctests, strict
workspace all-target/all-feature Clippy, root fmt, Assets 145 tests with one existing skip,
independent Scene nine tests explicitly requiring all four formats, fuzz sixteen tests and
all fuzz binary checks pass. Checks run serially on Rust 1.95.0 with the root target.
Rust 1.100 library-only strict Clippy also passed before the two final private review fixes;
that result is neither a full 1.100 test run nor a compiler-performance comparison.

## Ownership memory cost

Locality has a real owner cost. On this ABI, the primitive descriptor is 88 B and each table
handle is 8 B, with separately admitted shared-owner headers. The six existing ignored
allocation-scale tests pass. Representative fresh independent-primitive fixtures observe:

| Primitives | Allocation requests | Total requested B | Net retained requested B | Invocation peak B |
| ---: | ---: | ---: | ---: | ---: |
| 256 | 1,556 | 166,826 | 166,630 | 166,512 |
| 1,024 | 6,164 | 664,490 | 664,294 | 664,176 |
| 4,096 | 24,596 | 2,655,146 | 2,654,950 | 2,654,832 |

These are requested allocation counters from the physical migration, not allocator-private
overhead or process RSS. No exact old-source allocation-counter run was collected, so this
table is not an old/new memory delta. Imported Scene retention, the subsequent edit's peak
and whole-child RSS are separate measurements.

## Same seven public scaling workloads

Repeat the original public callers and fixed inputs: three fresh children, eight new imported
Scenes and complete operations per child and engine, 42 children and 336 operations. Every
full-Scene value, unchanged numerical address and Baozi report/generation check passes.
Import, analytical checks and destruction remain outside the operation clock. First calls
remain separate; subsequent results take the median of seven calls per child, then the median
of the three child medians. No observation is discarded. The
[42-row export](2026-11-15-primitive-local-attributes-scale.csv) retains all eight calls per child.

Microseconds. “Before subsequent” is the original diagnostic capture; the final two engine
columns are from this new same-method capture. These diagnostic medians do not substitute
for the paired ordinary comparison or establish a small first-use improvement.

| Primitives / target | Before subsequent | Baozi first | Assimp first | Baozi subsequent | Assimp subsequent | Baozi actions |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 / first | 3.708 | 39.708 | 5.625 | 3.250 | 0.417 | 38 |
| 32 / first | 8.333 | 38.375 | 4.792 | 3.292 | 0.500 | 43 |
| 32 / last | 8.292 | 36.917 | 5.166 | 3.750 | 0.500 | 43 |
| 512 / first | 75.166 | 40.000 | 6.417 | 3.583 | 1.625 | 47 |
| 512 / last | 78.083 | 41.917 | 6.167 | 3.667 | 1.542 | 47 |
| 8,192 / first | 1,265.167 | 47.875 | 31.041 | 24.416 | 26.500 | 51 |
| 8,192 / last | 1,273.917 | 45.833 | 32.792 | 23.583 | 30.584 | 51 |

Every Baozi case now has a 1,500 B invocation-owned peak and 756 B staging peak. The original
8,192-primitive edit peak was 3,605,452 B. Original actions grew from 40 to 81,950; the final
38–51 actions include the real logarithmic metadata query. The intermediate physical-only cut
had already reached 1,500 B but still performed `2N + 37` actions and took 190.750/193.708 us
at 8,192 primitives. That remaining scan motivated the separate metadata query repair.

There is still a measured increase from roughly 3.6 us at 512 primitives to 24 us at 8,192.
The 47-to-51 action increase does not explain that latency by itself. Its residual cost needs
separate attribution; the new representation is not claimed to make wall time constant.

## Paired ordinary controls and source identity

Two reversed comparisons cover 32 original memory paths: eight cases across Import, Prepare,
Pipeline and Extract. Each path/engine retains twenty fresh children after three excluded
children. Reference then candidate is reversed in round two. All analytical/precision oracles
pass. A change must exceed both endpoint IQRs in both rounds to count here:
**zero repeated gains and zero repeated regressions**. The
[64 paired rows](2026-11-15-primitive-local-attributes-paired.csv) retain both variants' medians,
IQRs, contemporary Assimp observations and deltas.

Representative Baozi medians in us, round one / round two:

| Memory endpoint | Before | After |
| --- | ---: | ---: |
| OBJ1 Import | 149.5210 / 133.7505 | 150.1875 / 146.4585 |
| OBJ1 Prepare | 39.2915 / 39.5000 | 38.0210 / 39.1045 |
| Repeated16384 Import | 2,705.3960 / 2,577.6040 | 2,664.4165 / 2,621.9795 |
| Repeated16384 Prepare | 580.9165 / 575.7295 | 582.0830 / 577.0415 |
| GLB32 Import | 326.9375 / 299.0000 | 336.5415 / 313.2495 |
| GLB32 Pipeline | 377.2295 / 380.0420 | 392.0830 / 358.8125 |

The original ordinary geometry fixtures generally contain one primitive or request unchanged
fields. They do not exercise the demonstrated one-target/many-unrelated-owner defect. Their
unchanged result limits the scope of the performance claim and prices the fresh-import owner
cost without finding a repeated material latency regression in this sample.

Build both ordinary executables at the same absolute isolated source path using Rust 1.95.0,
O3/ThinLTO/CGU1/System/unwind and the unchanged consumer. All local artifacts are recompiled
without diagnostic wrappers. Restore only the owned isolated overlay; retain the main checkout.
The final 882 source input hashes match before and after all validation and collection.

Reference ordinary SHA-256 is
`5951a16c761b0432c682cf57fc026e02bc2eef3e8c83a26203c18016f2f8c9ef`, 5,681,392 B.
Final ordinary SHA-256 is
`b718316bf288d9ec197ca32c51ee8c62f7cb57f9c199fa02511b68e187226920`, 5,723,200 B.
Final scaling SHA-256 is
`1e26562ffbb24510ca34f7c4a7836eab04efe1e3d3488b8d30ef39e03019ce66`;
Assimp scaling remains
`3370af3bddbcc3ab16512283ed33565ee845d1de696810da6ddfee89d3945395`.
Executable file size does not quantify working-set or timing cost.

Actual offline package rehearsal passes twelve feature build/run combinations, eight extracted
independent-format/owned-output tests, and eight direct glTF conformance tests with one existing
skip. All ten `.crate` archives match the complete sets and bytes of 440 current Rust members.
No package is published.

## Complete current comparison

Two complete rounds retain all original fourteen cases / 110 paths, including file/memory
and the separate F64 PLY control. All twenty retained observations per path/engine and every
analytical/precision oracle pass. Cargo, builds, agents and other collectors do not overlap
these collections. The [220-row export](2026-11-15-primitive-local-attributes-complete.csv)
contains each current median, IQR and ratio.

Microseconds, round one / round two:

| Memory endpoint | Baozi | Assimp |
| --- | ---: | ---: |
| OBJ1 Import | 149.2295 / 147.4165 | 912.5415 / 860.8960 |
| OBJ1 Prepare | 38.5620 / 39.3335 | 5.3750 / 5.2710 |
| Repeated16384 Import | 2,597.8335 / 2,612.2080 | 2,630.2290 / 2,613.9585 |
| Repeated16384 Prepare | 575.1040 / 583.6460 | 546.3745 / 538.5415 |
| Grid128 Import | 10,532.9790 / 10,316.7915 | 7,882.4585 / 7,788.0205 |
| Grid128 Pipeline | 10,687.5205 / 10,577.8755 | 8,807.9585 / 8,657.0630 |
| GLB32 Import | 312.4375 / 324.1250 | 151.4165 / 159.3540 |
| GLB32 Pipeline | 389.2290 / 394.0625 | 194.0210 / 181.9375 |
| STL1 Import | 84.0205 / 85.3750 | 14.5835 / 15.9580 |
| STL1 Pipeline | 131.3540 / 140.5625 | 35.8540 / 36.5630 |

Five paths exceed 3x in round one and four in round two. The same four repeat: OBJ1 Prepare
in file/memory and STL1 Import/Pipeline in memory. STL1 memory Extract exceeds 3x only in
round one. Counts above the user's 1.2x aspiration are 48/44, with 43 repeated identities.
The original goal remains unfinished; large selected-edit locality does not close tiny
first-use costs or the GLB/grid import differences.

## Same-method whole-child memory

Keep the five-case Darwin `/usr/bin/time -l` Pipeline method, with three fresh whole-child
samples per engine/case. The [30-row export](2026-11-15-primitive-local-attributes-rss.csv)
retains each sample in bytes. Median MiB:

| Case | Baozi | Assimp | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| obj-repeated-16384 | 15.265625 | 25.625000 | 0.5957 |
| obj-grid-128 | 24.500000 | 36.281250 | 0.6753 |
| gltf-shared-32 | 4.875000 | 2.921875 | 1.6684 |
| ply-f64-neighbors | 3.828125 | 4.265625 | 0.8974 |
| stl-repeated-1024 | 3.906250 | 2.687500 | 1.4535 |

All five prescribed RSS ratios pass the original gate. GLB32 and STL1024 remain above 1.2x.
These are process-lifetime peaks, separate from the edit's 1,500 B invocation peak.

Keep the primitive ownership and metadata-query repair for the demonstrated shared design
defect and its observed scaling improvement. Further work starts from current endpoint costs.
Existing first-use VM/code observations constrain that investigation; they do not assign a
time price to every page, allocator action or retained product obligation.

Machine-local `primitive-local-final-20261115-*` and `primitive-local-final-scale-20261115-*`
artifacts retain the freeze, final fifteen-step verification, exact archive audit, binaries,
raw paired/full/RSS observations and reconciled exports. The formal review receipt and separate
finding closure remain available under the review directory and `.git/baozi-review`.
