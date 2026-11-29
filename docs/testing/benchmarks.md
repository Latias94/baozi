# Multi-Format Scale Benchmarks

Measured on November 28, 2026 against Baozi `10b2d2fd42ac0bbaa06efe3f63ed839b59b9f2e4`
with the scale harness added and no importer, conditioning, or encoder changes. The host was
an Apple M4 Pro (10 performance and 4 efficiency cores, 48 GiB), macOS 27.2.1 arm64,
Rust 1.88.0, and Python 3.13.16. Each cell is the median of three fresh processes using the
locked Cargo bench profile with Baozi's default features plus `export`. The parallel build
also enables `parallel` and supplies a four-thread pool; serial does not compile in parallel
conditioning. These are warm-filesystem observations on a shared development host, not
performance guarantees.

## Baozi results

The generator writes the same nondegenerate triangle grid in seven formats. Each 50×50-cell
tile has 5,000 triangles and 2,601 positions. The five multi-mesh inputs use 20, 100, or 200
independent tiles. PLY is one indexed mesh; binary STL is one triangle-soup mesh with authored
facet normals and no shared position stream. This is a geometry workload without textures,
UVs, authored normals outside STL, animation, or sidecars. USD here is USDA, not USDC or USDZ.

Import time includes native file I/O, parsing, projection, and importer validation.
`Pipeline::max_quality()` targets `SceneSpace::GLTF`. Meshopt time is GLB export to bytes
and excludes writing the output file. Fixture generation and byte comparison are outside all
phase timers. Import RSS is from the import-only process and full RSS includes all three
phases and the output write. Speedup is the serial median divided by the parallel median
for conditioning only. All 63 serial/parallel pairs emitted byte-identical GLBs.

| Format | Triangles | Import ms | Import RSS MiB | Max quality ms (1 / 4) | Speedup | Meshopt ms (1 / 4) | Full RSS MiB (1 / 4) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| glTF (GLB) | 100,000 | 1.8 | 6.6 | 59.6 / 31.4 | 1.90× | 3.0 / 2.9 | 15.5 / 19.9 |
| FBX | 100,000 | 13.2 | 11.0 | 64.2 / 31.9 | 2.01× | 3.0 / 2.9 | 19.7 / 24.1 |
| COLLADA | 100,000 | 4.8 | 8.0 | 59.3 / 32.8 | 1.81× | 3.0 / 2.9 | 15.3 / 21.3 |
| USDA | 100,000 | 21.8 | 53.1 | 47.7 / 28.0 | 1.71× | 3.6 / 3.6 | 57.5 / 61.2 |
| OBJ | 100,000 | 14.6 | 12.1 | 58.8 / 31.3 | 1.88× | 2.8 / 2.9 | 20.8 / 25.7 |
| PLY | 100,000 | 3.3 | 7.9 | 64.5 / 65.3 | 0.99× | 2.7 / 2.7 | 63.1 / 63.4 |
| STL | 100,000 | 4.7 | 14.2 | 50.1 / 50.1 | 1.00× | 3.4 / 3.4 | 52.1 / 53.5 |
| glTF (GLB) | 500,000 | 8.1 | 25.2 | 283.3 / 149.6 | 1.89× | 13.5 / 13.7 | 53.3 / 62.8 |
| FBX | 500,000 | 61.0 | 38.5 | 284.7 / 150.7 | 1.89× | 14.1 / 14.3 | 68.2 / 75.5 |
| COLLADA | 500,000 | 23.4 | 36.3 | 282.4 / 149.0 | 1.90× | 14.1 / 14.0 | 63.3 / 72.9 |
| USDA | 500,000 | 112.3 | 249.7 | 237.0 / 137.5 | 1.72× | 17.5 / 17.5 | 249.7 / 253.5 |
| OBJ | 500,000 | 74.2 | 49.3 | 286.6 / 151.7 | 1.89× | 13.8 / 13.7 | 80.2 / 89.5 |
| PLY | 500,000 | 16.4 | 33.9 | 361.6 / 333.5 | 1.08× | 13.3 / 13.3 | 289.8 / 307.2 |
| STL | 500,000 | 23.0 | 58.1 | 307.5 / 294.6 | 1.04× | 17.2 / 17.0 | 230.9 / 250.9 |
| glTF (GLB) | 1,000,000 | 16.1 | 46.7 | 565.5 / 298.6 | 1.89× | 27.1 / 28.1 | 105.6 / 112.2 |
| FBX | 1,000,000 | 121.7 | 73.5 | 564.2 / 295.7 | 1.91× | 27.8 / 27.9 | 127.0 / 136.9 |
| COLLADA | 1,000,000 | 47.7 | 69.3 | 567.5 / 296.7 | 1.91× | 28.4 / 28.4 | 121.9 / 133.1 |
| USDA | 1,000,000 | 221.6 | 495.9 | 480.3 / 274.3 | 1.75× | 34.8 / 34.9 | 496.0 / 501.5 |
| OBJ | 1,000,000 | 149.7 | 95.8 | 570.8 / 306.1 | 1.86× | 27.3 / 27.4 | 159.2 / 168.8 |
| PLY | 1,000,000 | 32.3 | 62.8 | 772.5 / 709.6 | 1.09× | 26.3 / 26.5 | 570.5 / 595.3 |
| STL | 1,000,000 | 45.9 | 111.5 | 689.9 / 686.6 | 1.00× | 33.9 / 33.9 | 460.2 / 477.2 |

