# Round and check a repeated normal once per bounded output group

The private normal writer now selects its destination width, rounds and checks one fixed normal
once within each existing output action, then copies those exact bits to its original corners.
Flat uses its existing combined face/output action; Smooth uses its existing at-most-64-corner
output chunk. No calculation moves across Begin/Complete or cancellation boundaries.

Two full 110-path comparisons show one repeated gain and zero repeated regressions: OBJ16384 file
preparation decreases **1,138.230 / 1,146.667 us to 1,083.083 / 1,080.562 us**, by 4.84% / 5.76%.
Its memory preparation does not separate beyond both IQRs in both rounds. The separate four-path
missing-normal grid comparison has zero repeated gains/regressions. Keep this removal of actual
repeated work without claiming a general normal-generation speedup. Seventeen original paths
still exceed 3x Assimp in both rounds; the overall goal remains open.

## Source question grounded in the qualified binary

The preceding function diagnostic locates generation at about 86% of large repeated-OBJ preparation,
while final checked-field retention is about 9.4%. That envelope does not identify arithmetic or
control by itself. A bounded read of the qualified f229f96 ordinary binary, SHA-256
`30ececded6ca83443c5fd501d978d6fefc30f8863de3250cd137029d3360a35f`, then finds the actual
Smooth corner-loop backedge at 0x1003a6914 calling Output::publish again at 0x1003a6900. The callee
at 0x1003a7e4c retains width selection, F32 conversion/F64 zero canonicalization, the actual corner
write and the finite/FMA-unit predicate. Flat retains three success-path calls for one face normal.
These are linked instructions, not a dynamic count or estimate of saved time.

The same read rejects another tempting explanation: production BoundPositions::read reads the
existing descriptor without copying it; the face loop passes the existing Input address. A 96-byte
copy exists only in the uncached candidate branch, while the real Smooth adapter supplies crosses.
Do not assign that unused branch's copy to these ordinary tasks or redesign source descriptors.
The full bounded 167-instruction evidence remains in the local
`current-normal-output-linked-read.md` report; it is not generalized to another executable.

## One existing action and one destination predicate

`Output::publish_corners` replaces the old per-corner method. For a nonempty bounded group it:

1. Chooses F32 or F64 and applies the identical destination-width conversion and zero canonicalization.
2. Writes the first actual corner, then evaluates the original finite predicate and FMA-based squared
   length tolerance of eight times the destination epsilon. Numeric refusal retains the original
   first-write prefix.
3. On success, copies the identical three stored values to remaining corner IDs in their original
   order, with ordinary checked indexing. Empty groups succeed without fabricated work.

Flat passes its three original IDs from a stack array within the existing face action. Smooth
passes its existing corner-order chunk. The finite/unit helper is private, returns the same
GeometryNumericIssue and uses the same expression order. No rounded proof token, cross-action
cache, public trait, alternate kernel or producer protocol is introduced. Normal numerical
calculation, F64 common scaling, source vertex/group semantics, area weights and bucket order stay
unchanged. Core's separate destination-field predicate also remains.

Every actual action count, cost, Begin/Complete/Checkpoint, source read, work budget and shared
256-credit cancellation frontier stays unchanged. These output actions still write the same
rows. Their work vocabulary remains v20; no metadata migration or dummy charge is needed.
Face and vertex/group/first-corner error attribution and unchanged-Scene/zero-publication failure
behavior remain covered by their existing public tests.

## Actual qualification and observations

The first execution passes all 328 Postprocess tests with two existing manual skips, including
precision, dense/sparse F32/F64, cancellation, literal work budgets and sentinel destination-prefix
assertions. One necessary independent literal test checks nonconsecutive corners [4, 1, 3] for both
widths, positive-zero bits, an invalid unit vector writing only the first corner, and a tiny F64
component surviving. The existing failed-Complete/semantic-error test changes only its private
method invocation. No existing numeric/control literal is weakened or rebased.

