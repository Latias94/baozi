# Transfer completed dense fields at the geometry write

STL ASCII completes Position and Face Normal arrays, and OBJ completes compact
Position arrays, before Scene construction. Previously both adapters lent those
arrays to Core, which allocated and populated another numerical backing. The
new handoff lets their actual compatible allocations become final fields while
retaining checked construction and original physical attribution.

## Common Interface and actual callers

`GeometryAttributeAuthoring::owned_f32` and `owned_f32x3` own the existing
`RetainedStorage<Vec<...>>` directly in the attribute row. Geometry exclusively
borrows mutable attribute rows; Scene batches and the static builder are
non-Copy. Their common-domain, table-row and inner-source lifetimes are separate.
Outer geometry tables use the row lifetime, so local descriptors can borrow
longer-lived numerical sources. Local resource completion can shorten its
common borrow independently.

Each owned payload has an explicit Option. A reached final writer qualifies its
actual F32 values in the existing 64-scalar cadence, then takes and adopts its
original backing. Triple flattening is safe and happens after adoption. Only
the actual new shared header is admitted; the returned new-backing count is
zero. An already-consumed direct definition returns the typed attribute
coordinate. Explicit references use the existing completed-payload prefix for
actual shape after transfer and the preserved row for declaration rules. No
Cell, duplicate shape directory or new iterator/storage service is needed.

This is a consuming field loan, not consumption of every submitted row on all
exits. Unvisited backing remains in caller-owned rows, including after early
resource failure. The producer releases it and remaining scratch before parser
return and original-operation completion. Reusing borrowed rows constructs a
fresh exclusive request; owned definitions require replacement.

Import's `bind_geometry_f32` and `bind_geometry_f32x3` authenticate the existing
session, active/terminal/reentry state, actual scratch dimension and exact
capacity/token pairing. They bind the original ordinary reservation. The final
adoption wrapper accepts authentic ordinary or retained scratch at the actual
scratch position, reusing the existing atomic ledger arithmetic. A separate
promotion immediately before the merge is unnecessary. A truly unallocated
empty Vec has a concrete empty-storage constructor; empty length with real
capacity keeps its original reservation, and an attributed zero-byte input
still undergoes ledger ownership checks.

`MeteredVec::as_mut_slice` permits non-Copy elements while retaining the same
outer backing/capacity reservation. Existing pop/swap/owned iteration already
move such elements; a mutable slice does not resize the outer allocation.
No raw Vec extraction or generic growth adapter is introduced.

STL moves the completed ASCII buffers for both single and multiple solids.
Binary STL keeps its genuine borrowed-record source. OBJ moves completed
Position before its Corner readers borrow the stable segments, using its
existing final descriptor directory. Its staging performs an additional bounded
segment pass and initializes provisional descriptor rows; those costs must be
counted. Corner UV/Normal expansion and all color-presence, smoothing, group,
material, sidecar and source metadata duties remain. glTF, PLY and the independent
plugin use their original borrowed values/readers through the exclusive rows.

The initialized identity writes removed from Core are 48F bytes for F ASCII STL
facets and 12V bytes for V compact OBJ Position vertices. These are source-derived
copy counts, not measured global-peak, RSS or latency improvements. Original Vec
slack follows its owner into final storage and is charged against the actual
destination budget; retained capacity can exceed a freshly sized copy. Borrowed
input remains a real producer choice. No result from ASCII is assigned to the
unchanged binary STL path or to OBJ Prepare.

## Mature reference and a real format correction

