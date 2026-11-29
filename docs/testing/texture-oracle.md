# Texture encoder interoperability

The KTX2 encoder was checked on 16 synthetic textures with
[KTX-Software v4.4.2](https://github.com/KhronosGroup/KTX-Software/releases/tag/v4.4.2) and the
[Basis Universal v1_60 transcoder](https://github.com/BinomialLLC/basis_universal/tree/323239a6a5ffa57d6570cfc403be99156e33a8b0).
All 16 passed the Khronos glTF Basis profile with warnings promoted to errors. The two independent
decoders produced identical RGBA8 bytes over 44 mip levels and 1,433 blocks. Strict GLB export and
Strict re-import preserved the encoded payloads.

To check a texture generated from a local asset and its material sidecars, export a separate image
and inspect the path in the resulting glTF `images` array.

```sh
cargo run --locked -p baozi-cli -- convert asset.obj asset.gltf \
  --texture-format ktx2 --mipmaps --gltf-images separate
ktx validate --gltf-basisu --warnings-as-errors asset_image_0.ktx2
ktx info --format json asset_image_0.ktx2
ktx extract --raw --transcode rgba8 --all asset_image_0.ktx2 decoded
```

Substitute the actual emitted filename for `asset_image_0.ktx2`. For a second decoder, use
`basist::ktx2_transcoder` from the pinned Basis source. Transcode each level with `cTFRGBA32` and
compare `width × height × 4` bytes per level with `ktx extract`. Baozi's codec tests check
the DFD, mip alignment and offsets, normal-map renormalization, and block-level error thresholds.

The tests include constant colors, linear and sRGB ramps, alpha, and mixed normals. A black and
white checkerboard produces `188` in the last sRGB level, compared with `128` for linear data.
Opposing normal vectors converge to a flat normal `[128, 128, 255]`. Deliberately malformed DFD
lengths, reserved block modes, and nonaligned glTF base dimensions fail the validation profile.

This is a compact one-subset encoder, not a quality match for an exhaustive Basis encoder. A
4 × 4 opaque block with red in the left half, green in the upper right, and blue in the lower right
decodes at 12.04 dB PSNR. The reference encoder can reproduce it exactly at the same byte size by
selecting a two-subset block. Prefer the lossless WebP target for textures where preserving sharp
color boundaries is more important than GPU block compression.
