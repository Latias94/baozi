//! Decode and transcode bounded raster inputs through the public image APIs.

use std::io::Read as _;

use baozi::{
    CancellationToken, PassContext, PostProcessError, Scene,
    image_codec::{DecodeLimits, DecodedImage, TextureTranscoder, decode_image_rgba8},
    postprocess::PostProcessPass,
    scene::{
        AlphaMode, BlendMode, ColorInterpretation, Image, ImageData, ImageId, Material, Texture,
        TextureBinding, TextureId, TextureRole,
    },
};
use ruzstd::decoding::StreamingDecoder;

const MAX_INPUT_BYTES: usize = 8 * 1024;
const MAX_OUTPUT_BYTES: usize = 256 * 1024;
const MAX_PIXEL_BYTES: usize = 256 * 1024;
const MAX_DIMENSION: u32 = 128;
const PNG: &str = "image/png";
const WEBP: &str = "image/webp";
const JPEG: &str = "image/jpeg";
const KTX2: &str = "image/ktx2";

#[derive(Clone, Copy)]
enum Target {
    Png,
    Webp,
    Jpeg,
    Web,
    Preserve,
    Ktx2Zstd,
}

impl Target {
    fn transcoder(self) -> TextureTranscoder {
        match self {
            Self::Png => TextureTranscoder::png(),
            Self::Webp => TextureTranscoder::webp(),
            Self::Jpeg => TextureTranscoder::jpeg(),
            Self::Web => TextureTranscoder::web(),
            Self::Preserve => TextureTranscoder::preserve(),
            Self::Ktx2Zstd => TextureTranscoder::ktx2_uastc_zstd(),
        }
    }

    fn accepts_mime(self, mime: &str, source_mime: Option<&str>) -> bool {
        match self {
            Self::Png => mime == PNG,
            Self::Webp => mime == WEBP,
            Self::Jpeg => mime == JPEG,
            Self::Web => matches!(mime, JPEG | WEBP),
            Self::Preserve => mime == source_mime.unwrap_or(PNG),
            Self::Ktx2Zstd => mime == KTX2,
        }
    }
}

#[derive(Clone, Copy)]
struct Input<'a> {
    payload: &'a [u8],
    target: Target,
    binding: TextureBinding,
    alpha_mode: AlphaMode,
    native_passthrough: bool,
    mipmaps: bool,
    max_dimension: Option<u32>,
    jpeg_quality: u8,
    limits: DecodeLimits,
    max_output_bytes: usize,
}

impl<'a> Input<'a> {
    fn parse(data: &'a [u8]) -> Option<Self> {
        let (&[control, dimension, jpeg_quality, output_budget], payload) =
            data.split_first_chunk::<4>()?;
        if payload.len() > MAX_INPUT_BYTES {
            return None;
        }

        let targets = [
            Target::Png,
            Target::Webp,
            Target::Jpeg,
            Target::Web,
            Target::Preserve,
            Target::Ktx2Zstd,
        ];
        let usage = (control >> 3) & 3;
        let role = [
            TextureRole::BaseColor,
            TextureRole::Normal,
            TextureRole::Occlusion,
            TextureRole::BaseColor,
        ][usize::from(usage)];
        let mut binding = TextureBinding::new(role, TextureId(0));
        if usage == 3 {
            binding.color_interpretation = ColorInterpretation::LinearColor;
        }
        let alpha_mode = if control & 0x20 != 0 {
            AlphaMode::Blend(BlendMode::Alpha)
        } else {
            AlphaMode::Opaque
        };

        Some(Self {
            payload,
            target: targets[usize::from(control & 7) % targets.len()],
            binding,
            alpha_mode,
            native_passthrough: control & 0x40 != 0,
            mipmaps: control & 0x80 != 0,
            max_dimension: (dimension != 0).then(|| u32::from(dimension).clamp(4, MAX_DIMENSION)),
            jpeg_quality,
            limits: decode_limits(MAX_INPUT_BYTES),
            max_output_bytes: match output_budget {
                0 => MAX_OUTPUT_BYTES,
                value => 4 * usize::from(value).pow(2),
            },
        })
    }

    fn run(self) -> Result<Scene, PostProcessError> {
        let source_mime = raster_mime(self.payload);
        let source = Image::new(ImageData::Encoded {
            bytes: self.payload.into(),
            media_type: source_mime.map(str::to_owned),
            uri: None,
        });
        let cancellation = CancellationToken::new();
        let source_size = decode_image_rgba8(&source, self.limits, &cancellation)
            .ok()
            .map(|decoded| assert_rgba(&decoded, self.limits));

        let mut scene = Scene::new();
        scene.images.push(source.clone());
        scene.textures.push(Texture::new(ImageId(0)));
        let mut material = Material::pbr_metallic_roughness(Default::default());
        material.bindings.push(self.binding);
        material.alpha_mode = self.alpha_mode;
        scene.materials.push(material);
        let mut context = PassContext::new().with_cancellation(cancellation.clone());
        let result = self
            .target
            .transcoder()
            .with_limits(self.limits)
            .with_max_dimension(self.max_dimension)
            .with_native_passthrough(self.native_passthrough)
            .with_jpeg_quality(self.jpeg_quality)
            .with_mipmaps(self.mipmaps)
            .into_pass()
            .with_max_output_bytes(self.max_output_bytes)
            .run(&mut scene, &mut context);

        let output = &scene.images[0];
        if let Err(error) = result {
            assert!(
                output.data == source.data,
                "failed transcode changed the image"
            );
            return Err(error);
        }
        if output.data == source.data {
            // A passthrough or unrecognized payload does not consume the output budget.
            if let (Some(size), Some(maximum)) = (source_size, self.max_dimension) {
                assert!(size.into_iter().all(|axis| axis <= maximum));
            }
            return Ok(scene);
        }

        let ImageData::Encoded {
            bytes,
            media_type: Some(mime),
            ..
        } = &output.data
        else {
            panic!("transcode must produce encoded bytes with a MIME type");
        };
        assert!(!bytes.is_empty() && bytes.len() <= self.max_output_bytes);
        assert!(self.target.accepts_mime(mime, source_mime));
        let size = if mime == KTX2 {
            let srgb = self.binding.color_interpretation == ColorInterpretation::SrgbColor;
            assert_ktx2(bytes, self.mipmaps, srgb)
        } else {
            assert_eq!(raster_mime(bytes), Some(mime.as_str()));
            let limits = decode_limits(MAX_OUTPUT_BYTES);
            let decoded = decode_image_rgba8(output, limits, &cancellation)
                .expect("transcoded raster should decode");
            assert_rgba(&decoded, limits)
        };
        if let Some(maximum) = self.max_dimension {
            assert!(size.into_iter().all(|axis| axis <= maximum));
        }
        Ok(scene)
    }
}

