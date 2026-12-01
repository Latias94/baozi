# Multi-Format Scale Benchmarks

## December 1 release candidate

The profile ran against `0b713eb5` on an Apple M4 Pro with macOS 27.2.1 arm64 and
Rust 1.95.0. The harness ran three fresh processes per mode across seven formats and
three sizes (100,000, 500,000, and 1,000,000 triangles). The pooled path used eight
threads. All 63 serial and pooled GLB pairs were byte-identical. The tables show medians.

### Import and conditioning at one million triangles

| Format | Import ms | Import RSS MiB | Max quality ms, serial / pooled | Meshopt export ms, serial | Full RSS MiB, serial / pooled |
| --- | ---: | ---: | ---: | ---: | ---: |
| glTF (GLB) | 14.9 | 35.4 | 546.7 / 237.5 | 28.5 | 92.7 / 98.8 |
| FBX | 131.4 | 53.7 | 541.1 / 218.5 | 29.0 | 110.7 / 109.6 |
| COLLADA | 42.3 | 49.9 | 536.3 / 218.7 | 29.2 | 103.3 / 105.3 |
| USDA | 171.4 | 84.0 | 423.0 / 202.0 | 38.4 | 108.7 / 119.2 |
| OBJ | 143.8 | 67.1 | 662.3 / 233.4 | 29.0 | 130.2 / 132.2 |
| PLY | 33.3 | 44.8 | 598.3 / 531.2 | 27.9 | 216.1 / 265.6 |
| STL | 44.4 | 98.4 | 523.2 / 454.9 | 36.4 | 237.4 / 274.2 |

The same machine and Rust toolchain recorded one pre-compaction sample with the workspace
split applied. At one million triangles, USDA import peak RSS was 473.5 MiB in that sample
and 84.0 MiB in this run. The full serial PLY pipeline went from 560.0 to 216.1 MiB and
binary STL from 449.4 to 237.4 MiB. Each input digest and compressed GLB digest matched its
baseline. The three baseline values are single observations.

### ASCII FBX probe at one million triangles

| Tool | Import ms | Whole-process wall ms | Peak RSS MiB |
| --- | ---: | ---: | ---: |
| Baozi | 131.4 | — | 53.7 |
| Assimp 6.0.5 `info -r` | 167.5 | 232.6 | 729.2 |
| ufbx at `5955c5c0b042`, oracle | — | 75.3 | 36.7 |

Assimp reports its own import time and prints scene statistics. The ufbx wall time also
includes its bounds scan and cleanup. Each RSS value is a process peak. The gltfpack
geometry and texture measurements below are from the earlier profiles.

### Texture payloads and delivered GLB size

Each pinned sample was converted three times per profile and read back in Strict mode.
Each profile produced identical bytes across its three runs. The UASTC columns use
the same full mip chain, with Zstd applied per mip. The Web preset emits JPEG on these
opaque-color samples and applies meshopt to the geometry. These settings give different
texture representations and reconstruction quality.

| Sample | UASTC image / GLB bytes | UASTC + Zstd image / GLB bytes | Web preset image / GLB bytes |
| --- | ---: | ---: | ---: |
| BoxTextured (256 × 256, 9 mips) | 87,760 / 90,040 | 17,294 / 19,576 | 9,421 / 12,388 |
| CesiumMan (1024 × 1024, 11 mips) | 1,398,528 / 1,686,052 | 282,547 / 569,948 | 125,487 / 370,648 |

## November 28 scale profile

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

## November 30 follow-up

The comparison baseline is `5637f921`. The native runs use the same M4 Pro host, Rust 1.88.0,
and three repetitions per input. The scale profile supplies an eight-thread host pool to both
the importer and the conditioning pipeline. All 63 serial/parallel pairs emitted identical GLBs,
and all 21 output hashes matched the baseline. The baseline comparison found no alerts across
168 timing and RSS metrics. This is the scale policy's threshold, not a claim that every sample
uses exactly the same memory.

### Import and conditioning at one million triangles

