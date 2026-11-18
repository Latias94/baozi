# Copy public spatial fields from their validated owner

Complete the same public-read responsibility cut as the direct node getters.
`CameraRef::projection`, `LightRef::definition` and `ValidatedScene::space`
previously constructed a whole semantic Scene view to retrieve values already
owned in validated spatial storage. Copy the actual projection/definition and
all six space fields directly. The source change is confined to
`api/read/spatial.rs`; it adds no cache, stored state, unsafe access, proof,
public signature or compatibility route.

Generation/range checks and absent-row assertions remain. Camera intrinsic
axes, optional planes/aspect, light kind/emission/range/cones and partial or
unknown space remain the original values, including their float bits. No
constructor, normalization, default inference or coordinate conversion is
performed during reading. The spatial semantic bridge remains live for
snapshot digest, preview and metered traversal and is not deleted.

This source cut follows a bounded audit of the actual stored values and
Assets calls. Those calls previously constructed C + L + 1 complete views
per successful extraction. That is a source-level count, not an elapsed price.
The new complete campaigns below are not a matched isolated treatment, so
their nominal differences do not establish a spatial speedup or regression.

## Current-source verification

The reference is the fully qualified `476f7a69` source, runtime `42f25f72`
plus the test-only alias `5ad4465a`. Only one production file changes after
that qualification. The new ordinary executable SHA-256 is
`2bed7b760d03d2d93606878c7401aa8ac66fcf1572a1a07571e122ce6184b024`,
with the same 602 runtime and 1,069 qualification inputs and unchanged
compiler/allocator/flags/caller/workloads/clocks.

Core/Postprocess all-feature nextest passes 1,114 tests with six existing
skips, run `b98fa759-8acf-410b-b957-038c1e70adad`. This includes current
spatial snapshots, public field reads, unknown conventions, authored bits,
attachments and converted camera/light behavior. Strict all-target/all-feature
Core Clippy passes. The Assets all-feature run passes 146 tests/one existing
skip, including spatial output, direct node copying and the allocation-metrics
UV regression. Workspace formatting and ordinary release build pass.

The preceding complete workspace 2,962/six skips, thirty doctests, strict
workspace/Assets, Scene and fuzz results remain bound to their exact source
in the [integration report](2026-11-19-library-depth-qualification.md).
They are not claimed as rerun after this one-file reader change. Actual new
packages match all ten archives' 613 Rust members and ten READMEs; twelve
feature configurations, independent-format eight and direct glTF eight/one
existing ignore pass. All task agents/toolchains/collectors are terminal
before ordinary timing begins.

## Final complete time values

Both rounds of the original fourteen models/110 paths pass every model and
precision oracle. Each path retains twenty successful fresh children per
engine. Baozi is faster on 59 paths in each round; 68/66 are within 1.2x.
There are 42/44 above 1.2x, 42 repeating, and 7/10 above 3x, seven repeating.
The [complete 220-row export](2026-11-19-direct-spatial-complete-lanes.csv)
retains both endpoint IQRs and every path.

Memory endpoint values are microseconds, round one / round two:

| Path | Baozi | Assimp | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 28.1660 / 28.2920 | 4.9790 / 4.7080 | 5.657 / 6.009 |
| STL1 Import | 58.2290 / 66.7085 | 14.0625 / 15.5835 | 4.141 / 4.281 |
| GLB32 Import | 270.1045 / 284.6875 | 160.8125 / 154.3960 | 1.680 / 1.844 |
| Grid128 Pipeline | 10,381.4795 / 10,471.4375 | 8,575.0000 / 8,522.3745 | 1.211 / 1.229 |
| OBJ16384 Extract | 42.4375 / 41.9375 | 181.9585 / 178.5415 | 0.233 / 0.235 |

All seven repeated timing failures remain explicit:

| Case / stage / IO | Baozi microseconds, R1 / R2 | Assimp microseconds, R1 / R2 |
| --- | ---: | ---: |
| GLB1 Extract file | 2.3335 / 2.2920 | 0.7500 / 0.7290 |
| OBJ1 Prepare file | 28.0000 / 27.2920 | 4.5210 / 4.5415 |
| OBJ1 Prepare memory | 28.1660 / 28.2920 | 4.9790 / 4.7080 |
| PLY1 Extract file | 1.7910 / 1.6250 | 0.4380 / 0.4585 |
| PLY1 Extract memory | 1.7080 / 1.6455 | 0.4790 / 0.5000 |
| STL1 Extract memory | 1.4375 / 1.7080 | 0.4170 / 0.5000 |
| STL1 Import memory | 58.2290 / 66.7085 | 14.0625 / 15.5835 |

Round two also exceeds 3x on GLB1 memory Extract, F64 PLY memory Extract
and STL1 file Extract. Their complete values remain in the export; they
are not dropped or averaged into another endpoint.

## Final whole-child memory

The unchanged five-case Darwin whole-child peak-RSS method retains three
successful children per engine/case. All ratios pass 3x; GLB32 and STL1024
remain above the 1.2x aspiration. The [five-row export](2026-11-19-direct-spatial-rss.csv)
contains actual byte medians.

| Case | Baozi bytes | Assimp bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15,630,336 | 26,886,144 | 0.581 |
| Grid128 | 25,444,352 | 38,060,032 | 0.669 |
| GLB32 | 4,866,048 | 3,047,424 | 1.597 |
| F64 PLY | 3,751,936 | 4,472,832 | 0.839 |
| STL1024 | 3,883,008 | 2,801,664 | 1.386 |

The original timing goal and U9 remain active. This completes the confirmed
public spatial-reader redundancy without another architecture or validation
framework. It does not establish a complete causal account or repair of the
remaining tiny OBJ/STL first-use gap. The concrete payload, input-copy, node
read, observation ownership and application allocation findings retain their
separate evidence and do not become claims about language or threading.
