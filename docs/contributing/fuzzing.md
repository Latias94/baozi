# Fuzzing

The `fuzz/` directory is a separate Cargo workspace. It contains seven format targets and
`registry_detection`, `edit_lifecycle`, and `export_roundtrip`. The format targets use bounded in-memory input and
require every successful Strict import to succeed in Lenient mode, too. The lifecycle target
exercises all 22 built-in pass flags with OBJ, PLY, glTF, and GLB inputs, including simplification,
overdraw and vertex-fetch optimization, cancellation, and edit failure. It also samples poses and
deforms imported geometry with `baozi-eval`. `export_roundtrip` uses independent import and export policies,
then reads successful GLB, embedded glTF, or 3MF output in Strict mode. The checked-in corpora are also
used by deterministic regression tests. See the target input protocols and seed verification
command in the [fuzz workspace README](../../fuzz/README.md).

```sh
cargo test --locked --manifest-path fuzz/Cargo.toml
cargo +nightly-2026-10-28 fuzz run --features fuzzing --sanitizer address obj_import -- -runs=256 -max_len=8196
```

The `fuzzing` feature enables the libFuzzer executables. The regression tests do not need it.
Install `cargo-fuzz` 0.13.2 and the pinned nightly to match Linux CI. To try a saved input,
pass its filename to the corresponding target. Copy checked-in seeds to a scratch corpus when
collecting generated inputs outside a scheduled run. Keep a minimized reproducer when a crash
adds coverage the existing corpus lacks.