| Format | Import ms, baseline serial / updated serial / pooled | Updated max-quality ms, serial / pooled | Conditioning speedup | Updated meshopt export ms, serial | Full RSS MiB, serial / pooled |
| --- | ---: | ---: | ---: | ---: | ---: |
| glTF (GLB) | 17.2 / 16.4 / 16.8 | 561.5 / 251.6 | 2.23× | 26.8 | 99.7 / 125.8 |
| FBX | 138.4 / 127.4 / 119.3 | 554.7 / 246.4 | 2.25× | 27.6 | 126.6 / 147.5 |
| COLLADA | 48.8 / 44.3 / 45.0 | 556.9 / 246.6 | 2.26× | 27.7 | 124.3 / 144.0 |
| USDA | 232.0 / 219.6 / 225.0 | 458.5 / 236.3 | 1.94× | 35.2 | 496.1 / 506.2 |
| OBJ | 154.0 / 145.9 / 148.0 | 570.0 / 248.7 | 2.29× | 27.2 | 159.7 / 171.0 |
| PLY | 34.2 / 34.7 / 34.6 | 694.6 / 630.7 | 1.10× | 26.5 | 579.4 / 633.3 |
| STL | 47.7 / 46.4 / 46.4 | 520.0 / 441.9 | 1.18× | 33.8 | 455.1 / 500.2 |

These files include one uncompressed primitive per glTF mesh, ASCII FBX, and USDA without
authored primvars. They do not isolate the new parallel decoders. Separate fresh-process
probes use the same grid with multiple primitives in one GLB mesh, zlib-compressed arrays
in binary FBX, or indexed face-varying primvars in USDA:

| Input | Triangles | Import ms, serial / pooled | Import peak RSS MiB, serial / pooled |
| --- | ---: | ---: | ---: |
| One GLB mesh, 200 primitives | 1,000,000 | 15.5 / 6.7 | 46.5 / 47.0 |
| Same mesh with meshopt | 1,000,000 | 34.1 / 8.8 | 43.2 / 43.7 |
| Binary FBX with compressed vertices and indices | 1,000,000 | 65.1 / 40.6 | 68.1 / 69.9 |
| One USDA mesh, four UV streams and display color | 100,000 | 68.7 / 66.5 | 175.1 / 175.6 |

The ASCII tokenizer's bit-exact parsing shortcut reduced median short fixed-point `f64`
conversion from 6.39 to 4.27 ns/token on this host under Rust 1.88 `-O`. Wide mantissas with
a negative exponent were about 4% slower than the standard parser in the same microbenchmark.
Neither result measures scanning, projection, or validation.

### Weld, QEM, and direct export

The standalone probes alternate baseline and updated binaries. Their timers start after
import, and their RSS is the peak for the whole process.

The weld now keeps compact fingerprints in its hash table and consults representative rows for
exact equality, including hash collisions. Growing the table no longer hashes each stored
vertex's full attribute streams. QEM updates an existing edge with a single table lookup.
Sampled QEM stacks include edge insertion, feature classification, and quadric construction, so
the edge change only affects one part of simplification. The meshopt exporter projects non-vertex
domains directly from the input primitive instead of cloning it into a temporary scene.

| Triangles | STL weld ms, before / after | STL weld RSS MiB, before / after | PLY QEM ms, before / after | STL to meshopt GLB ms, before / after | GLB RSS MiB, before / after |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 100,000 | 26.0 / 21.2 | 24.1 / 23.0 | 331.3 / 329.9 | 35.7 / 26.6 | 32.8 / 23.0 |
| 500,000 | 243.1 / 121.1 | 142.7 / 101.2 | 2,143.8 / 2,141.8 | 241.8 / 136.8 | 180.6 / 110.1 |
| 1,000,000 | 492.9 / 250.3 | 280.3 / 193.1 | 4,275.1 / 4,179.4 | 506.1 / 273.9 | 350.7 / 215.1 |

QEM kept half the triangles with `SimplifyMesh::default()`. At one million triangles its peak
RSS was 645.3 / 644.8 MiB. Direct GLB export uses the STL's authored facet normals, an assigned
glTF space, and the staged file sink, with no conditioning pass beforehand. The million-triangle
GLB was byte-identical before and after, and identical through `export_to_bytes` and the file sink.
Owned bytes peaked at 215.0 MiB after the change, effectively tied with the file sink on this
compressed case. The much larger binary STL case above shows what streaming saves when the
owned output would otherwise dominate the high-water mark.

| Triangles | USDZ export ms | USDZ peak RSS MiB | USDZ bytes |
| ---: | ---: | ---: | ---: |
| 100,000 | 34.8 | 21.3 | 5,829,185 |
| 500,000 | 95.6 | 87.3 | 29,141,857 |
| 1,000,000 | 256.5 | 167.0 | 58,282,804 |

USDZ starts with the imported tiled GLB and writes through the staged file sink. The
million-triangle USDZ is byte-identical to the baseline. This measures the existing encoder
and packaging cost, not a new USDZ speedup.

### Parallel image working sets

Twelve 1024×1024 JPEG images use the pinned `CesiumMan` texture. The median is from seven
fresh processes per setting. The timer covers the pass, and RSS includes the whole process.
Both passes produced identical bytes at every pool size. An eight-thread pool still admits
at most four concurrent images.

