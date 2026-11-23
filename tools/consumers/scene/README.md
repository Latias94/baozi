# Independent Scene Consumer

This standalone package consumes `baozi` outside workspace feature unification and uses
`baozi-import` deliberately for its custom-plugin fixture. Its
handwritten fixtures assert actual geometry, hierarchy, F64 precision, and checked identities.
The glTF feature checks GLB/external equivalence, PBR sharing, skins, morphs, interpolation,
and malformed-document failures against handwritten expectations.
The `postprocess` feature with OBJ imports a textured polygon, triangulates it through the facade,
checks winding, area and authored UV/normal origins, preserves existing normals by default, and
explicitly replaces them through `generate_normals`. It then converts the complete static Scene
to left-handed centimeters with explicit source assumptions, checking reflected positions and
triangle index/UV lane pairing. UVs survive all three operations. The consumer resolves the
generated Normal in the final Scene and reads field counts and topology remaps after Scene teardown.
Every postprocess entry point borrows the same `&mut ValidatedScene` and returns an owned
`PostProcessReport` with resource evidence and effects. Successful calls update that variable to
the final generation, including unchanged results; `PostProcessRunError` returns directly on
rejection while the input Scene and generation remain available to the caller.
`verify` takes the expected format set from its caller; it never infers expectations from registration.

The OBJ branch also checks both loss dispositions for a partial UV channel.
[Loss policy example](src/loss_reports.rs)

## Own Mesh Buffers

The external-format test copies F64 positions and Corner UVs into application vertices and
builds its own U32 index buffer. Two Corners at the same source Vertex get distinct output
indices when their UVs differ. It checks exact F64 bits including signed zero and `16_777_217`,
and reads the buffers after dropping the import and Scene. A fresh import rejects the old
primitive ID. After an edit, resolve surviving IDs from the edit report or reacquire views from
the current Scene. The postprocess consumer uses that generation to pack its F32 triangle buffers.
[F64 indexed mesh fixture](tests/external_format.rs#L136) · [Postprocess consumer](src/postprocess.rs)

## Author a Format

The triangle example registers one `Format` with `Importer::builder()`, detects a four-byte tag,
and submits one geometry primitive through `ParseContext::submit`. It also checks rejection of a
truncated asset. Run it with an empty built-in registry.
[Minimal format](examples/minimal_format.rs)

```text
cargo run --locked --manifest-path tools/consumers/scene/Cargo.toml --target-dir target --no-default-features --example minimal_format
```

The external fixture then adds a typed vertex cap and declares dependency roles in its descriptor.
`ParseContext::dependency` resolves each reference from the asset that declares it.
[Typed options and sidecars](fixtures/external-format/src/lib.rs) · [Format authoring checklist](../../../docs/contributing/format-onboarding.md)

The sidecar diagnostic test opens `advisory.txt` through the same asset provider. The parser
conforms the acquired source as text and returns a line location from the conformance callback.
The location borrows the sidecar while the parser calls `emit_text_diagnostic_with`. The report
retains the logical path, raw byte span, one-based line and column, code, severity, object path,
and structured detail. The package rehearsal runs the test against extracted archives.
[Sidecar parser](fixtures/external-format/src/lib.rs#L316) · [Diagnostic assertions](tests/external_format.rs#L261)

## Run the Consumer

Run from the repository root with its shared target directory.

```text
cargo run --locked --manifest-path tools/consumers/scene/Cargo.toml --target-dir target -- obj,stl
cargo run --locked --manifest-path tools/consumers/scene/Cargo.toml --target-dir target --no-default-features --features format-ply -- ply
cargo run --locked --manifest-path tools/consumers/scene/Cargo.toml --target-dir target --no-default-features --features format-gltf -- gltf
cargo run --locked --manifest-path tools/consumers/scene/Cargo.toml --target-dir target --no-default-features --features format-obj,postprocess -- obj
cargo test --locked --manifest-path tools/consumers/scene/Cargo.toml --target-dir target --no-default-features --test external_format
```

For tests, set `BAOZI_EXPECT_FORMATS` to the comma-separated expected set (an empty value means
no built-in formats). The default expectation is `obj,stl`. The external-format tests build their
own registry regardless of that setting. The feature matrix and packaged-artifact checks reuse
this source. A native run verifies runtime behavior for its host. A target check verifies compilation.
[Feature matrix](../../../scripts/check_features.py) · [Package rehearsal](../../../docs/contributing/ci.md)
