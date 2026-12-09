# Baozi fuzz targets

The 21 cargo-fuzz targets exercise public Baozi APIs. Format targets select the relevant
`FormatImporter`. URDF and MJCF also use the built-in plugins for nested meshes. The lifecycle target runs `Pipeline` steps on the
owned `Scene`. The round-trip target writes asset bundles in memory and reimports the primary and
its sidecars. The targets share their input drivers with the deterministic regressions.

| Target | Input and coverage |
| --- | --- |
| `stl_import` | Raw ASCII or binary STL. |
| `obj_import` | Raw OBJ, optionally followed by a NUL and the bytes of `fuzz.mtl`. |
| `ply_import` | Raw ASCII or binary PLY. |
| `gltf_import` | Raw GLB starting with `glTF`, or JSON glTF optionally followed by a NUL and the bytes of `buffer.bin`. |
| `threemf_import` | Raw ZIP input starting with `PK`, or an XML model payload wrapped in a checksummed 3MF package. |
| `fbx_import` | Raw FBX 7.x ASCII or binary, including zlib-compressed arrays, or an asset frame with a texture sidecar and a reference policy. Seeds exercise DCC shaders, layer controls, weighted curves, scale compensation, and skin and morph profiles. |
| `collada_import` | Raw COLLADA 1.4 or 1.5 XML, including node instances, skinning, and animation, or an asset frame with a texture sidecar and a reference policy. |
| `usd_import` | Raw USDA 1.0, USDC Crate 0.8–0.11, aligned USDZ, or an in-memory sidecar bundle. Seeds cover static implicit shapes and LIVRPS composition. |
| `bvh_import` | Raw BVH hierarchy and motion. Seeds cover ordered rotations, translated joints, end sites, and truncated motion. |
| `urdf_import` | Raw URDF, an in-memory asset bundle, or a ZIP containing `model.urdf`. Seeds cover joint links, inertial data, primitive and nested geometry, and a cyclic hierarchy. |
| `mjcf_import` | Raw MJCF, an in-memory asset bundle, or a ZIP containing `model.mjcf`. Seeds cover compiler settings, inherited defaults, included mesh assets, cameras, lights, and an include cycle. |
| `registry_detection` | A ten-byte control prefix and up to 4,097 primary bytes. Four synthetic plugins test detection and tie handling in both registration orders. Built-in XML probes check that only one plugin claims a strong match for COLLADA, URDF, or MJCF. |
| `edit_lifecycle` | A four-byte header and an OBJ, PLY, or self-contained glTF/GLB payload up to 8,192 bytes. |
| `export_roundtrip` | A compact one-byte control or an extended writer selector plus a bounded input asset. Outputs include GLB, glTF, OBJ/MTL, PLY, STL, 3MF, USDA, USDC, and USDZ. |
| `draco_decode` | Ten bytes describing glTF accessors followed by up to 16 KiB of Draco mesh bytes. Varies integer positions, index widths, and padded custom matrix accessors. Checks decoder output, bounded work, and release of shared working storage. |
| `image_codec_transcode` | A four-byte control followed by up to 8 KiB of encoded raster data. Exercises direct RGBA8 decoding and six targets through `TextureTranscoder`. |
| `model_recipe_compile` | Bounded recipe JSON. Checks canonical serialization, parameter resolution, compilation, and scene auditing. |
| `eval_audit_preview` | Raw assets detected by content, with a first-byte fallback for unknown formats. Checks bounded scene auditing and previews. |
| `structured_gltf_diff` | Direct structured glTF generator bytes. Checks a reference reader, import parity, and GLB round-trip semantics. |
| `structured_formats_oracle` | The first byte modulo five selects OBJ, PLY, STL, USDA, or 3MF in that order. The remaining bytes feed that format's generator directly. |
| `structured_model_roundtrip` | Direct structured M2 recipe generator bytes. Checks parameter resolution, geometry, and UV packing. |

The parser targets use memory-only IO, run both `Strict` and `Lenient`, and assert that any
`Strict` success also succeeds in `Lenient`. Each input is capped at 16 KiB
before the drivers copy it. Import limits also cap an individual file or image at 16 KiB, total
bytes at 32 KiB including embedded buffers (96 KiB for FBX and COLLADA, 192 KiB for OpenUSD, BVH, URDF, and MJCF),
files at four (five for 3MF and eight for BVH, URDF, and MJCF), meshes at 32, nodes at 128,
hierarchy depth at 32, vertices at 1,024, corner indices at 3,072 and diagnostics at 16.
OpenUSD permits 2,048 vertices and 6,144 corner indices for refined implicit surfaces. Successful
imports sample up to 16 primitives, 16 corners per primitive, 16 roots and 16 mesh instances via
the typed scene API. MJCF uses 24 radial segments in the fuzz driver to leave room for multiple geoms.