Strict all-target/all-feature Postprocess Clippy on 1.95 and 1.100, assets 145/one existing manual
skip, Scene 9 including the real external format, fuzz 16 and formatting pass. No source/test fix
is required after the first run. This bounded change does not claim another full workspace,
archive or sanitizer campaign; final integrated source qualification remains a separate obligation.

Reference is committed query runtime `b8a1e62`, SHA-256
`d675f3d5225a1bcd737ff1c734b3ddf6012d91c0b9a9683346415cb2e8d9572a`.
Candidate SHA-256 is
`654d098d1cfa7704840d7bb0118dd1a647dc59344a35e5879225fe01a5883f9c`.
Both use Rust 1.95/O3/ThinLTO/one codegen unit/System/unwind at the same main source path. All 610
release inputs stay frozen across builds/collection. No instrumentation, priming, clock change,
service omission or modified original corpus is used. Each round retains twenty fresh children
per engine/path after three excluded warmups, reversing variant order in round two. The original
analytic/precision checks all pass with pinned Assimp 6.0.6 and its separate F64 PLY control.
Cargo, tests, profiles and collectors do not overlap sampling.

The [220 original paired rows](2026-11-13-normal-group-output-lanes.csv) and
[eight additional grid rows](2026-11-13-normal-group-output-grid-lanes.csv) keep both IQRs,
absolute values and contemporaneous Assimp results. Values below are microseconds, round one /
round two. The additional grids remove authored normals from their original analytic inputs;
they do not replace the fixed fourteen-case matrix.

| Endpoint | Reference Baozi | Candidate Baozi | Candidate IQR | Contemporary Assimp |
| --- | ---: | ---: | ---: | ---: |
| OBJ16384 file prepare | 1,138.229 / 1,146.667 | 1,083.083 / 1,080.562 | 37.500 / 63.198 | 534.750 / 522.938 |
| OBJ16384 memory prepare | 1,146.583 / 1,144.271 | 1,115.708 / 1,127.771 | 39.136 / 13.905 | 526.479 / 517.187 |
| Missing-normal Grid32 prepare | 215.354 / 218.958 | 214.875 / 214.250 | 9.780 / 10.896 | 273.750 / 277.208 |
| Missing-normal Grid128 prepare | 2,946.625 / 2,923.146 | 2,890.458 / 2,884.667 | 103.583 / 115.000 | 5,903.833 / 5,890.875 |
| Missing-normal Grid128 pipeline | 12,932.708 / 12,828.979 | 13,007.916 / 12,787.875 | 460.292 / 286.781 | 13,790.229 / 13,587.438 |

The sole repeated original gain exceeds both endpoint IQRs in both rounds; no repeated regression
appears. Candidate ratios exceed 1.2 on 54 / 52 original paths, 52 repeated; exceed 3 on 17 / 17, all
repeated. The extra grids are below 1.2 in both rounds, but establish no repeated change. General
smoothing contracts differ between the two libraries even where these planar outputs agree.
The ordinary file is 6,054,368 bytes, 16 bytes above reference; no code-size saving is claimed.

Five separate whole-child Darwin pipeline/memory cases retain three fresh children per engine,
zero warmups and the complete setup/output/destruction lifetime:

| Input | Baozi median bytes | Assimp median bytes | Ratio |
| --- | ---: | ---: | ---: |
| obj-repeated-16384 | 16,072,704 | 26,853,376 | 0.5985 |
| obj-grid-128 | 25,214,976 | 38,043,648 | 0.6628 |
| gltf-shared-32 | 5,275,648 | 3,031,040 | 1.7405 |
| ply-f64-neighbors | 4,046,848 | 4,472,832 | 0.9048 |
| stl-repeated-1024 | 4,325,376 | 2,818,048 | 1.5349 |

All five medians remain below 3x. These are final-binary process observations, not paired heap
savings. Local `normal-group-output-*` artifacts preserve source hashes, executed checks, build
identity, four complete original collector reports, four additional grid reports and separate RSS.
The prior linked-code read and isolated draft remain in `.git/baozi-review/format-depth-execution/`.
Further work must locate generation's remaining actual arithmetic, initialization and control;
this small repeated-output cut is not an explanation for the whole latency gap.