| Pass | Serial ms / MiB | Two threads ms / MiB | Eight threads ms / MiB |
| --- | ---: | ---: | ---: |
| Decode to RGBA8 | 72.8 / 69.2 | 39.6 / 81.5 | 22.2 / 98.2 |
| Transcode to lossless WebP | 118.1 / 31.0 | 59.1 / 40.5 | 30.9 / 76.1 |

Reusing the RGB allocation during RGBA expansion and freeing the RGBA plane before opaque
WebP encoding saved 12.0 MiB and 10.0 MiB of pooled RSS in paired runs. Overlapping codec
working sets still increase peak RSS compared with serial. Two workers offer a smaller
increase here. Omit the pool for image passes when the serial peak is the memory ceiling.

### November 30 texture sizes

The pinned Khronos `BoxTextured` and `CesiumMan` fixtures have one 256×256 and one 1024×1024
texture, respectively. Baozi uses `convert --texture-format webp` or
`convert --texture-format ktx2 --mipmaps`. The texture-enabled gltfpack 1.3 build uses the
meshoptimizer revision above, Basis Universal `88e813c46b3ff42e56ef947b3fa11eeee7a504b0`,
and libwebp 1.6.0 (`991170bbab3e6afc74666d124f3f1dc7be942cd0`). The comparison uses
`-noq -si 1 -kn -km -ke -tq 8 -tj 1` with `-tw` or `-tu`.

| Input | Texture | Image bytes, Baozi / gltfpack | GLB bytes, Baozi / gltfpack |
| --- | --- | ---: | ---: |
| BoxTextured | WebP | 13,218 / 4,624 | 15,492 / 6,900 |
| BoxTextured | UASTC KTX2 | 87,760 / 16,481 | 90,040 / 18,772 |
| CesiumMan | WebP | 362,444 / 62,586 | 649,836 / 216,592 |
| CesiumMan | UASTC KTX2 | 1,398,528 / 264,630 | 1,686,052 / 418,644 |

Baozi used lossless WebP (`VP8L`) and gltfpack used lossy WebP (`VP8`). Both KTX2 files have
full mip chains. In this historical run gltfpack used Zstandard supercompression and Baozi
wrote plain UASTC. The GLB sizes include each tool's geometry and metadata representations.

## Reproduce

Run from the workspace root. For the December 1 profile, set `ARTIFACT_ROOT` to a new
artifact directory and `UFBX_ORACLE` to the compiled oracle.

```sh
/opt/homebrew/bin/python3.13 scripts/run_scale_profile.py \
  --threads 8 --repeats 3 --triangles 100000 500000 1000000 \
  --artifact-root "$ARTIFACT_ROOT" --assimp "$(command -v assimp)" \
  --ufbx-oracle "$UFBX_ORACLE"
```

For cohort comparisons, pass the earlier run's `report.json` with `--baseline`. Do not
compare reports from different thread counts or input digests. Use `--threads 4` and
`--gltfpack "$GLTFPACK"` for the November 28 comparator settings.

To build the pinned oracle elsewhere, set `UFBX` to the checkout at the revision above
and compile the existing conformance oracle. For `gltfpack`, use the named meshoptimizer
revision and build the CMake `gltfpack` target in Release mode with `MESHOPT_BUILD_GLTFPACK=ON`.

```sh
cc -O2 -I "$UFBX" tools/consumers/fbx-conformance/tests/oracle.c \
  "$UFBX/ufbx.c" -lm -o "$UFBX_ORACLE"
```

For texture sizes, build the CLI and repeat these commands with the pinned
`BoxTextured` and `CesiumMan` glTF inputs from the
[consumer fixtures](../../tools/consumers/assets/fixtures/README.md).
The embedded image's `bufferView.byteLength` is the payload size.

```sh
cargo +1.95.0 build --locked --release -p baozi-cli
target/release/baozi convert "$SOURCE_GLTF" "$ARTIFACT_ROOT/uastc.glb" \
  --texture-format ktx2 --ktx2-supercompression none --mipmaps
target/release/baozi convert "$SOURCE_GLTF" "$ARTIFACT_ROOT/uastc-zstd.glb" \
  --texture-format ktx2 --ktx2-supercompression zstd --mipmaps
target/release/baozi convert "$SOURCE_GLTF" "$ARTIFACT_ROOT/web.glb" --preset web
target/release/baozi inspect "$ARTIFACT_ROOT/web.glb" --strict
```

Comparators are optional and not installed by the schedule. `report.json` contains the raw
samples, commands, fixture digests, and comparator binary digests. See the
[scale-profile policy](scale-profile-policy.md) for baseline selection and alert thresholds.
