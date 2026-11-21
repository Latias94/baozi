# Qualify area-weighted F32 smoothing and simpler storage ownership

## Precision and ownership

The closed OBJ tetrahedron has finite F32 positions. Its three incident face
crosses should sum to the oriented opposite face. Rounding each cross first
instead produced `[1, 0, -5.9604645e-8]` at the apex. The retained Smooth
result is `[0, 0, -1]`. The public test covers two apex heights and an
additional OBJ UV split that uses source identities across two draw
partitions. An independent five-face regression reorders the same faces.
The X component was `-1.110223e-15` when its exact value was positive.

The common F32 accumulator keeps the rounding bounds of the face terms and
of their compensated sum. If the resulting direction exceeds its numeric
budget or a component can cross zero, that bucket replays the original
coordinates and rounds the exact dyadic area vector once. F32 bounds prove
that its ordinary accumulations fit in F64. This removes repeated finite
checks from that accumulation path. Exact cancellation still rejects with
the original bucket coordinate. Wide F64 source arithmetic retains its
original checked path. The earlier ordinary fold and the path with an
unrelated selected smoothing group still pass.
[Normal contract](../adr/0032-postprocess-remap-and-derived-data-contract.md#direct-normal-generation)

Operation now keeps one live, retained-output or empty ownership edge per
storage attribution. A merged edge has no owner. The former inactive-error
arm was unreachable after identity checking. The original strong-to-weak
transition, balance retirement, payload cleanup and published-generation
rules remain in the same owners. The coordinator deadline regression is
registered again. The focused Rust 1.95.0 run passes 337 tests, including
Operation. Strict Operation lint passes.

Core now reconstructs a vertex count for `MissingPosition` only when
Position is absent. The real diagnostic keeps its original work/control and
error attribution. The successful single-primitive binary STL imports use
120 versus 121 work units at one facet, and 887 versus 888 at 1,024 facets.
This is a common construction change observed through STL. Neither runtime
comparison shows a repeated timing improvement from this particular cut.

## Affected ordinary timing

The paired runs use two reversed orders of the ordinary Baozi executables,
20 fresh retained processes per engine and path, three excluded warmups,
the existing clocks and the original model and precision checks. The
pinned Assimp 6.0.6 F32 and F64 builds remain unchanged. Below are medians in
microseconds. A repeated change must exceed both Baozi IQRs and one
microsecond in both rounds for these Prepare and Import paths.

| Contrast | Path | Baozi before | Baozi after | Assimp |
| --- | --- | ---: | ---: | ---: |
| Precision and storage edge | OBJ1024 memory Prepare | 51.0830 / 51.2080 | 73.2500 / 73.2915 | 43.6040 / 42.7080 |
| Bounded F32 sum | OBJ1024 memory Prepare | 74.8960 / 75.2915 | 60.5000 / 59.0000 | 45.1665 / 43.6250 |
| Final sum against initial source | OBJ1024 memory Prepare | 52.8540 / 49.5415 | 59.1665 / 60.2295 | 44.2080 / 44.4585 |
| Final sum against initial source | OBJ1 memory Prepare | 25.7500 / 24.1040 | 24.1040 / 23.2915 | 4.9995 / 4.3335 |
| Present Position | STL1 memory Import | 62.7710 / 48.0625 | 47.4380 / 53.0630 | 14.4165 / 14.4580 |

The initial precision build regresses OBJ1024 Prepare in both I/O modes.
The bounded accumulator recovers 14.4/16.3 microseconds in the independent
memory comparison. The final version skips zero axis contributions and uses
magnitude-ordered residual addition. It has no repeated separated change
against the pre-repair source on the 24 paths. The OBJ Grid128 comparison
here uses authored normals, so the consumer's explicit Smooth scale test
exercises the large generated-normal path separately.

The local paired reports use `f32-normal-replay-20261122`,
`f32-bounded-accumulator-20261122`, `f32-zero-axis-accumulator-20261122`, and
`present-position-20261122`. The first analysis checked the wrong path count
for the Prepare subset. The continued collection kept the existing 24-path
control report and verified the exact sample count in both rounds.

## Animation interval evaluation

The public Assets evaluation lost the last-key residual of a linear sample:
`[0, 0, 0]` instead of `[1.0000000000000002, 0, 0]`. The old normalized time
rounded to one before the weighting step. Computing the small weight directly
from the distance to the nearer key restores the analytic F64 result. For a
constant cubic translation of `2^53` below a cancelling parent, independent
endpoint-weight rounding moved a three-vertex mesh by two units at `0.2` and
minus one at `0.3`. Equal non-rotation endpoint values now contribute their
common value directly. The existing compensated sum carries both time-scaled
terms for the derivatives. The two new public evaluation tests fail before
`65ac38b8` and pass after it. The previous cancelling-derivative and reversed
interval cases also pass. [Assets evaluation](../../tools/consumers/assets/tests/evaluation.rs)

## Complete ordinary timing on `65ac38b8`

The 606 release inputs match `65ac38b8110258506e73cdf86c367fc98c6e772c`.
The ordinary worker has SHA-256
`68a41044c3fa932502ce6af1f28fffcccad1dc4851684bad295ae429c449dc0c`.
Both rounds retain all 14 cases and 110 paths, each with 20 fresh measured
children per engine after three excluded children. All original geometry and
precision checks pass. Assimp 6.0.6 uses the maintained pin
`a79ff6bbce54d3e01186a918dc6374ed55317426` and separate F32 and F64 builds.
Baozi uses Rust 1.95.0, O3, ThinLTO, one codegen unit, System and unwind.

Each round has 107 paths within 3×, and 67 and 68 respectively within 1.2×.
Baozi is faster on 56 paths in each round. The same three paths exceed 3×
in both rounds. Values are microseconds, round one / round two.

| Path | Baozi | Assimp | Ratio |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 23.8960 / 22.8540 | 5.2285 / 4.5625 | 4.570 / 5.009 |
| OBJ1 memory Prepare | 25.3960 / 24.6455 | 5.0620 / 4.8755 | 5.017 / 5.055 |
| STL1 memory Import | 48.7500 / 48.3335 | 16.0205 / 15.3335 | 3.043 / 3.152 |
| Grid128 memory Pipeline | 10,113.8330 / 10,024.9165 | 8,614.6250 / 8,541.2705 | 1.174 / 1.174 |
| GLB32 memory Import | 229.3335 / 233.8540 | 144.9375 / 147.2080 | 1.582 / 1.589 |
| OBJ16384 memory Extract | 42.5625 / 41.6040 | 177.9790 / 175.5835 | 0.239 / 0.237 |

Two independent source reads compare those endpoints with Assimp.
The fixed Assimp STL importer reads from `MemoryIOStream`, fills final
positions and vertex normals in its facet loop, then builds mesh indices.
Baozi already reads its original caller bytes and keeps one normal per face.
Detector and parser each read the four-byte face count and verify total
length. This accounts for a small local repetition. The original execution
still owes shared budget checks, output ownership, source identity and the
real `Validate` event. The empty related domains return immediately after
that event. The existing first-use intervention moves 35 main-image page
accesses before the same Baozi STL clock and four for Assimp. Its medians are
20.19/20.13 and 11.62/13.19 µs after that intervention.

On OBJ1 the real `PrimitiveRef` already identifies the canonical row.
Postprocess currently hands Core a `PrimitiveId`; Core resolves the generation,
mesh and local ordinal when building the edit. Removing that repeated lookup
requires preserving the original Scene borrow through planning and checking
identity even if a different Scene carries the same generation. Assimp writes
new normals to its original `aiMesh`. Baozi's normal array already transfers
its backing; Core still qualifies the raw values, accounts for the new field
and preserves the old field and generation until final acceptance. The earlier
trace has 3,460 versus 4,343 normal-generation instructions, and 18,735 versus
7,794 for the whole call. That comparison and the 17 versus two new mapped
pages establish the fixed preparation and first-use contributors.
[Native comparison](2026-11-21-obj-material-first-use.md#current-small-file-traces)
· [Same-binary residency intervention](2026-11-21-current-first-use-residency.md)

## Whole-process peak RSS

Darwin `/usr/bin/time -l` captures three fresh memory Pipeline processes
per engine and case. Values below are medians in bytes followed by each IQR.
All five satisfy 3×.

| Case | Baozi (IQR) | Assimp (IQR) | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 12,451,840 (0) | 26,902,528 (24,576) | 0.463 |
| Grid128 | 29,048,832 (0) | 38,109,184 (24,576) | 0.762 |
| GLB32 | 4,751,360 (8,192) | 3,031,040 (24,576) | 1.568 |
| F64 PLY neighbors | 3,686,400 (0) | 4,489,216 (0) | 0.821 |
| STL1024 | 3,719,168 (0) | 2,834,432 (8,192) | 1.312 |

## Public consumers and offline archives

Rust 1.95.0 workspace nextest passes 3,115 tests with six existing skips, and
31 doctests pass. Strict all-target and all-feature workspace Clippy passes.
The 862 workspace verification inputs match the final commit byte for byte.
The later animation correction is in the independent Assets workspace.
Its 175 tests and strict Clippy pass, with one existing skip. The separately
selected 512-cell Smooth test passes. Scene passes ten tests, glTF conformance
passes eight with one existing skip, and the renderer passes 50 with 30
native-adapter skips. Strict renderer Clippy, all three format checks and
`git diff --check` pass. The fuzz library passes 16, and all fuzz binaries
check on the same toolchain.

Ten local crate archives match 619 Rust files and their ten README files
byte for byte. All twelve offline registry configurations build and
execute. The independent-format suite passes eight against those archives,
including source authority, typed format options and output lifetime. Direct
glTF conformance passes eight with one export-only skip from the same package
installation. [Public requirement mapping](2026-11-21-format-depth-acceptance.md#plan-and-acceptance-examples)

U1–U8 have public acceptance evidence. U9 retains an open timing criterion
on the three paths above. The machine-local `interval-qualification-20261122-*`
receipts record the two complete comparisons, actual archive members, build
inputs and executable digests. [All 220 medians and IQRs](2026-11-22-animation-interval-and-smoothing-lanes.csv)

An isolated link test applied `inline(never)` only to the actual storage
attribution destructor. Cargo recompiled Operation and the final probe. The
signed executable has the same SHA-256 and the same 3,981,900-byte text
section as the ordinary reference. This produced no compiled change to time.
The isolated source was restored and the annotation was discarded.
