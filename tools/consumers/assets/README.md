# Real-Asset Consumer

This private workspace member checks that the public facade prepares eight pinned Khronos assets
for indexed drawing and retains the material extensions in AttenuationTest and SpecularTest.
Its scene evaluator supplies positions and normals for static, skinned, and morphed draws to
the headless wgpu consumer. [Fixture inventory](fixtures/README.md)

```sh
cargo nextest run -p baozi-asset-consumer
cargo run --release -p baozi-asset-consumer -- tools/consumers/assets/fixtures upstream/Models/SimpleSkin/glTF/SimpleSkin.gltf
```

The asset profiler records elapsed time and optional allocator metrics. The comparison mode
implements the same finite test protocol as the Assimp worker.
[Assimp comparison protocol](../../../docs/testing/assimp-comparison.md)
