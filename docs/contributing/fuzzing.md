# Fuzzing

The `fuzz/` directory is a separate Cargo workspace. It contains eight format targets and
`registry_detection`, `edit_lifecycle`, `export_roundtrip`, and `draco_decode`. The format targets use bounded in-memory input and
require every successful Strict import to succeed in Lenient mode, too. FBX, COLLADA, and OpenUSD
also run scene and dependency discovery with selectable in-memory reference policies. Their framed
seeds supply relative textures and, for OpenUSD, an external layer. The lifecycle target
exercises all 22 built-in pass flags with OBJ, PLY, glTF, and GLB inputs, including simplification,
overdraw and vertex-fetch optimization, cancellation, and edit failure. It also samples poses and
deforms imported geometry with `baozi-eval`. `export_roundtrip` selects import and export modes
independently and reads GLB, glTF, OBJ/MTL, PLY, STL, 3MF, USDA, USDC, and USDZ output from an
in-memory asset bundle. It budgets repeated placements for flattening and OpenUSD writers, and
also bounds the dense joint, weight, and morph arrays authored by OpenUSD.
`draco_decode` varies the compressed payload, accessor layout, and independent output and work
budgets through the direct decoder API.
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

The weekly Scheduled Fuzz workflow gives each of the three sidecar targets and `export_roundtrip`
a 600-second AddressSanitizer campaign at its full input limit. It retains the corpus and logs for
each target so a later manual run can resume that campaign.
