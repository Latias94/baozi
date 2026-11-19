# Revalidate import, conversion and evaluation repairs

The independent repair review supplied models that reveal lost geometry,
changes in alpha coverage, and unnecessary parser or edit work. The
[glTF differential](2026-11-19-gltf-coverage-and-position-sources.md) records
the three-way results for masks and selected positions separately.

## glTF camera and animation boundaries

The same nine inputs ran through Khronos Validator `2.0.0-dev.3.10`, the
pinned F32 Assimp 6.0.6 and the before/after public Baozi observers. The
remaining 46 differential inputs retain their acceptance and every recorded
successful value. Those include the eight unchanged official sample assets.

| Input | Validator errors / warnings | Assimp 6.0.6 | Previous Baozi | Current Baozi |
| --- | ---: | --- | --- | --- |
| Orthographic near `0` | 0 / 0 | `0` | `0` | `0` |
| Orthographic near `1e-50` | 0 / 0 | `0` | `0` | `UnsupportedFeature: camera-projection` |
| Orthographic near `1e-40` | 0 / 0 | `9.99994610111476e-41` | Same | Same |
| Orthographic near `-1e-50` | 1 / 0 | `0` | `InvalidDocument` | `InvalidDocument` |
| Core translation | 0 / 0 | One animation | One animation | One animation |
| Required animation pointer | 0 / 0 | One core node channel | `InvalidDocument` | `UnsupportedFeature: required-extension` |
| Optional animation pointer | 0 / 0 | One core node channel | `InvalidDocument` | Accepts, no core clip |
| Unknown core animation path | 0 / 1 | One core node channel | `InvalidDocument` | `InvalidDocument` |
| Pointer path without payload | 0 / 0 | One core node channel | `InvalidDocument` | `InvalidDocument` |