The largest gains are on the multi-mesh workloads. A single input mesh limits parallel
work in earlier passes, so the PLY and STL lanes do not establish a general scaling limit.
USDA already reaches 495.9 MiB in import alone, while PLY reaches 62.8 MiB on import
and 570.5 MiB over the full serial pipeline. These are different high-water marks, not a
measurement of the memory owned by either phase.

## FBX comparisons

Homebrew Assimp 6.0.5 (`assimp info <file> -r`) and the conformance oracle built against
ufbx `5955c5c0b042ac2dc6f32955ab206aaec0620cfc` received the same ASCII FBX bytes as
Baozi. All three reported the expected face count. The ufbx oracle also checked the draw
count, unit scale, and exact world bounds.

| Triangles | Baozi import ms | Baozi RSS MiB | Assimp import ms | Assimp wall ms | Assimp RSS MiB | ufbx oracle wall ms | ufbx RSS MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 100,000 | 13.2 | 11.0 | 16.4 | 46.3 | 68.8 | 12.2 | 5.8 |
| 500,000 | 61.0 | 38.5 | 80.5 | 141.5 | 364.8 | 24.3 | 19.6 |
| 1,000,000 | 121.7 | 73.5 | 161.3 | 200.7 | 728.9 | 43.4 | 36.7 |

Assimp's own import timer is shown alongside whole-process wall time, which includes scene
statistics. Raw Assimp stores three vertices per face here, whereas Baozi retains indexed
positions. The ufbx executable combines load with an oracle scan of transformed corners,
then frees the scene. Its wall time is not a separate `ufbx_load_file` timer. All RSS figures
are for whole processes including their native scene layouts, not equivalent retained-IR
costs. Neither comparator ran Baozi's conditioning passes or export. These observations
only describe this FBX workload, not relative performance across the supported formats.

## GLB compression comparison

`gltfpack` 1.3 (meshoptimizer `2111560a8f647c51d0707b5e677019753e6ea080`) reads the
uncompressed GLB exported from the same conditioned GLB scene that Baozi encodes. It uses
`-c -ce ext -kn -si 1 -vpf -vp 16 -vn 16`. The grid's float positions are exactly
representable at the selected precision and both outputs use signed normalized 16-bit normal
accessors. The normal filters, mesh processing, buffer layout, and container metadata still
differ. Both outputs use `EXT_meshopt_compression`. The `gltfpack` result was decoded with
Baozi and checked for the expected triangle count at every size.

