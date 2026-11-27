# Real-Asset Consumer

This private workspace member checks that the public facade prepares eight pinned Khronos assets
for indexed drawing and retains the material extensions in AttenuationTest and SpecularTest.
Its scene evaluator supplies positions and normals for static, skinned, and morphed draws to
the headless wgpu consumer. [Fixture inventory](fixtures/README.md)

```sh
cargo nextest run -p baozi-asset-consumer
cargo run --release -p baozi-asset-consumer -- tools/consumers/assets/fixtures upstream/Models/SimpleSkin/glTF/SimpleSkin.gltf
```

The asset profiler records elapsed time and optional allocator metrics. Pass a root directory
and an asset path relative to it. The primary asset and its sidecars must stay within that root.

The comparison mode implements the same fixed-geometry protocol as the Assimp worker. It accepts
authored triangle lists and a separate position-only PLY point task without a standalone preparation
endpoint. It rejects polygons, strips, fans, and scenes requiring image, skin, morph, or animation
work. The full asset workflow still prepares polygon meshes and evaluates deformation.
[Assimp comparison protocol](../../../docs/testing/assimp-comparison.md)
