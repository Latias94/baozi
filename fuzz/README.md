# Baozi fuzz targets

The eleven cargo-fuzz targets exercise the public Baozi v2 APIs. Each format target registers its own
`FormatImporter` in a `baozi::Importer`. The lifecycle target also runs `Pipeline` steps on the
owned `Scene`. The round-trip target exports imported scenes and reads the result back in Strict
mode. The targets share their input drivers with the deterministic regressions.

| Target | Input and coverage |
| --- | --- |
| `stl_import` | Raw ASCII or binary STL. |
| `obj_import` | Raw OBJ, optionally followed by a NUL and the bytes of `fuzz.mtl`. |
| `ply_import` | Raw ASCII or binary PLY. |
| `gltf_import` | Raw GLB starting with `glTF`, or JSON glTF optionally followed by a NUL and the bytes of `buffer.bin`. |
| `threemf_import` | Raw ZIP input starting with `PK`, or an XML model payload wrapped in a checksummed 3MF package. |
| `fbx_import` | Raw FBX 7.x ASCII or binary, including zlib-compressed property arrays, or a framed FBX with a texture sidecar. |
| `collada_import` | Raw COLLADA 1.4 or 1.5 XML, including indexed geometry, node instances, skinning, and animation, or a framed COLLADA with a texture sidecar. |
| `usd_import` | USDA 1.0, USDC Crate 0.8.0, and aligned USDZ packages, including Mesh primvars and sampled UsdSkel. |
| `registry_detection` | A ten-byte control prefix and up to 4,097 primary bytes. Four synthetic format plugins exercise highest confidence, ties, unknown formats, case-insensitive extensions and the 4,096-byte probe boundary. The target checks the result on repeated reads in both registration orders. |
| `edit_lifecycle` | A four-byte header and an OBJ, PLY, or self-contained glTF/GLB payload up to 8,192 bytes. |
| `export_roundtrip` | A one-byte control prefix and a bounded input asset. The target exports admitted scenes to GLB, embedded glTF, or 3MF and reads successful exports in Strict mode. |

The parser targets use memory-only IO, run both `Strict` and `Lenient`, and assert that any
`Strict` success also succeeds in `Lenient`. Each input is capped at 16 KiB
before the drivers copy it. Import limits also cap an individual file or image at 16 KiB, total
bytes at 32 KiB including embedded buffers (96 KiB for COLLADA and 192 KiB for OpenUSD),
files at four (five entries for 3MF), meshes at 32, nodes at 128,
hierarchy depth at 32, vertices at 1,024, corner indices at 3,072 and diagnostics at 16. Successful
imports sample up to 16 primitives, 16 corners per primitive, 16 roots and 16 mesh instances via
the typed scene API.

## FBX and COLLADA texture inputs

The frame starts with the three bytes `ff 42 5a` followed by a little-endian `u16` primary length.
That many bytes supply the primary asset. The remaining bytes supply `textures/pixel.png` in
`MemoryAssetIo`, including an empty image if the remainder is empty. Unframed inputs supply the
entire primary asset byte for byte, including NULs. The 16 KiB input cap includes the frame header
and both payloads.

The drivers use `fuzz.fbx` and `fuzz.dae` as the primary paths and independently call
`list_scenes_asset`, `list_dependencies_asset`, and `read_asset`. Each corpus has a
`textured_triangle.bin` seed with an independently authored UV-mapped triangle and the same
synthetic 1×1 RGBA PNG. The regressions check the default scene, the resolved image dependency,
and the texture bound to the imported mesh in both modes.

## Edit lifecycle input

| Byte | Meaning |
| --- | --- |
| `0` | Bit 7 selects glTF/GLB. Otherwise bit 0 selects OBJ (`0`) or PLY (`1`). For direct masks, bits 1–3 supply flag bits 19–21 and bits 4–5 vary the simplification ratio. Without a flagged pipeline, bits 1–6 select a primitive ordinal modulo the primitive count. |
| `1` | Bit 7 selects one flagged or preset pipeline. Otherwise bits 0–2 request triangulation, normals, and conversion, in order, and bit 3 combines the first two across the scene. |
| `2` | For a flagged pipeline, bit 7 selects presets. Otherwise bits 0–6 are flag bits 7–13 and byte 1 supplies flag bits 0–6. Without a flagged pipeline, the low bits select flat normals, overwrite, reflected centimeters, and unknown source conventions. |
| `3` | The low two bits choose pre-cancellation. Bits 3–7 supply flag bits 14–18 for a direct flag mask. Higher bits also vary mesh splitting and bone limits. |
| `4..` | Unmodified source-file bytes. |

Presets include fast, quality, and max-quality preparation with optional crease-angle tuning and
every engine space builder. The flag mask can select any of the 22 built-in flags.
The lifecycle runs at most three pipeline calls. Import and edit admission cap the scene at
four meshes, eight primitives, 128 vertices, 64 faces, 512 corners, 16 attribute streams per
primitive, 64 total streams and 8,192 custom attribute scalars. Every successful result is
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

| Control bits | Meaning |
| --- | --- |
| 0–2 | Values 0–7 select glTF/GLB, OBJ, PLY, STL, 3MF, FBX, COLLADA, and OpenUSD in order. The 3MF driver expects a ZIP package. |
| 3 | `0` writes GLB, `1` writes glTF with an embedded buffer. Ignored for 3MF output. |
| 4 | `0` imports in Lenient mode, `1` imports in Strict mode. |
| 5 | `0` exports in Lenient mode, `1` exports in Strict mode. |
| 6–7 | `00` writes uncompressed glTF buffers, `01` selects Quantized, `10` selects Meshopt, and `11` writes 3MF. |

The source uses the parser limits. Readback allows up to 1 MiB for the output file and 2 MiB
for decoded data. Policy rejections and readback budget errors end the iteration. A successful
export rejected by the Strict reader for any other reason fails the target.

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
Verify the checked-in seed bytes with `shasum -a 256 -c --quiet SHA256SUMS` from `fuzz/corpus`.

## Serial validation and retained campaigns

Refresh the standalone lockfile after dependency changes, then run the seed suite and build the
eleven fuzz binaries from the repository root.

```text
cargo +1.88.0 test --locked --manifest-path fuzz/Cargo.toml
cargo +nightly-2026-10-28 fuzz check --features fuzzing
```

For a smoke run on Linux with cargo-fuzz 0.13.2, pass a writable scratch corpus directory as the
first corpus argument. Pass the checked-in seed directory as an additional corpus argument when
it exists. LibFuzzer writes newly found inputs to the first directory.

```text
cargo +nightly-2026-10-28 fuzz run --features fuzzing --sanitizer address edit_lifecycle <scratch-corpus> fuzz/corpus/edit_lifecycle -- -runs=256 -max_len=8196
```

CI caps inputs at 8,196 bytes. For broader local format coverage, the parser drivers admit up to
16,384 bytes. The registry driver admits up to 4,107 bytes.
For a time-bounded run, replace `-runs=256` with `-max_total_time=1800`. A subsequent invocation
with the same target and scratch directory resumes from the saved corpus.
Retain the exit status, logs, source revision and dirty diff, `rustc -Vv`, cargo-fuzz version,
arguments, resulting corpus and any crashes.

The scheduled workflow uploads corpus and logs for all eleven targets. A manual run can set
`resume_run_id` to a previous **Scheduled Fuzz** run in this repository. Each matrix job restores
its own `corpus/<target>/` entries from the corresponding artifact and records the run ID in
`environment.log`. A missing artifact or empty corpus fails that job.