## FBX, COLLADA, and OpenUSD sidecar inputs

Unframed inputs supply the complete primary file byte for byte, including NULs. The FBX, COLLADA,
and OpenUSD primary paths are `fuzz.fbx`, `fuzz.dae`, and `fuzz.usd`. OpenUSD uses `fuzz.usdz` when
the primary starts with `PK`.

The sidecar frame begins with `ff 42 53`, then one policy byte. A little-endian `u16` primary
length precedes the primary bytes. OpenUSD then reads a little-endian `u16` layer length and that
many bytes for `parts/panel.usda`. The remainder is `textures/pixel.png`. Zero-length layer or
texture slots leave the corresponding file absent. The full encoded input is capped at 16 KiB.

| Policy byte bits 0–1 | Reference policy |
| --- | --- |
| `00` | Use `MemoryAssetIo` resolution. |
| `01` | Deny external resolution and opens with `ExternalDenied`. The primary can still open. |
| `10` or `11` | Resolve relative paths within the virtual root. References that escape the root or resolve to rooted or URI paths return `OutsideRoot`. |

Bit 2 opts into FBX, COLLADA, and OpenUSD custom property capture. Each import can retain up
to 128 custom entries within an 8 KiB storage budget shared with the total decoder budget.

FBX and COLLADA also accept a two-asset `ff 42 5a` frame, a little-endian `u16` primary length,
the primary bytes, and the PNG bytes. That frame uses memory resolution and supplies a PNG slot
even when the remainder is empty.

Each mode independently calls `list_scenes_asset`, `list_dependencies_asset`, and `read_asset` in
the same memory namespace. The regressions cover resolved images in FBX and COLLADA and a USD layer
that loads a texture relative to the declaring layer. They also check unresolved dependencies and
structured errors for denied references or paths that escape the virtual root in both modes.

OpenUSD, URDF, and MJCF accept the `ff 42 4c` bundle prefix followed by up to eight records. Each record
contains a one-byte path length, the UTF-8 path, a little-endian `u16` payload length and the
payload bytes. The first record is the primary asset. Import limits still govern how many
of the supplied files an import can open. Bundle seeds exercise cross-file selections,
cyclic sublayers and references, repeated diamond expansion, and nested robot mesh assets.

## Edit lifecycle input

| Byte | Meaning |
| --- | --- |
| `0` | Bit 7 selects glTF/GLB. Otherwise bit 0 selects OBJ (`0`) or PLY (`1`). For direct masks, bits 1–5 supply flag bits 19–23, and bits 4–5 also vary the simplification ratio. Without a flagged pipeline, bits 1–6 select a primitive ordinal modulo the primitive count. |
| `1` | Bit 7 selects one flagged or preset pipeline. Otherwise bits 0–2 request triangulation, normals, and conversion, bit 3 combines the first two, bit 4 exercises typed VRM editing, bit 5 normalizes the scene, and bit 6 bakes the first animation at 37% of its duration. |
| `2` | For a flagged pipeline, bit 7 selects presets. Otherwise bits 0–6 are flag bits 7–13 and byte 1 supplies flag bits 0–6. For independent edits, bits 0–3 select normals and space policies. Bits 4 and 5 select grounding and geometry baking when normalizing. |
| `3` | The low two bits choose pre-cancellation. Bits 3–7 supply flag bits 14–18 for a direct flag mask. Higher bits also vary mesh splitting and bone limits. |
| `4..` | Unmodified source-file bytes. |

Presets include fast, quality, and max-quality preparation with optional crease-angle tuning and
every engine space builder. The flag mask can select any of the 24 built-in flags.
The VRM path appends the scene after a spare node and material, extracts a subtree, and compacts
the graph and appearance arenas. Normalization and pose baking admit at most 32 placements,
1,024 placed vertices, and 4,096 placed corners. Import and edit admission cap the input scene at
four meshes, eight primitives, 128 vertices, 64 faces, 512 corners, 16 attribute streams per
primitive including morph and influence data, 64 total streams and 8,192 custom attribute
scalars. Every successful result is
structurally validated, including outputs that grow during triangulation or mesh splitting.
Single-primitive operations preserve the other primitive slots. Geometry and scene reads share
the same traversal caps as the parser targets. The driver samples the first clip at 37% of its
duration, or the rest pose, and checks successful deformation of up to four mesh attachments.

