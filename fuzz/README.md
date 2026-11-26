# Baozi fuzz targets

The six cargo-fuzz targets exercise the public Baozi v2 APIs. Each format target registers its own
`FormatImporter` in a `baozi::Importer`. The lifecycle target also runs `Pipeline` steps on the
owned `Scene`. Format and lifecycle targets share their input drivers with the deterministic
regressions, which cover all checked-in seeds.

| Target | Input and coverage |
| --- | --- |
| `stl_import` | Raw ASCII or binary STL. |
| `obj_import` | Raw OBJ, optionally followed by a NUL and the bytes of `fuzz.mtl`. |
| `ply_import` | Raw ASCII or binary PLY. |
| `gltf_import` | Raw GLB starting with `glTF`, or JSON glTF optionally followed by a NUL and the bytes of `buffer.bin`. |
| `registry_detection` | A ten-byte control prefix and up to 4,097 primary bytes. Four synthetic format plugins exercise highest confidence, ties, unknown formats, case-insensitive extensions and the 4,096-byte probe boundary. The target checks the result on repeated reads in both registration orders. |
| `edit_lifecycle` | A four-byte header and a real OBJ or PLY payload up to 8,192 bytes. |

The parser targets use default `Lenient` mode and memory-only IO. Each input is capped at 16 KiB
before the drivers copy it. Import limits also cap an individual file or image at 16 KiB, total
bytes at 32 KiB including embedded buffers, file attempts at four, meshes at 32, nodes at 128,
hierarchy depth at 32, vertices at 1,024, corner indices at 3,072 and diagnostics at 16. Successful
imports sample up to 16 primitives, 16 corners per primitive, 16 roots and 16 mesh instances via
the typed scene API.

## Edit lifecycle input

| Byte | Meaning |
| --- | --- |
| `0` | Bit 0 selects OBJ (`0`) or PLY (`1`). Bits 1–7 select a primitive ordinal modulo the primitive count in mesh order. |
| `1` | Bits 0, 1 and 2 request triangulation, normals and coordinate conversion, in that order. Bit 3 replaces the first two steps with a pipeline that triangulates and generates normals across all eligible primitives. |
| `2` | Bit 0 selects flat normals instead of smooth. Bit 1 overwrites authored normals. Bit 2 selects reflected centimeters. Bit 3 leaves source conventions unspecified and exercises the target-inheritance behavior of `ConvertSpace`. |
| `3` | Modulo 4, `0` runs normally, `1` pre-cancels triangulation, `2` pre-cancels normal generation and `3` pre-cancels conversion. Either `1` or `2` pre-cancels the combined pipeline. |
| `4..` | Unmodified source-file bytes. |

The lifecycle runs at most three pipeline calls. Import and edit admission cap the scene at
four meshes, eight primitives, 128 vertices, 64 faces, 512 corners, 16 attribute streams per
primitive, 64 total streams and 8,192 custom attribute scalars. The pipeline output permits up
to three times the imported corner limit for triangulation and validates every successful result.
Single-primitive operations preserve the other primitive slots. Geometry and scene reads share
the same traversal caps as the parser targets.

The harness stages each step on a bounded scene copy and keeps the new scene after success. It
discards partial edits on failure. Pre-execution cancellation goes through `CancellationToken`
and `PassContext`. The harness verifies the `Cancelled` error and compares the candidate to its
pre-call state. Seeds verify cancellation before each step and successful conversion after a
cancelled normal pass.

## Seed regressions

The corpus files are the input to both the fuzz targets and the deterministic tests. Assertions
cover numeric positions, winding, Corner-domain UV remapping, generated and replaced normals,
whole-scene coordinate conversion, selected primitive isolation, and partial-edit discard when a
converted position exceeds the `f32` range. `rejected_polygon.bin` now yields a triangulation
diagnostic and zero triangles. `rejected_space.bin` inherits target conventions and retains the
original geometry.

The parser regressions verify OBJ and PLY topology, OBJ material and sidecar diagnostics, and
STL facet normals. glTF regressions check scene selection, authored material and light factors,
strided quantization, implicit positive zero and alpha, and equivalent triangle geometry from
GLB, embedded buffers and an external sidecar. Lenient recovery preserves valid geometry with
diagnostics for missing compatible metadata or resources. Regressions still reject invalid
hierarchies, misaligned glTF vertex attributes, malformed geometry and nonempty zero-width
binary PLY records.

## Serial validation and retained campaigns

Refresh the standalone lockfile after dependency changes, then run the seed suite and build the
six fuzz binaries from the repository root.

```text
cargo +1.95.0 update --manifest-path fuzz/Cargo.toml --workspace
cargo +1.95.0 nextest run --locked --manifest-path fuzz/Cargo.toml --target-dir target --lib --build-jobs 1 --test-threads 1
cargo +nightly-2026-10-28 fuzz check
```

For a smoke run on Linux with cargo-fuzz 0.13.2, pass a writable scratch corpus directory as the
first corpus argument. Pass the checked-in seed directory as an additional corpus argument when
it exists. LibFuzzer writes newly found inputs to the first directory.

```text
cargo +nightly-2026-10-28 fuzz run --sanitizer address edit_lifecycle <scratch-corpus> fuzz/corpus/edit_lifecycle -- -runs=256 -max_len=8196
```

Use a maximum length of 16,384 for the four format targets and 4,107 for `registry_detection`.
For a time-bounded run, replace `-runs=256` with `-max_total_time=1800`. A subsequent invocation
with the same target and scratch directory resumes from the saved corpus.
Retain the exit status, logs, source revision and dirty diff, `rustc -Vv`, cargo-fuzz version,
arguments, resulting corpus and any crashes.

The scheduled workflow uploads corpus and logs for all six targets. A manual run can set
`resume_run_id` to a previous **Scheduled Fuzz** run in this repository. Each matrix job restores
its own `corpus/<target>/` entries from the corresponding artifact and records the run ID in
`environment.log`. A missing artifact or empty corpus fails that job.