| Triangles | Uncompressed GLB bytes | Baozi bytes | Baozi raw / compressed | gltfpack bytes | gltfpack raw / compressed | gltfpack wall ms | gltfpack RSS MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 100,000 | 1,860,112 | 461,076 | 4.03× | 315,768 | 5.89× | 33.4 | 12.0 |
| 500,000 | 9,300,800 | 2,316,460 | 4.02× | 1,477,776 | 6.29× | 84.4 | 53.2 |
| 1,000,000 | 18,602,460 | 4,641,288 | 4.01× | 3,139,336 | 5.93× | 148.1 | 106.8 |

The ratios use complete file sizes, not just encoded buffer views. `gltfpack` wall time
includes reading the GLB, its own mesh and encoding passes, and writing the output. Baozi's
meshopt column times encoding an in-memory `Scene`. No encoder speed ratio is implied.

## Sampled hot paths

Separate macOS `sample` captures at a 1 ms interval on the serial one-million-triangle
cases inform the next measurements. They are partial stack samples, not a phase timer or
an allocation trace.

- On GLB, `UnifyAndJoinVertices` accounted for 178 of 541 captured pipeline samples and
  `GenerateNormals` for 125. The weld path spent visible time hashing and comparing vertex
  keys. On STL, 331 of 609 pipeline samples were in the weld, with 117 under a single
  hash-table rehash stack. Test any targeted change against full vertex attributes and byte parity.
- On the single PLY mesh, `GenerateNormals` accounted for 330 of 764 pipeline samples,
  including 250 in a sort call tree. Investigate the normal-generation working set before
  spending effort on the PLY parser.
- The short USDA import capture showed typed mesh projection and layer-value destruction.
  Measure live allocations during their overlap before changing tokenization or claiming
  a particular source for the import RSS. On the sampled tail of FBX import, 49 of 59
  frames were in scene mesh assembly and 9 in the ASCII parser.

### Bounded weld table reservation

A follow-up limits the indexed weld table's initial reservation to 4,096 keys, the source
vertex and index counts, and the caller's remaining output quota. It also avoids growing
the table on a duplicate lookup when it is already at capacity. Unindexed data remains
incremental. On the same host, seven alternating runs per million-triangle case gave:

| Input | Conditioning before / after | Peak RSS before / after |
| --- | ---: | ---: |
| GLB | 583.3 / 560.3 ms | 104.0 / 106.1 MiB |
| STL | 719.9 / 704.1 ms | 462.8 / 460.2 MiB |

The before and after GLBs were byte-identical in all 14 pairs. The indexed case trades
roughly 2 MiB of process high-water mark for a 3.9% lower median on this tiled input.
The smaller STL difference can be sensitive to run-to-run variation.

### Staged export sink

On macOS arm64, the owned-byte and staged `ExportSink` paths each wrote a 525,000,084-byte
binary STL from the same synthetic scene. The owned sink peaked at 864.6 MiB RSS and the
staged file sink peaked at 362.5 MiB, a 58% reduction for this workload. An opt-in sink
can use the same path for standalone USDA and USDC layers. USDZ buffers the root Crate
layer to assemble the package. [Staged sink contract](../../crates/baozi-export/README.md)

## Reproduce

Run from the workspace root. Use a new artifact directory for each run.

```sh
/opt/homebrew/bin/python3.13 scripts/run_scale_profile.py \
  --threads 4 --artifact-root target/scale-artifacts/local-m4 \
  --assimp /opt/homebrew/bin/assimp \
  --ufbx-oracle /tmp/baozi-wave5-ufbx-oracle \
  --gltfpack /tmp/baozi-wave5-gltfpack-build/gltfpack
```

To build the pinned oracle elsewhere, set `UFBX` to the checkout at the revision above
and compile the existing conformance oracle. For `gltfpack`, use the named meshoptimizer
revision and build the CMake `gltfpack` target in Release mode with `MESHOPT_BUILD_GLTFPACK=ON`.

```sh
cc -O2 -I "$UFBX" tools/consumers/fbx-conformance/tests/oracle.c \
  "$UFBX/ufbx.c" -lm -o /tmp/baozi-ufbx-oracle
```

Comparators are optional and not installed by the schedule. `report.json` contains the raw
samples, commands, fixture digests, and comparator binary digests. See the
[scale-profile policy](scale-profile-policy.md) for baseline selection and alert thresholds.
