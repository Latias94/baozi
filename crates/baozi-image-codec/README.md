# Baozi image codec

This optional crate decodes in-memory Baozi images to RGBA8 for renderers and encodes textures for
glTF export. Encoders implement `baozi_postprocess::ImageTranscoder` and run through `TranscodeImages`.

Use `decode_image_rgba8` to borrow an image and get upload-ready pixels. Already packed RGBA8
pixels share their existing storage. To prepare an entire scene, run `DecodeImagesToRaw` instead.
It replaces encoded images with `ImageData::Pixels`, preserves IDs and metadata, and leaves
URI-only images alone. It does not open files or encode PNG.

On native targets, enable `parallel` and supply a Rayon pool through
`PassContext::with_thread_pool` to decode or transcode independent images. Each batch is limited
to four images and to the pool size to bound overlapping scratch space. Both passes run serially
without a supplied pool or on WebAssembly. They charge the aggregate replacement budget in image
order and leave the scene unchanged on failure or cancellation.

Overlapping image work can use more peak memory than a serial run. Use a smaller pool or
omit it for image passes when memory is the tighter constraint.

Speculative raw decodes divide the remaining budget among the batch as limits for pixel working
memory. Speculative transcodes divide the budget for encoded output and still use the codec's
per-image scratch limits. When a speculative allowance prevents completion, the pass discards the
unprocessed batch results and replays them in source order with the original per-image limits and
the exact remaining output budget.

```rust,no_run
use baozi_core::{CancellationToken, Image};
use baozi_image_codec::{DecodeLimits, DecodedImage, decode_image_rgba8};
use baozi_postprocess::PostProcessError;

fn upload_pixels(image: &Image) -> Result<DecodedImage, PostProcessError> {
    decode_image_rgba8(image, DecodeLimits::default(), &CancellationToken::new())
}
```

```rust,no_run
use baozi_core::Scene;
use baozi_image_codec::TextureTranscoder;
use baozi_postprocess::{Pipeline, PostProcessDiagnostic, PostProcessError};

fn prepare(scene: &mut Scene) -> Result<Vec<PostProcessDiagnostic>, PostProcessError> {
    Pipeline::new()
        .with(TextureTranscoder::png().into_pass())
        .run(scene)
}
```

Choose `TextureTranscoder::png()`, `TextureTranscoder::jpeg()` (lossy RGB8 for opaque color
images), `TextureTranscoder::webp()` (lossless VP8L), `TextureTranscoder::web()` (lossy JPEG for
opaque color images and lossless WebP for alpha, normal, and data maps),
`TextureTranscoder::preserve()` (keep images within a dimension ceiling and re-encode only resized
inputs in a compatible format), `TextureTranscoder::ktx2_uastc()`, or
`TextureTranscoder::ktx2_uastc_zstd()` for GPU block compression. Configure optional downscaling
with `with_max_dimension`, JPEG quality with `with_jpeg_quality` (clamped to `1..=100`, default 85),
KTX2 supercompression with `with_ktx2_supercompression(Ktx2Supercompression::zstd())`, and input
limits from `DecodeLimits::from_import_limits`. WebP and KTX2 glTF payloads use `EXT_texture_webp`
and `KHR_texture_basisu`, respectively.

The PNG target keeps core glTF PNG and JPEG with compatible MIME declarations byte for byte by
default when they already fit within `with_max_dimension`. It checks static PNG chunk framing and
critical CRCs, or JPEG segment framing, frame component fields, the first-scan header, and the
end-of-image marker. Set `with_native_passthrough(false)` to encode every supported embedded input
as PNG (stripping uniformly opaque alpha to RGB8). JPEG passthrough does not decode entropy-coded
data. JPEG decoding reads the encoded bytes from a borrowed slice. JPEG inputs with a declared APP0
segment length of six are rejected even in passthrough mode because the JPEG decoder does not
preserve that segment boundary. Standard JFIF is unaffected. Subsampled sequential multi-scan inputs
may be kept as JPEG but return an error when decoding to pixels. Pixel decoding uses strict JPEG
marker handling and reports malformed scans. Pixel decoding limits sequential images to one scan,
separate component scans to the number of components, and progressive images to 100 scans. Retained
APP1, APP2 and APP13 metadata and the decoder's metadata scratch share a 4 MiB work limit and count
toward the pixel memory budget. Extended XMP has additional fragment and marker limits. JPEG
passthrough preserves metadata in the original bytes.

KTX2 output encodes UASTC 4×4 blocks and supports uncompressed payloads
(`Ktx2Supercompression::None`, 16-byte mip alignment) or per-mip Zstandard frames
(`Ktx2Supercompression::Zstd`, `supercompressionScheme = 2`, 1-byte mip alignment). It tags the
transfer function based on material usage and resamples each nonaligned source axis to a multiple of
four without changing the texture's UV extent (rounding down to multiples of four when
`with_max_dimension` clamps oversized inputs). `with_mipmaps(true)` adds a full mip chain through
1×1. Downscaling and mip generation use an area-weighted box filter that averages sRGB color in
linear light, premultiplies RGB by alpha only when all bindings use straight-alpha opacity
(`ImageTranscodeRequest::alpha_is_opacity()`), and renormalizes tangent-space normal directions.
KTX2 and downscaling reject images with conflicting `ImageTextureUsage::Mixed` usages; use separate
images for such bindings. Unbound KTX2 images are treated as linear data.