The Validator reports `INCOMPLETE_EXTENSION_SUPPORT` for both valid pointer
fixtures. The extension specification requires a pointer payload, forbids a
node on that target, and defines the core fallback for an optional pointer.
Baozi checks that envelope and the core references. It preserves the core
channel, key data, duration and source ordinal in a mixed clip, and issues its
existing diagnostic for the uninterpreted optional extension. Assimp's four
core target paths leave an unrecognized path at its default translation. A
second observer verifies one node channel, zero morph channels and 1,000
duration ticks on each of the five animation inputs.
[Khronos extension rules](https://github.com/KhronosGroup/glTF/blob/8846b1aa225dd8430322c03150919df47e3122ae/extensions/2.0/Khronos/KHR_animation_pointer/README.md#extension-usage)
· [Pinned Assimp animation decoder](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/AssetLib/glTF2/glTF2Asset.inl#L1953-L1969)
· [Pinned Assimp target defaults](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/AssetLib/glTF2/glTF2Asset.h#L1003-L1008)

The glTF nextest run passes all 571 tests. In the first run the new mixed
fixture selected the intentionally absent sidecar sampler. Swapping the
fixture's sampler references restores the intended division: only the ignored
pointer refers to that sidecar. The current observer SHA-256 is
`37370dfbbf3fbe50753117e9f92784bd225731d3a2347360b0b1fe152a598ba9`.
The `camera-pointer` fixture and result records are in
`target/review/format-depth-execution/gltf-validator-differential-20261119`.

## Application evaluation

The skin evaluator retains both parts of cancelling weighted affine terms
through the world position and the instance inverse transform. The sample
with one joint mapping `x` to `2^53*x - 2^53` and one identity influence now
retains the middle vertex at `x=0.5` and the triangle area at `0.25`. The
device plan packs the same three positions. The device test supplies the
known positive diagonal frame. Frozen-weight frame evaluation has its own
conditioning contract and rejects that extreme scale. The prior cancelling
`+2^54` and `-2^54` translation case still retains positions, frames and
non-unit influence weights.

Linear quaternion interpolation uses the sign of the exact sum of the four
authored F32 products. Both encodings of the `-2^-58` shortest-arc fixture
now reach world Y `+0.9990234373` within `1e-9`. An exact half turn follows
the authored sign. This uses Assimp's strict-negative hemisphere convention
with an exact source sign. The cubic evaluator still operates on its
authored component derivatives.

Static TRS and exact animation keys now compose matrices with the same
Core arithmetic. For `q = (2, 9, 3, 6) × 1437/16384`, the equal products
`xy` and `wz` cancel before division by the squared norm. Their previous
rounding residue became world X `2` under parent X scale `2^55`. The public
base-pose bounds and detached evaluation now return exact X `0` with
Y `0.8` and Z `0.6` for unit Y, including sign-equivalent STEP keys. The
source-read quaternion bits are unchanged. Core's 31 focused tests and
the 45 Assets evaluation and world-bounds tests pass.

The morph evaluator now retains addition residuals while applying weighted
displacements to the base attribute. The preceding evaluator lost vertex
`x=1` under cancelling `+2^54` and `-2^54` terms and collapsed the test
triangle. The new evaluation preserves the base triangle and a separate
`0.25` displacement in both orders of the opposed terms. Position-only and
frozen-weight evaluation agree, and the device plan packs the same positions
and frame. This check uses the device's CPU-side packing path.

The preceding Assets run passes 163 nextest cases with one skip. The morph
follow-up passes strict Assets and renderer Clippy. The renderer passes 43
CPU/default cases with 26 explicit-adapter tests skipped. These
tests execute the evaluator and device packing paths. GPU readback requires
the explicit-adapter suite.

## OBJ material names

A private name index addresses the existing stable name vector. The source
parser keeps the consecutive-name shortcut and charges bounded comparisons
through its normal metered storage and control. The index has logarithmic
lookup in distinct names. Actual bindings keep first-use order. Assimp also
uses a separate name lookup and material order, with a hash table for lookup.
[Assimp OBJ material lookup](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/AssetLib/Obj/ObjFileParser.cpp#L714-L743)

The public import probe varies the number of names and moves only the unused
`usemtl` references at the end. Each pair has the same OBJ byte length, MTL,
material bindings and observed geometry. The table gives the smallest
successful `max_work_units` for each input. The immediately lower ceiling
is rejected. The old worker is the `a667a919` release probe. The new worker
is the ordinary public entry from the debug Assets test build containing
`5b6d5c93`. Work budgets are semantic units.

| Names | Old early / late | Indexed early / late |
| ---: | ---: | ---: |
| 64 | 79,286 / 134,838 | 62,365 / 61,917 |
| 128 | 220,224 / 446,016 | 133,013 / 133,909 |
| 256 | 667,800 / 1,578,136 | 273,941 / 272,149 |
| 512 | 2,261,151 / 5,916,831 | 572,084 / 572,084 |

The integration test also compares the position values, indices and authored
material of every emitted primitive in both input orders. Machine-local
input hashes and observed thresholds are in
`target/review/format-depth-execution/obj-material-name-index-20261119-cases`.

A separate elapsed-time test builds both release workers from `7d5cca51`
using the same isolated source path and build settings. The reference
replaces only the production lookup sites in `obj.rs` with the version
before `5b6d5c93`. Its unused index module is outside the compiler's module
graph. The ordinary Assets file workflow uses its unchanged Import clock,
with three excluded and twenty retained fresh children per row. The second
round reverses both case and binary order. Model summaries, draw and vertex
counts, material and image counts, bounds and losses agree across both
versions and both input orders. The public integration test supplies the
separate bit-for-bit geometry and material binding checks.

| 512 distinct materials | Before, µs R1 / R2 | Indexed, µs R1 / R2 |
| --- | ---: | ---: |
| Alternate the first two names at the end | 2,880.5 / 2,797.0 | 1,605.0 / 1,937.0 |
| Alternate the last two names at the end | 5,306.0 / 5,332.0 | 1,575.5 / 1,592.5 |

Both gains exceed both variants' IQRs in each round. All four 512-name
paths have the same 2,557,433-byte Import peak. The [32-row export](2026-11-19-repair-revalidation-material-name-timing.csv)
gives the absolute timings and IQRs for 64, 128, 256 and 512 names. This
is a Baozi before/after benchmark on these sidecar inputs. The Assimp
comparison below uses the original 14 cases and clocks.

## OBJ normal continuity

The same `s 1` tetrahedron now produces the same smooth normal at all twelve
corners with uniform UV width and with alternating two- and three-lane UVs.
The draw partitions still expose their declared UV widths and original values.
The shared accumulation uses the authored `v` ordinal and positive smoothing
group within a consecutive surface run. Equal coordinates with different `v`
ordinals remain independent, and `s off` remains hard. This matches the
independent observation that Assimp preserves the normal across the UV-width
change.

Only selected partitions that actually share a smoothing contribution get
shared Corner normals. Two triangles in different positive groups keep their
Face normals and still support explicit Face-domain tangent generation.
An interleaved hard partition's first degenerate face keeps priority over a
later shared member's degenerate face. Shared cancellation of opposing normals
still produces a numerical failure. The same tests cover an explicit subset,
polygon lowering, retained authored normals, and failure without publication
at both work and storage limits.

The focused Core, Import, OBJ and Postprocess suite passed 1,883 tests with
six skips using Rust 1.95.0, run `90344e8c-3a45-4432-a078-b9c8715c3962`.

## Shared runtime

The geometry edit table and the temporary sorted selection charge the
operation's scratch row. A live unsubmitted edit table now triggers the
same terminal live-storage check as other scratch owners. A zero scratch
budget refuses the table with output budget available. A released table lets
the no-output route finish at the original generation.

An exact signed axis permutation skips face replay for position rounding.
A public comparison with 32 and 4,096 references to the same
triangle consumes equal conversion work and preserves every index and
converted position. Unit rescaling still qualifies its rounded geometry.

The exact-length stream allocator uses the declared final capacity. Three
GLBs that differ only in unused padding now fit the same 1,310,720-byte
live limit, with the same triangle readback.

| Exact stream bytes | Import peak live bytes |
| ---: | ---: |
| 1,048,572 | 1,070,004 |
| 1,048,576 | 1,070,008 |
| 1,048,580 | 1,070,012 |

The 1,048,580-byte file previously attempted 2,097,152 bytes of primary
backing and was refused. Streams without an exact length retain a partial
chunk in the existing read buffer when it would require growth. A full chunk
uses geometric growth. At EOF the final short chunk uses exact remaining
capacity. Accurate hints, stale hints and unknown lengths all return the same
triangle and peak of 1,070,012 bytes on the larger file. This leaves the
transactional replacement policy with the actual cache and table owners.
Import passes 507 tests and the public control suite passes ten, including
partial reads, interruption, cancellation, and EOF contracts.

The acquired resource array now belongs to the eventual Import report from
the first actual acquisition. The private adjacency array begins at the
first dependency request. Finalization admits any request table, polls, and
moves the original acquired allocation and reservation. A primary-only
import begins no adjacency allocation. An unfunded request table still
rejects with the acquired and request rows at their original addresses.

The change passes all 507 Import tests and strict Import Clippy. A paired
comparison of two exact ordinary executables differs only in the two
production graph files. It runs the 32 memory paths twice with the order
reversed. Zero gains and zero regressions exceed both versions' IQRs in
both rounds. STL1 Import changes from `58.0210 / 59.5215` to
`59.3535 / 58.1255` µs. The file workflow's import peaks change from
24,608 to 24,536 bytes on GLB1 and from 6,701 to 6,629 bytes on F64 PLY.
STL1, GLB32 and both 512-material OBJ sidecar inputs retain their previous
operation peaks and reported geometry. The experiment removes one assembly
copy; it leaves the primary STL1 latency gap open. The paired data is in
`target/review/format-depth-execution/acquired-resource-owner-20261119-*`.

## Integrated comparison

The ordinary worker for `7d5cca51` has SHA-256
`91f29584d75de5b3169cf7f17f7fb12e50e3b585fa5ad2d4715b1bb15d9022c0`.
All 607 runtime inputs match the committed source. Both original 110-path
rounds retain twenty successful fresh children per path and engine, with
every model and scalar-width check passing. The pinned Assimp F32 control
passes ten CTest cases and the F64 control passes seven. Baozi is faster on
58 paths in each round and within 1.2× on 68 and 67. There are 11 and 10
paths above 3×, with nine in both rounds. The [complete comparison](2026-11-19-repair-revalidation-complete-lanes.csv)
records both engines' medians and IQRs for every path.

| Memory endpoint | Baozi, µs R1 / R2 | Assimp, µs R1 / R2 | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 30.5205 / 29.8125 | 5.0835 / 5.2920 | 6.00 / 5.63 |
| STL1 Import | 70.9160 / 68.9790 | 15.3750 / 15.6455 | 4.61 / 4.41 |
| GLB32 Import | 265.1460 / 279.2085 | 153.9790 / 164.3125 | 1.72 / 1.70 |
| Grid128 Pipeline | 10,298.3960 / 10,320.8125 | 8,640.6250 / 8,563.0415 | 1.19 / 1.21 |
| OBJ16384 Extract | 43.1040 / 44.2080 | 170.7285 / 180.2290 | 0.25 / 0.25 |

The two OBJ1 Prepare modes and STL1 memory Import remain above 3× in both
rounds. GLB1, STL1 and PLY1 Extract also exceed 3× in file and memory mode.
For example, STL1 memory Extract is 1.6250 / 1.9375 µs versus
0.4165 / 0.4580 µs. The earlier integrated worker touched 40 main-image
fault pages during STL1 Import versus three for Assimp, with 84,323 versus
86,430 traced instructions. An earlier same-binary intervention established
a contribution from first-touch residency. Its magnitude for the current
binary remains unmeasured. The one-face normal subtrees measured 3,620
versus 4,471 instructions, while complete Prepare measured 29,645 versus
7,918. The excess instructions belong to the surrounding transaction and
its first-use path on that worker. The resource arena treatment removes one
allocation and copy. The ordinary STL1 gap remains open.
[Native endpoint attribution](2026-11-19-integrated-primary-attribution.md)

The five independent Darwin whole-child measurements use three children per
engine and the original Pipeline inputs. Their medians in bytes are below.
[Five-case export](2026-11-19-repair-revalidation-rss.csv)

| Case | Baozi bytes | Assimp bytes | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15,728,640 | 26,886,144 | 0.585 |
| Grid128 | 25,591,808 | 38,060,032 | 0.672 |
| GLB32 | 4,931,584 | 3,063,808 | 1.610 |
| F64 PLY | 3,833,856 | 4,440,064 | 0.863 |
| STL1024 | 3,964,928 | 2,818,048 | 1.407 |

The original timing acceptance remains open. The five memory ratios pass
3×, and GLB32 and STL1024 remain above 1.2×. The raw observations and
source fingerprints use the `repair-revalidation-final-20261119-` prefix
under `target/review/format-depth-execution/`.

## Integrated source verification

Rust 1.95.0 workspace nextest passed 3,083 tests with six skips, and all 32
doctests passed. Strict workspace Clippy passed for all targets and features.
The excluded consumers passed 164 Assets tests, ten Scene tests and eight
glTF conformance tests. Assets and conformance each had one skip. The
renderer passed 43 tests with 26 explicit-adapter cases skipped. The fuzz
library passed 16 tests and every fuzz binary checked. Workspace, Assets and
renderer formatting and the diff check passed.

The offline package rehearsal verified 621 Rust members against the exact
source across ten archives. Twelve configurations built and ran from those
archives. The independent format passed eight tests and the extracted glTF
conformance consumer passed eight with one ignored. The verification receipts
name the `7d5cca51` source and its 1,084 frozen inputs.
