# Baozi image codec

This optional crate prepares in-memory Baozi scene textures for glTF export. The adapter implements
`baozi_postprocess::ImageTranscoder` and runs through the existing `TranscodeImages` pass.

```rust,no_run
use baozi_core::Scene;
use baozi_image_codec::PngTranscoder;
use baozi_postprocess::{Pipeline, PostProcessDiagnostic, PostProcessError};

fn prepare(scene: &mut Scene) -> Result<Vec<PostProcessDiagnostic>, PostProcessError> {
    Pipeline::new()
        .with(PngTranscoder::default().into_pass())
        .run(scene)
}
```

The default keeps core glTF PNG and JPEG with compatible MIME declarations byte for byte. This
path checks static PNG chunk framing and critical CRCs, or JPEG segment framing, frame and
first-scan headers, and the end-of-image marker. JPEG passthrough borrows the bytes without
constructing a JPEG decoder. Set `with_native_passthrough(false)` to encode every supported
embedded input as PNG. WebP, TGA, BMP, DDS and raw pixels always produce RGBA8 PNG.

Byte signatures take priority over MIME and the original URI suffix, except that BMP signature
detection requires at least 14 bytes and no conflicting MIME declaration. TGA 1.0 needs a MIME
or URI hint. TGA 2.0 can be identified by its footer, including up to three zero alignment bytes.
Unknown encodings such as KTX2 and URI-only images stay available to the caller. Failed header
checks, unsupported variants of a recognized format, exceeded limits and decoder errors fail the
pass. The crate reads borrowed scene data and performs every write in memory.

PNG conversion produces straight-alpha RGBA8 in top-to-bottom row order. Encoded grayscale fills
RGB. Raw R and RG layouts preserve their red and green lanes and fill absent color lanes with zero.
Opaque inputs receive alpha 255. The codec maps unsigned 16-bit values to the nearest 8-bit value.
Raw float channels must be finite in `[0, 1]` and are rounded to the nearest 8-bit value. Raw
multibyte channels are little-endian. No color transfer, gamut conversion, tone mapping or EXIF
orientation is applied. Newly encoded PNGs omit source color profiles, transfer tags and other file
metadata. The pass preserves scene metadata, image IDs and the original URI. Animated PNG and WebP
are unsupported. TGA support covers the variants accepted by `image` with a zero-based palette, if
present, and non-interleaved rows.

DDS accepts one 2D texture. Legacy and DX10 headers are supported. The codec validates the declared
mip layout and encodes the base level. DDS arrays, cube maps, volumes and DX10 1D textures are
unsupported. The profile includes BC1/2/3/4/5/7, RGBA8, BGRA8, their opaque X-channel variants,
legacy BGR24, and tightly packed normalized integer layouts including R8, RG8, R16, RG16, RGBA16,
RGB565, RGB10A2 and legacy luminance. Unnormalized integer DXGI formats, compressed and
uncompressed HDR, padded uncompressed rows and custom alpha are unsupported. BC4 and BC5 retain
R and RG respectively, with zero in absent color lanes. Signed BC4/5 maps `-1`, `0` and `1` to
`0`, `128` and `255` respectively. DDS sRGB formats keep decoded sample values. Declared opaque
alpha becomes 255 and declared premultiplied alpha, including DXT2/DXT4, is converted to straight
alpha.

`DecodeLimits` defaults to a maximum of 8192 pixels on either axis, 128 MiB for the source and
converted pixel planes combined, and 128 MiB of encoded input per recognized image. The adapter
checks dimensions and buffer-size arithmetic before pixel decode. For lossy WebP, the cap includes
the 16×16-macroblock-padded YUV planes and any temporary alpha planes alongside the decoder output.
Other codec-internal scratch space is separate from the pixel-plane cap. The PNG writer enforces
the pass's remaining aggregate output budget before growing the output buffer. Cancellation is
polled at available stage, row and block-row boundaries. Each `image` decoder's pixel decode call
runs synchronously to completion.

The crate targets Rust 1.88 and `wasm32-unknown-unknown`. The dependency set uses `image` 0.25.8
(MIT OR Apache-2.0, declared Rust 1.85), `png` 0.18, and `rusty_dds` 0.11.6 (MIT, declared Rust
1.73) with only the `decode` feature.
