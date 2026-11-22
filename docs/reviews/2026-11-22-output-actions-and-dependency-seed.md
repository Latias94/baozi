# Output work loans and dependency index initialization

Output writers retain their admitted row loan across the callback. The same
implementation advances one completed action for a row write or the admitted
byte count for a text or opaque span. Both retain the original weighted
cancellation cadence, sticky cause, and unfinished-action marker on unwind.
The event-based producer still owns its separate begin and complete events.
Import creates a randomized dependency index seed when the first admitted
table is installed. Growth and tombstone rebuilds use the same seed.
Primary-only inputs leave the index unseeded.

The combined comparison against `2eb0d2eb` covers 56 original paths in
each of two reversed orders. All model and precision checks pass. OBJ Grid128
memory Import is the only difference beyond both Baozi IQRs and the timing
floor in both rounds. Its median moves from 10.0331 / 10.0216 ms to
9.7028 / 9.6556 ms. The candidate-round Assimp medians are 7.7641 / 7.7747 ms.
The pair measures both changes together. It gives no separate estimate for
either change. The linked worker grows from 5,441,440 to 5,755,152 bytes.

## Original comparison on `038f1079`

The Rust 1.95.0 worker uses O3, ThinLTO, one codegen unit, System allocation
and unwind. Its SHA-256 is
`23b2a9536a96d507d8c37eecef44e9146cca365dc6914d28f5bc14774acea8a1`.
Both Assimp 6.0.6 precision builds use `a79ff6bbce54d3e01186a918dc6374ed55317426`.
Each round covers the same 14 cases and 110 paths with 20 fresh successful
children per engine and path after three warmups. All original geometry and
precision checks pass. Baozi is faster on 70 and 73 paths and is within 1.2×
on 80 paths in each round. There are 105 and 103 paths within 3×. The table
gives median microseconds, round one / round two. The first seven rows cover
all of the timing breaches.

| Path | Baozi | Assimp | Ratio |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 26.4995 / 24.2080 | 4.7915 / 4.7080 | 5.531 / 5.142 |
| OBJ1 memory Prepare | 24.6455 / 24.3755 | 4.7085 / 4.9160 | 5.234 / 4.958 |
| STL1 memory Import | 46.5840 / 45.3960 | 14.2295 / 14.6255 | 3.274 / 3.104 |
| STL1 memory Extract | 1.4795 / 1.2915 | 0.4580 / 0.4170 | 3.230 / 3.097 |
| PLY F64 neighbors memory Extract | 1.6460 / 1.6045 | 0.5420 / 0.5000 | 3.037 / 3.209 |
| PLY triangle1 file Extract | 1.6670 / 1.7085 | 0.6045 / 0.4580 | 2.758 / 3.730 |
| PLY triangle1 memory Extract | 1.6040 / 1.7500 | 0.5830 / 0.4590 | 2.751 / 3.813 |
| OBJ Grid128 memory Pipeline | 9,832.8745 / 9,918.7915 | 8,477.2500 / 8,591.4380 | 1.160 / 1.154 |
| GLB32 memory Import | 263.3750 / 242.9585 | 156.4370 / 153.1670 | 1.684 / 1.586 |
| GLB32 memory Extract | 5.5835 / 6.1250 | 6.4375 / 6.4170 | 0.867 / 0.954 |
| OBJ16384 memory Extract | 40.0415 / 41.7915 | 175.9375 / 174.5835 | 0.228 / 0.239 |

[All 220 medians and IQRs](2026-11-22-output-actions-and-dependency-seed-lanes.csv)

## Whole-process peak RSS

Darwin `/usr/bin/time -l` measures three fresh memory Pipeline processes for
each case and engine. All five medians meet 3×. The table lists bytes.

| Case | Baozi | Assimp | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 12,566,528 | 26,886,144 | 0.467 |
| OBJ Grid128 | 29,147,136 | 38,109,184 | 0.765 |
| GLB32 | 4,898,816 | 3,014,656 | 1.625 |
| PLY F64 neighbors | 3,833,856 | 4,489,216 | 0.854 |
| STL1024 | 3,866,624 | 2,850,816 | 1.356 |

## Exact package evidence

Ten actual archives match 616 Rust members and ten READMEs byte for byte.
Twelve offline feature configurations build and execute from these archives.
The independent format and glTF conformance consumers each pass eight tests,
with one existing export-only skip in glTF. The focused Operation and Import
library nextest run passes 428 tests. Strict library Clippy, formatting and
Git diff checks pass. Machine-local raw reports and source freezes use
`lexical-output-and-lazy-index-20261122` under `target/review/format-depth-execution`.

## Source and consumer verification

On Rust 1.95.0, all-feature workspace nextest passes 3,114 tests with six
skips, and all 31 doctests pass. Strict all-target, all-feature workspace
Clippy and the pinned Assimp CTest controls pass. The independent Assets,
Scene, glTF conformance and renderer consumers pass 178, ten, eight and
52 tests. Assets and glTF each retain one skip. The renderer retains 31
native-adapter skips. The separate 512-cell Assets workflow passes. The fuzz
library passes 16 tests and all fuzz binaries check. Strict Assets and renderer
Clippy, workspace and consumer formatting, and Git diff checks pass.

## Remaining performance work

The five repeated timing breaches keep U9 open. The previous matched traces
locate the remaining Prepare work in edit materialization and completion.
STL Import still crosses the common construction and report path when first
mapping its code pages. Small Extract medians remain close to the comparison
dispersion. [Matched Prepare trace](2026-11-22-render-intent-and-field-slots.md#first-use-attribution-on-the-measured-worker)
· [Import page intervention](2026-11-22-display-and-placements-qualification.md#first-use-cost-in-the-current-stl-import)
