# Fuzzing

The `fuzz/` directory is a separate Cargo workspace with 13 targets. Eight exercise format imports.
The other five are `registry_detection`, `edit_lifecycle`, `export_roundtrip`, `draco_decode`, and
`image_codec_transcode`.
The format targets use bounded in-memory input and require every successful Strict import to
succeed in Lenient mode, too. FBX, COLLADA, and OpenUSD
also run scene and dependency discovery with selectable in-memory reference policies. Their framed
seeds supply relative textures and, for OpenUSD, an external layer. The lifecycle target
exercises every built-in pass flag with OBJ, PLY, glTF, and GLB inputs, including simplification,
overdraw and vertex-fetch optimization, cancellation, and edit failure. It also samples poses and
deforms imported geometry with `baozi-eval`. `export_roundtrip` selects import and export modes
independently and reads GLB, glTF, OBJ/MTL, PLY, STL, 3MF, USDA, USDC, and USDZ output from an
in-memory asset bundle. It preflights placement and name expansion as well as OpenUSD's dense
joint, weight, and morph arrays. Its sink caps the primary and each sidecar at 1 MiB and
the whole bundle at 2 MiB. These are harness limits, not a general exporter memory quota.
`draco_decode` varies the compressed payload, accessor layout, and independent output and work
budgets through the direct decoder API.
`image_codec_transcode` exercises bounded raster decoding, texture resizing, and six output
targets. It verifies each emitted KTX2 Zstandard mip level and replays a mipmapped seed through
Strict GLB export and import.
The checked-in corpora also serve as deterministic regressions. The input protocols, readback
invariants, and checksum command are in the [fuzz workspace README](../../fuzz/README.md).

```sh
cargo test --locked --manifest-path fuzz/Cargo.toml
cargo +nightly-2026-10-28 fuzz run --features fuzzing --sanitizer address obj_import -- -runs=256 -max_len=8196
```

The `fuzzing` feature enables the libFuzzer executables. The regression tests do not need it.
Install `cargo-fuzz` 0.13.2 and the pinned nightly to match Linux CI. To try a saved input,
pass its filename to the corresponding target. Copy checked-in seeds to a scratch corpus when
collecting generated inputs outside a scheduled run. Keep a minimized reproducer when a crash
adds coverage the existing corpus lacks.

The weekly [Scheduled Fuzz workflow](../../.github/workflows/fuzz.yml) runs all 13 targets
under AddressSanitizer. `fbx_import`, `collada_import`, `usd_import`, and `draco_decode` each
get 600 seconds and a 16 KiB input limit. `export_roundtrip` also gets 600 seconds, with
16 KiB plus five framing bytes. Other targets get 120 seconds and 8,196 bytes. The workflow
retains each target's corpus and logs for 30 days. A manual run can resume a retained corpus.