Assimp 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426` keeps model arrays
independent of importing policy types. Its ASCII STL temporary vectors are
copied into aiMesh, while binary STL decodes into final arrays. Its OBJ importer
projects declarations into final geometry. Baozi keeps real format projection
in adapters and model ownership in Core, using compatible Rust Vec movement
where available rather than reproducing a raw-array copy.

The expanded OBJ test combines authored vertex color, fallback color-presence
metadata and a SmoothingGroup. It exposes a real previous producer ordering
defect: Custom color-presence preceded the built-in SmoothingGroup and the Scene
was rejected with `AttributeOrder { primitive: 0, attribute: 5 }`. Construction
now emits Color, SmoothingGroup, then Custom directly. No sorting pass or
validation exception is added. The combined regression passes the targeted run
with exact Position pointers, source-derived bits, Corner values, presence
components and smoothing assertions intact.

## Current executed checks

The physical adoption boundary passes all 21 tests, including ordinary/retained
merge accounting, exact aggregate admission, destination denial, payload-first
cleanup, unallocated empty storage, missing attribution for real capacity and
foreign attributed zero-byte rejection. All-feature workspace libraries compile.

The first actual full workspace run executes 2,989 tests: 2,986 pass, three fail,
and six existing cases are skipped, run `cf40344a-9781-4a21-949b-f58458eb384f`.
The actual STL pointer tests and Core owned/shared/finite/control cases pass.
One failure is the OBJ combination above. The other two are new Import success
fixtures whose raw-storage context had never bound a primary resource. Their
actual terminal cause is `resource-graph-primary-missing`; they now bind through
the existing real session interface, preserving production sealing. The complete
current-source rerun passes all 2,989 tests across 168 binaries, with six existing
skips, run `6ac3b0f7-d921-47f4-9381-36183a9ad2b3`. Earlier nextest attempts stopped on mechanical
test compilation and are not counted as runtime acceptance.

A bounded six-file static review finds no actionable issue in owned consumption,
completed sharing, ordinary/empty adoption and cleanup. All reviewed working-tree
blobs match; the reviewer is closed. This review does not execute the tests or
independently audit every delegated helper. Implementation workers are closed,
their exact patches preserved, and their verified isolated worktrees removed.

The complete workspace source also passes thirty doctests, strict workspace
all-target/all-feature Clippy, Assets 146 tests/one existing skip and strict
Assets Clippy. A final two-file Import correction removes the nominal
FormatNormalization-only rule: BackendDecode uses the same real ScratchBytes
row and a real metered Vec, so rejecting its name adds no ownership protection.
Binding instead checks the actual dimension. The successful scalar/triple
pointer case covers both scratch classes, while a decoded-text class remains
rejected because its budget row differs. Original session, capacity, final
finite and destination checks remain. On the final two-file correction, all
503 Import tests pass across 25 binaries, run
`94409a3a-65f9-4444-ba4f-1eb57c3f431d`, and strict all-target/all-feature Import
Clippy passes. Scene's ten tests, including the independent format, fuzz's
sixteen library tests/all binary checks, and Assets/Scene/fuzz formatting pass.
The preceding complete workspace result is not relabeled as a rerun of this
two-file correction. The final 1,071-input freeze records both source identities.
The six-file static review preceded this predicate correction; its other five
production blobs are unchanged, and the corrected binding has the explicit
Import checks above.

## Actual storage

The existing public CLI runs with preserved authored normals and standard-space
assumption on repeated unit-right-triangle ASCII STL at 1,024 and 16,384 facets,
and the original Grid128 OBJ. Three fresh processes per variant/case pass the
same model assertions. The original STL data is nonindexed, so public packing
keeps 3F vertices; an initial preflight incorrectly expected three. That first
reference child and its failed caller receipt are preserved. The literal 3F
oracle was corrected before the accepted physical comparison; no runtime source
or timing result was changed to fit that assertion.

| Input | Reference Import peak, bytes | Candidate Import peak, bytes | Change |
| --- | ---: | ---: | ---: |
| ASCII STL1024 | 262,749 | 219,544 | -43,205 / -16.443% |
| ASCII STL16384 | 4,133,470 | 3,475,865 | -657,605 / -15.909% |
| OBJ Grid128 | 19,401,542 | 19,401,542 | 0 |

These are actual Import-operation charged peaks, not whole-process RSS,
postprocess peaks or bytes copied. Each dataset's reported Import work is the
same in both versions: 8,042,595, 8,045,589 and 8,114,039 respectively. The
[storage export](2026-11-19-owned-dense-geometry-storage.csv) retains every exact
counter. OBJ's verified removed allocation/copy does not reduce its aggregate
peak in this workflow; no positive peak claim is inferred there.

## Paired elapsed controls

Both ordinary executables use the existing Rust 1.95/O3/ThinLTO/CGU1/System/unwind
configuration and the same absolute isolated build-source location. Reference
is qualified `efc15e0d`, SHA-256
`a9464fdf994669ffa46e62cf91eac72dddb1d964abe3948f2bb3225458ed4639`,
5,344,064 bytes. The final candidate is
`44b29fc3442555591427df17ca5f3bfa209636044d0451a6e04a53e8bf7e0601`,
5,400,256 bytes, built from 603 ordinary inputs. File size increases 56,192 bytes;
that does not independently measure executed instruction or latency cost.

Reference then candidate, followed by candidate then reference, use the
unchanged original32-memory controls. Each endpoint retains twenty fresh-process
samples after three excluded warmups, with the pinned Assimp F32/F64 probes and
full model/precision checks. All checks pass. There are zero stable gains and
zero stable regressions, where stability requires the same direction and a
median difference greater than both endpoint IQRs in both rounds. The
[original paired export](2026-11-19-owned-dense-geometry-paired.csv) retains all
64 rows, including nominal changes below that criterion.

The two affected ASCII STL Import cases are declared separately using the same
existing observation protocol and literal independent model expectations. They
do not modify or replace any original14/110 input or gate. Their two reversed
comparisons likewise pass all checks and show zero stable gains/regressions.

| ASCII memory Import | Reference R1 / R2, us | Candidate R1 / R2, us | Same-candidate-round Assimp R1 / R2, us |
| --- | ---: | ---: | ---: |
| 1,024 facets | 658.4795 / 646.4375 | 655.5000 / 652.7290 | 169.5625 / 167.8125 |
| 16,384 facets | 8949.9375 / 9001.3120 | 9068.8745 / 9165.7085 | 2297.2500 / 2270.0210 |

The [ASCII paired export](2026-11-19-owned-dense-geometry-ascii-paired.csv) retains
all IQRs and ratios. The candidate's ASCII Import remains about 3.87–4.04x
Assimp in these separately declared cases. Removing completed-buffer copies
does not establish them as the principal elapsed cost. Binary STL and OBJ
Prepare receive no new speed claim from this cut.

## Complete final qualification

The final 1,071 qualification and 603 ordinary inputs still match their frozen
bytes. Ten actual archives match 615 Rust members and ten package READMEs byte
for byte. Twelve offline feature configurations, the independent format's eight
tests and direct glTF conformance's eight tests/one existing ignore pass.

Both original14-case/110-path rounds pass every model/precision oracle, retaining
twenty fresh-process samples per endpoint after three excluded warmups. The
[complete export](2026-11-19-owned-dense-geometry-complete-lanes.csv) retains
all 220 medians, IQRs and ratios. There are 59/57 faster paths, 66 within 1.2x in
each round, 44 above 1.2x each with 43 repeating, and 12/10 above 3x with ten
repeating. These complete-campaign counts do not establish an isolated change
relative to an earlier campaign; the reversed paired controls above own that
comparison. No competing toolchain, test or profile was present at collection.

| Original memory endpoint | Baozi R1 / R2, us | Assimp R1 / R2, us | Ratio R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 26.9580 / 28.1455 | 5.0205 / 5.0205 | 5.370 / 5.606 |
| STL1 Import | 80.7920 / 77.2710 | 19.1875 / 17.0830 | 4.211 / 4.523 |
| GLB32 Import | 256.0830 / 288.8125 | 158.5210 / 158.6455 | 1.615 / 1.820 |
| Grid128 Pipeline | 10178.9375 / 10256.7295 | 8319.0205 / 8302.5625 | 1.224 / 1.235 |
| OBJ16384 Extract | 42.4375 / 41.8545 | 173.6250 / 161.5005 | 0.244 / 0.259 |

The ten repeated 3x failures are OBJ1 Prepare file/memory, STL1 memory Import,
GLB1 Extract file/memory, Grid2 memory Extract, PLY-triangle Extract file/memory,
F64 PLY memory Extract and STL1 memory Extract. All remain in the export, including
small absolute Extract costs. The original timing requirement is not achieved.

The unchanged whole-child Darwin RSS method retains three fresh processes per
engine/case with all model/precision checks. All five ratios remain below 3x.
This metric is separate from the actual Import storage control above.

| Original case | Baozi RSS, bytes | Assimp RSS, bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15,679,488 | 26,886,144 | 0.583 |
| Grid128 | 25,542,656 | 38,076,416 | 0.671 |
| GLB32 | 4,947,968 | 3,047,424 | 1.624 |
| F64 PLY | 3,801,088 | 4,472,832 | 0.850 |
| STL1024 | 3,915,776 | 2,801,664 | 1.398 |

The [RSS export](2026-11-19-owned-dense-geometry-rss.csv) keeps exact medians.
Retain the complete common ownership Interface, actual OBJ ordering correction
and verified ASCII storage benefit with a neutral paired elapsed result. The
preceding source is [`efc15e0d`](2026-11-19-generated-storage-attribution.md).
U9 and the original parent goal remain active; this qualification does not
claim the remaining small-call or ASCII latency root is repaired.