pub fn check(data: &[u8]) {
    if let Some(input) = Input::parse(data) {
        let _ = input.run();
    }
}

fn decode_limits(max_input_bytes: usize) -> DecodeLimits {
    DecodeLimits::default()
        .with_max_dimension(MAX_DIMENSION)
        .with_max_pixel_bytes(MAX_PIXEL_BYTES)
        .with_max_input_bytes(max_input_bytes)
}

fn raster_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(PNG)
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some(JPEG)
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some(WEBP)
    } else {
        None
    }
}

fn assert_rgba(image: &DecodedImage, limits: DecodeLimits) -> [u32; 2] {
    let size = [image.width, image.height];
    assert!(
        size.into_iter()
            .all(|axis| (1..=limits.max_dimension).contains(&axis))
    );
    assert_eq!(
        image.bytes.len(),
        4 * image.width as usize * image.height as usize
    );
    assert!(image.bytes.len() <= limits.max_pixel_bytes);
    size
}

fn assert_ktx2(bytes: &[u8], mipmaps: bool, srgb: bool) -> [u32; 2] {
    const HEADER_BYTES: usize = 80;
    const LEVEL_ENTRY_BYTES: usize = 24;
    const DFD_BYTES: usize = 44;
    assert!(bytes.starts_with(b"\xabKTX 20\xbb\r\n\x1a\n"));
    assert_eq!(read_u32(bytes, 12), 0, "UASTC requires VK_FORMAT_UNDEFINED");
    assert_eq!(read_u32(bytes, 16), 1, "UASTC requires typeSize 1");
    let [width, height] = [read_u32(bytes, 20), read_u32(bytes, 24)];
    assert!(
        [width, height]
            .into_iter()
            .all(|axis| (4..=MAX_DIMENSION).contains(&axis) && axis.is_multiple_of(4))
    );
    let level_count = if mipmaps {
        width.max(height).ilog2() as usize + 1
    } else {
        1
    };
    assert_eq!(read_u32(bytes, 40) as usize, level_count);
    assert_eq!(
        read_u32(bytes, 44),
        2,
        "expected KTX2 Zstandard supercompression"
    );
    let dfd_start = HEADER_BYTES + level_count * LEVEL_ENTRY_BYTES;
    let dfd_end = dfd_start + DFD_BYTES;
    assert_eq!(read_u32(bytes, 48) as usize, dfd_start);
    assert_eq!(read_u32(bytes, 52) as usize, DFD_BYTES);
    assert_eq!(&bytes[56..HEADER_BYTES], &[0; 24], "expected no KVD or SGD");
    let dfd = &bytes[dfd_start..dfd_end];
    assert_eq!(read_u32(dfd, 0) as usize, DFD_BYTES);
    assert_eq!(dfd[12], 166, "expected KHR_DF_MODEL_UASTC");
    assert_eq!(dfd[14], if srgb { 2 } else { 1 });

    let mut end = dfd_end;
    for mip in (0..level_count).rev() {
        let entry = HEADER_BYTES + mip * LEVEL_ENTRY_BYTES;
        assert_eq!(
            read_u64(bytes, entry),
            end as u64,
            "Zstd mips are contiguous and smallest first"
        );
        let size = usize::try_from(read_u64(bytes, entry + 8)).expect("compressed mip length");
        let next = end.checked_add(size).expect("mip range overflow");
        let blocks = |axis: u32| (axis >> mip).max(1).div_ceil(4) as usize;
        let expected = 16 * blocks(width) * blocks(height);
        assert_eq!(read_u64(bytes, entry + 16), expected as u64);
        assert_zstd_frame(&bytes[end..next], expected);
        end = next;
    }
    assert_eq!(end, bytes.len());
    [width, height]
}

fn assert_zstd_frame(frame: &[u8], expected: usize) {
    let mut decoder = StreamingDecoder::new_with_max_window_size(frame, MAX_PIXEL_BYTES as u64)
        .expect("each level starts with a bounded Zstandard frame");
    let mut expanded = vec![0; expected];
    decoder
        .read_exact(&mut expanded)
        .expect("complete UASTC level");
    assert_eq!(decoder.read(&mut [0]).expect("Zstd frame end"), 0);
    assert!(
        decoder.into_inner().is_empty(),
        "trailing compressed level bytes"
    );
}

fn read_u32(bytes: &[u8], start: usize) -> u32 {
    u32::from_le_bytes(bytes[start..][..4].try_into().unwrap())
}

fn read_u64(bytes: &[u8], start: usize) -> u64 {
    u64::from_le_bytes(bytes[start..][..8].try_into().unwrap())
}

#[cfg(test)]
#[path = "image_codec_transcode_tests.rs"]
mod tests;