The harness stages each step on a bounded scene copy and keeps the new scene after success. It
discards partial edits on failure. Pre-execution cancellation goes through `CancellationToken`
and `PassContext`. The harness verifies the `Cancelled` error and compares the candidate to its
pre-call state. Seeds verify cancellation before each step and successful conversion after a
cancelled normal pass.

## Export round-trip input

The compact encoding starts with one control byte. The extended encoding starts with `ff 42 5a`,
then the control byte and a writer byte. The input asset follows immediately in either encoding
and can use the applicable sidecar frame. The 3MF source must be a ZIP package.

| Control bits | Meaning in both encodings |
| --- | --- |
| 0–2 | Values 0–7 select glTF/GLB, OBJ, PLY, STL, 3MF, FBX, COLLADA, and OpenUSD in order. |
| 4 | `0` imports in Lenient mode, `1` imports in Strict mode. |
| 5 | `0` exports in Lenient mode, `1` exports in Strict mode. |
| 6–7 | `00` writes uncompressed glTF buffers, `01` selects Quantized, and `10` selects Meshopt. `11` selects 3MF in the compact encoding and uncompressed buffers for glTF writers in the extended encoding. |

Compact control bit 3 selects GLB (`0`) or embedded glTF (`1`) for glTF output. Extended writer
bytes `0x10`, `0x11`, and `0x12` select USDA, USDC, and USDZ. Other writer bytes use bits 0–2:
values 0–7 select GLB, embedded glTF, glTF with a separate `.bin`, OBJ/MTL, PLY, STL, and 3MF for
values 6 and 7. Writer bit 3 selects ASCII (`1`) or binary (`0`) for PLY and STL. The extended
encoding ignores control bit 3.

The target checks placement-expanded geometry, deformation, and name bytes before export.
It uses `export_to_sink_with` to cap encoded assets at 1 MiB per file and retained payload
capacity at 2 MiB total. It checks that the report names the emitted sidecars. Strict exports
also require an empty diagnostic list. Readback uses a fresh `MemoryAssetIo` with the same
byte caps and allows up to 64 files.
Unsupported export features, invalid export data, and budget errors end the iteration. An export
validation error fails the target. Every successful export within budget must pass Strict
readback, with one STL exception. When Lenient export reports `stl.empty` and Strict readback
rejects the empty STL, Lenient readback must return an empty scene with the corresponding diagnostic.

## Draco request frame

The ten-byte prefix contains a flag byte, little-endian `u16` position and index counts, one-byte
Draco IDs for `NORMAL`, `POSITION`, `TEXCOORD_0`, and `_EXTRA` in that order, and a layout byte.
Flag bits 0–7 select triangle strips, unindexed output, normals, UVs, 32-bit instead of 16-bit
indices, a one-byte-short output budget, tighter scratch and work limits, and a normalized `u8`
custom attribute.

| Layout bits in byte 9 | Meaning |
| --- | --- |
| 0–1 | `00` selects F32 `POSITION`, `01` selects unnormalized I16, `10` selects normalized U16, and `11` selects normalized I8. All positions have three components. |
| 2 | Use `u8` indices when output is indexed, overriding the flag byte's index width. |
| 3–4 | With `_EXTRA` enabled, `00` selects `VEC4` and `01`, `10`, and `11` select `MAT2`, `MAT3`, and `MAT4`, with four-byte alignment for matrix columns. |

The harness reserves the packed output first and checks that the shared byte budget has only
that charge left after every decode, whether it succeeds or fails. The deterministic seed
test applies both smaller limits without changing the Draco payloads.
The Box seed prepends this frame to the Draco buffer view from the pinned Khronos model.
The generated mesh seeds use Google Draco 1.5.7 to cover raw and rANS sequential streams,
valence Edgebreaker traversal, and dependent attributes in a shared connectivity group.
[Box license](../tools/consumers/assets/fixtures/upstream/Models/Box/LICENSE.md)

## Image codec input

| Byte | Meaning |
| --- | --- |
| `0` | Bits 0–2 modulo six select PNG, WebP, JPEG, Web, Preserve, or KTX2 UASTC with Zstandard. Bits 3–4 select sRGB color, normal, data, or linear color. Bit 5 enables blended alpha on the material. Bits 6 and 7 enable native passthrough and mipmaps. |
| `1` | Maximum output dimension clamped to 4–128, or `0` to disable the resize limit. |
| `2` | JPEG quality passed to the codec. |
| `3` | `0` allows 256 KiB of output. Any other value `n` allows `4 × n²` bytes. |
| `4..` | Encoded image bytes. Valid seeds include PNG, BMP, baseline JPEG, and lossless WebP. |