Byte signatures take priority over MIME and the original URI suffix, except that BMP signature
detection requires at least 14 bytes and no conflicting specific MIME declaration. Empty MIME and
`application/octet-stream` are treated as unspecified for BMP, ignoring case and parameters.
A specific MIME that conflicts with BMP magic also takes priority over the URI suffix. TGA 1.0
needs a MIME or URI hint. TGA 2.0 can be identified by its footer, including up to three zero
alignment bytes.
Transcoding leaves unknown encodings such as KTX2 and URI-only images available to the caller.
Direct RGBA8 decoding returns an error when no supported raster payload is present. Failed header
checks, unsupported variants of a recognized format, exceeded limits and decoder errors fail the
pass. The crate reads borrowed scene data and performs every write in memory.

Decoding produces straight-alpha RGBA8 in top-to-bottom row order. Encoded grayscale fills
RGB. Raw R and RG layouts preserve their red and green lanes and fill absent color lanes with zero.
Opaque inputs receive alpha 255. The codec maps unsigned 16-bit values to the nearest 8-bit value.
Raw float channels must be finite in `[0, 1]` and are rounded to the nearest 8-bit value. Raw
multibyte channels are little-endian. Except during downscaling and KTX2 resampling, no color
transfer is applied. There is no gamut conversion, tone mapping or EXIF orientation. Replacements
omit source color profiles and other file metadata. The pass preserves scene metadata, image IDs and the original
URI. Animated PNG and WebP are unsupported. TGA support covers the variants accepted by `image`
with a zero-based palette, if present, and non-interleaved rows.

DDS accepts one 2D texture. Legacy and DX10 headers are supported. The codec validates the declared
mip layout and encodes the base level. DDS arrays, cube maps, volumes and DX10 1D textures are
unsupported. The profile includes BC1 through BC7, RGBA8, BGRA8, their opaque X-channel variants,
legacy BGR24, and tightly packed normalized integer layouts including R8, RG8, R16, RG16, RGBA16,
RGB565, RGB10A2 and legacy luminance. Signed and unsigned BC6H samples are clipped to `[0, 1]`
without tone mapping. Unnormalized integer DXGI formats, uncompressed HDR, padded uncompressed
rows and custom alpha are unsupported. BC4 and BC5 retain
R and RG respectively, with zero in absent color lanes. Signed BC4/5 maps `-1`, `0` and `1` to
`0`, `128` and `255` respectively. DDS sRGB formats keep decoded sample values. Declared opaque
alpha becomes 255 and declared premultiplied alpha, including DXT2/DXT4, is converted to straight
alpha.

`DecodeLimits` defaults to a maximum of 8192 pixels on either axis, 128 MiB for live pixel and
decode work planes, and 128 MiB of encoded input per recognized image. Header inspection checks
the extra RGBA8 copy needed to create shared pixels. Already shared RGBA8 data needs no copy.
JPEG decoding accounts for MCU-aligned coefficient planes in progressive and multi-scan
images and full-width coefficient and upsampling scratch for all layouts. The working allocations
are released before color conversion. JPEG passthrough does not allocate these planes. For WebP, the cap includes
the 16×16-macroblock-padded YUV planes and any temporary RGBA or alpha planes alongside the
decoder output. The lossless decoder in `image-webp` 0.2.5, also used for compressed `ALPH`, retains
the predictor and color transform maps and the color-index palette. The cap reserves both maps at
the smallest permitted tile size (4×4) and the largest palette (256 RGBA entries). It also reserves
the larger of the transient entropy image (4-byte pixels and 2-byte indices per tile) and the
extracted alpha plane because those allocations do not overlap. Entropy tables, color caches and
other codec-internal scratch space are outside this pixel-plane cap. WebP encoding checks the input and encoder work planes (its upstream encoder builds the compressed
frame internally before handing bytes to the budgeted sink). JPEG encoding checks the input and
RGB8 staging plane (7 bytes/pixel) and streams 8×8 blocks directly to the budgeted sink. PNG, JPEG,
and WebP enforce the pass's remaining aggregate output budget at the sink. Uncompressed KTX2 checks
its complete container size before allocating; Zstandard KTX2 streams UASTC 4×4 blocks directly into
the per-mip Zstandard encoder under the remaining output budget without allocating an uncompressed
mip buffer. Cancellation is polled at available stage, row, block, and output boundaries.
Third-party pixel decode and WebP entropy encoding run synchronously before returning control.

The crate targets Rust 1.95 and `wasm32-unknown-unknown`. It uses the Rust `image`, `image-webp`,
`png`, `zune-jpeg`, `rusty_dds`, and `ruzstd` dependencies without an external C/C++ encoder or
decoder.
