# Fuzzing

The `fuzz/` directory is a separate Cargo workspace. It contains four format targets,
`registry_detection`, and `edit_lifecycle`. The format targets use bounded in-memory input and
require every successful Strict import to succeed in Lenient mode, too. The lifecycle target
exercises the public post-processing pipeline with OBJ, PLY, glTF, and GLB inputs, including
cancellation and edit failure. The checked-in corpora are also used by deterministic regression tests.

```sh
cargo test --locked --manifest-path fuzz/Cargo.toml
cargo +nightly-2026-10-28 fuzz run --features fuzzing --sanitizer address obj_import -- -runs=256 -max_len=8196
```

The `fuzzing` feature enables the libFuzzer executables. The regression tests do not need it.
Install `cargo-fuzz` 0.13.2 and the pinned nightly to match Linux CI. To try a saved input,
pass its filename to the corresponding target. Copy checked-in seeds to a scratch corpus when
collecting generated inputs outside a scheduled run. Keep a minimized reproducer when a crash
adds coverage the existing corpus lacks.
