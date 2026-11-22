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

The custom fixture implements `Format` with `Options = NoFormatOptions` and compiles its defaults
through `NoFormatOptions::compile_defaults`. Its `parse` method receives the typed options and a
`ParseContext`, then submits the original hierarchy, geometry, appearance, camera and light rows
through `ParseContext::submit` with `SceneAuthoringBatch`.

The separate [external format crate](fixtures/external-format/src/lib.rs) reads a small binary
dialect with dynamic F64 positions, U32 topology and F64 Corner UVs. It adds a typed vertex-cap
option and resolves a material sidecar's texture references from that sidecar's origin. The
[external-format tests](tests/external_format.rs) check exact values, shared image acquisition,
copied-buffer lifetime and actionable failures, including cancellation and rejection after
submission. The package rehearsal runs this same source against extracted archives. This is an
extension-interface fixture, not another supported production format.

Run from the repository root, reusing its target directory:

```text
cargo run --locked --manifest-path tools/consumers/scene/Cargo.toml --target-dir target -- obj,stl
cargo run --locked --manifest-path tools/consumers/scene/Cargo.toml --target-dir target --no-default-features --features format-ply -- ply
cargo run --locked --manifest-path tools/consumers/scene/Cargo.toml --target-dir target --no-default-features --features format-gltf -- gltf
cargo run --locked --manifest-path tools/consumers/scene/Cargo.toml --target-dir target --no-default-features --features format-obj,postprocess -- obj
```

For tests, set `BAOZI_EXPECT_FORMATS` to the comma-separated expected set (an empty value means
no built-in formats). The default expectation is `obj,stl`. Feature matrix and packaged-artifact
checks reuse this source. A native run is runtime evidence for its host; a target check is only
compile evidence.