Decode limits cap both axes at 128 and pixel memory at 256 KiB. The driver decodes emitted raster
images and checks their dimensions and MIME. For KTX2 it checks the UASTC descriptor, no global
supercompression data, and contiguous mip levels starting at the end of the descriptor. It
decodes each Zstandard frame with `ruzstd` and verifies the exact expanded UASTC byte count.

The seeds use generated stripe and normal-map pixels. `sips` encoded the JPEG and `cwebp`
encoded the lossless WebP. Replay checks byte determinism, JPEG and WebP routing, alpha and
normal filtering, passthrough, and tight budgets. The mipmapped KTX2 seed also goes through
Strict GLB export and import. The test checks that the texture binding and encoded bytes survive.

## Seed regressions

The corpus files are the input to both the fuzz targets and the deterministic tests. Assertions
cover numeric positions, winding, Corner-domain UV remapping, generated and replaced normals,
whole-scene coordinate conversion, selected primitive isolation, and partial-edit discard when a
converted position exceeds the `f32` range. `rejected_polygon.bin` now yields a triangulation
diagnostic and zero triangles. `rejected_space.bin` inherits target conventions and retains the
original geometry.

The parser regressions verify OBJ and PLY topology, OBJ material and sidecar diagnostics, and
ASCII and binary STL facet normals. 3MF regressions verify cube geometry, shared component meshes,
an open triangle from a model XML seed wrapped in a 3MF package, rejection of malformed XML, and
decompression limits. FBX regressions compare triangle geometry from ASCII and deflated binary
arrays and exercise Strict GLB readback. COLLADA regressions cover 1.4 geometry, 1.5 SIDREF skin
and animation, node cycles, and Strict GLB readback. OpenUSD seeds compare equivalent scenes
across the three encodings and reach skinning and animation. glTF regressions check scene selection, authored material and light factors,
strided quantization, implicit positive zero and alpha, and equivalent triangle geometry from
GLB, embedded buffers and an external sidecar. Extension seeds cover GPU instancing, material
variants, VRM expressions and spring joints, and meshopt index sequences and filters. Lenient recovery preserves valid geometry with
diagnostics for missing compatible metadata or resources. Regressions still reject invalid
hierarchies, misaligned glTF vertex attributes, malformed geometry and nonempty zero-width
binary PLY records. The deliberately misaligned skin fixture remains a rejection case beside
`skinned_valid.gltf`, which imports aligned joint, morph, animation, and texture data in both modes.
With `fuzzing` enabled, the structured seed tests replay each checked-in generator stream through
the corresponding target driver and require it to decode and complete its semantic checks.
Verify the checked-in seed bytes with `shasum -a 256 -c --quiet SHA256SUMS` from `fuzz/corpus`.

## Serial validation and retained campaigns

Refresh the standalone lockfile after dependency changes, then run the seed suite and build the
21 fuzz binaries from the repository root.

```text
cargo +1.97.1 test --locked --manifest-path fuzz/Cargo.toml --features fuzzing
cargo +nightly-2026-10-28 fuzz check --features fuzzing
```

For a smoke run on Linux with cargo-fuzz 0.13.2, pass a writable scratch corpus directory as the
first corpus argument. Pass the checked-in seed directory as an additional corpus argument when
it exists. LibFuzzer writes newly found inputs to the first directory.

```text
cargo +nightly-2026-10-28 fuzz run --features fuzzing --sanitizer address edit_lifecycle <scratch-corpus> fuzz/corpus/edit_lifecycle -- -runs=256 -max_len=8196
```

The weekly campaign runs FBX, COLLADA, OpenUSD, Draco, and export round-trip for 600 seconds
each. Its input limits are 16,384 bytes for the four decoders and 16,389 bytes for round-trip,
including its extended header. The other targets retain a 120-second campaign and an 8,196-byte
maximum. The registry driver admits up to 4,107 bytes.
For a time-bounded run, replace `-runs=256` with `-max_total_time=1800`. A subsequent invocation
with the same target and scratch directory resumes from the saved corpus.
Retain the exit status, logs, source revision and dirty diff, `rustc -Vv`, cargo-fuzz version,
arguments, resulting corpus and any crashes.

The scheduled workflow uploads corpus and logs for all 21 targets. A manual run can set
`resume_run_id` to a previous **Scheduled Fuzz** run in this repository. Each matrix job restores
its own `corpus/<target>/` entries from the corresponding artifact and records the run ID in
`environment.log`. A missing artifact or empty corpus fails that job.
