//! Resolve conversion presets, target conventions, and post-processing passes.

use baozi::export::formats::gltf::GltfCompression;
use baozi::image_codec::{
    DecodeLimits, FlipNormalGreen, Ktx2Supercompression, PackPbrChannels, TextureTranscoder,
};
use baozi::postprocess::{
    ClipSelector, ClipSplitSpec, GenerateBakedTextureTangents, PassStage, RemoveRedundantMaterials,
    SimplifyMesh, SplitAnimationClips,
};
use baozi::{ImportLimits, Pipeline, PostProcessFlags as Flags, SceneSpace};

use crate::cli::{
    Compression, ConvertArgs, EngineTarget, NormalHandedness, Preset, Supercompression,
    TextureFormat,
};

use crate::commands::mating::TrackedProjection;

impl From<Compression> for GltfCompression {
    fn from(compression: Compression) -> Self {
        match compression {
            Compression::None => Self::None,
            Compression::Quantize => Self::Quantized,
            Compression::Meshopt => Self::Meshopt,
        }
    }
}

impl TextureFormat {
    pub(super) const fn requires_gltf(self) -> bool {
        matches!(self, Self::Webp | Self::Ktx2 | Self::Web)
    }
}

impl From<Supercompression> for Ktx2Supercompression {
    fn from(compression: Supercompression) -> Self {
        match compression {
            Supercompression::None => Self::None,
            Supercompression::Zstd => Self::zstd(),
        }
    }
}

pub(super) struct PresetOptions {
    pub(super) gltf_output: bool,
    pub(super) compress: Compression,
    pub(super) texture_format: TextureFormat,
    optimize: Option<bool>,
    mipmaps: bool,
    max_texture_size: Option<u32>,
    ktx2_supercompression: Option<Supercompression>,
    jpeg_quality: Option<u8>,
    keep_smaller_source: bool,
}

impl PresetOptions {
    pub(super) fn resolve(args: &ConvertArgs) -> Self {
        let gltf_output = args.is_gltf_output();
        let web_target = args.target == Some(EngineTarget::Web);
        let web = web_target || matches!(args.preset, Preset::Web);
        let compression = if web && gltf_output {
            Compression::Meshopt
        } else {
            Compression::None
        };
        let texture_default = if web && gltf_output {
            TextureFormat::Web
        } else {
            TextureFormat::Preserve
        };
        let texture_format = args.texture_format.unwrap_or(texture_default);
        let ktx2 = matches!(texture_format, TextureFormat::Ktx2);

        Self {
            gltf_output,
            compress: args.compress.unwrap_or(compression),
            texture_format,
            optimize: args
                .optimize
                .or((web || args.target.is_some()).then_some(true)),
            mipmaps: args.mipmaps.unwrap_or(web && ktx2),
            max_texture_size: args.max_texture_size.or(web.then_some(2048)),
            ktx2_supercompression: args
                .ktx2_supercompression
                .or(ktx2.then_some(Supercompression::Zstd)),
            jpeg_quality: args.jpeg_quality,
            keep_smaller_source: web_target && args.texture_format.is_none(),
        }
    }

    pub(super) fn check_texture_flags(&self, args: &ConvertArgs) -> Result<(), &'static str> {
        if matches!(self.texture_format, TextureFormat::Ktx2) {
            if self.max_texture_size.is_some_and(|size| size < 4) {
                return Err("--max-texture-size must be at least 4 with --texture-format ktx2.");
            }
        } else {
            if self.mipmaps || args.mipmaps.is_some() {
                return Err("--mipmaps requires --texture-format ktx2.");
            }
            if self.ktx2_supercompression.is_some() {
                return Err("--ktx2-supercompression requires --texture-format ktx2.");
            }
        }
        let encodes_jpeg = matches!(
            self.texture_format,
            TextureFormat::Jpeg | TextureFormat::Web
        ) || matches!(self.texture_format, TextureFormat::Preserve)
            && self.max_texture_size.is_some();
        if self.jpeg_quality.is_some() && !encodes_jpeg {
            return Err(
                "--jpeg-quality requires --texture-format jpeg or web, or preserve with --max-texture-size.",
            );
        }
        Ok(())
    }

    pub(super) fn pipeline(
        &self,
        args: &ConvertArgs,
        limits: ImportLimits,
        projection: Option<TrackedProjection>,
    ) -> Option<Pipeline> {
        let default_space = self.default_space(args);
        let normalization = args.normalization();
        let mut target_space = args
            .space
            .filter(|_| !self.gltf_output)
            .map(SceneSpace::from)
            .or_else(|| args.target.map(|_| default_space));
        if !self.gltf_output
            && let Some(unit) = args.unit
        {
            target_space
                .get_or_insert(default_space)
                .unit_scale_to_meters = Some(unit.meters());
        } else if self.gltf_output && args.spatial.max_batch_extent.is_some() {
            target_space = Some(SceneSpace::GLTF);
        } else if self.gltf_output && args.normalize_extent.is_some() {
            target_space
                .get_or_insert(default_space)
                .unit_scale_to_meters = SceneSpace::GLTF.unit_scale_to_meters;
        }
        if args.ground && args.space.is_none() && args.target.is_none() && args.writes("3mf") {
            target_space.get_or_insert(default_space).up_axis = SceneSpace::BLENDER.up_axis;
        }
        let mut flags = Flags::empty();
        flags.set(Flags::FLIP_UVS, args.flip_uvs);
        flags.set(Flags::NORMALIZE_VRM, args.normalize_vrm);
        flags.set(Flags::SANITIZE_ANIMATIONS, args.sanitize_animations);
        flags.set(Flags::BAKE_EULER_ROTATIONS, args.bake_euler);
        flags.set(Flags::REORDER_SKIN_PALETTE, args.reorder_skin);
        let use_material_tangents =
            args.target.is_some() && matches!(args.preset, Preset::None | Preset::Fast);
        let optimize = self.optimize == Some(true);
        if optimize {
            flags.insert(
                Flags::REMOVE_REDUNDANT_MATERIALS
                    | Flags::OPTIMIZE_GRAPH
                    | Flags::OPTIMIZE_MESHES
                    | Flags::OPTIMIZE_VERTEX_CACHE
                    | Flags::OPTIMIZE_OVERDRAW
                    | Flags::OPTIMIZE_VERTEX_FETCH,
            );
        }
        flags.set(
            Flags::TRIANGULATE,
            args.simplify.is_some()
                || projection.is_some()
                || args.target.is_some()
                || optimize && (self.gltf_output || args.writes("stl") || args.writes("3mf")),
        );

        let decode_limits = DecodeLimits::from_import_limits(limits);
        let transcoder = self.transcoder(decode_limits);
        let normal_target = if args.target.is_some()
            || args
                .normal_handedness
                .is_some_and(|normal| normal != NormalHandedness::Auto)
        {
            self.normal_handedness(args).map_convention()
        } else {
            None
        };
        let packing = args.uv.pass();
        let mut pipeline = match args.preset {
            Preset::None if args.target.is_some() => Pipeline::from_flags(
                Flags::TRIANGULATE
                    | Flags::GENERATE_NORMALS
                    | Flags::UNIFY_AND_JOIN_VERTICES
                    | Flags::REMOVE_DEGENERATES
                    | Flags::SANITIZE_INVALID_DATA
                    | Flags::LIMIT_BONE_WEIGHTS
                    | Flags::GENERATE_BOUNDS,
            ),
            Preset::None
                if flags.is_empty()
                    && target_space.is_none()
                    && transcoder.is_none()
                    && normalization.is_none()
                    && packing.is_none()
                    && normal_target.is_none()
                    && projection.is_none()
                    && args.split_clip.is_empty()
                    && args.spatial.max_batch_extent.is_none()
                    && !args.spatial.lightmap_uv =>
            {
                return None;
            }
            Preset::None => Pipeline::new(),
            Preset::Fast => Pipeline::realtime_fast(),
            Preset::Quality => Pipeline::realtime_quality(),
            Preset::Max if self.optimize == Some(false) => Pipeline::realtime_quality().with_flags(
                Flags::FIX_INFACING_NORMALS
                    | Flags::BAKE_TEXTURE_TRANSFORMS
                    | Flags::SPLIT_BY_BONE_COUNT
                    | Flags::SPLIT_LARGE_MESHES,
            ),
            Preset::Max => Pipeline::max_quality(),
            Preset::Gpu => Pipeline::for_gpu(target_space.take().unwrap_or(default_space)),
            Preset::Web => Pipeline::realtime_quality()
                .with_target_space(target_space.take().unwrap_or(default_space)),
        }
        .with_flags(flags);
        if !args.split_clip.is_empty() {
            let specs = args
                .split_clip
                .iter()
                .map(|item| {
                    let source = match item.source.as_deref() {
                        None => ClipSelector::Index(0),
                        Some(src) if item.force_source_name => ClipSelector::Name(src.to_owned()),
                        Some(src) => src.parse::<usize>().map_or_else(
                            |_| ClipSelector::Name(src.to_owned()),
                            ClipSelector::Index,
                        ),
                    };
                    ClipSplitSpec::new(source, item.name.clone(), item.start_sec, item.end_sec)
                })
                .collect();
            pipeline = pipeline.with_stage(
                PassStage::Animation,
                SplitAnimationClips::new(specs).with_keep_sources(args.keep_split_sources),
            );
        }
        if let Some(pack) = packing {
            pipeline = pipeline.insert_before(Flags::GENERATE_TANGENTS, pack);
        }
        if use_material_tangents {
            pipeline =
                pipeline.insert_after(Flags::GENERATE_TANGENTS, GenerateBakedTextureTangents);
        }
        if let Some(ratio) = args.simplify {
            pipeline = if ratio == 0.0 {
                pipeline.with_simplify(SimplifyMesh::default().with_target_triangles(Some(0)))
            } else {
                pipeline.with_simplify_ratio(ratio)
            };
        }
        if let Some(space) = target_space {
            pipeline = pipeline.with_target_space(space);
        }
        if let Some(normalization) = normalization {
            pipeline = pipeline.with_stage(PassStage::SpaceAndTransform, normalization);
        }
        if let Some(meters) = args.spatial.max_batch_extent {
            pipeline = pipeline.with_max_batch_extent_meters(meters);
        }
        if args.spatial.lightmap_uv {
            pipeline = pipeline.with_lightmap_uv();
        }
        const DEFAULT_MAX_OUTPUT_BYTES: usize = 512 * 1024 * 1024;
        let output_cap = usize::try_from(limits.max_total_bytes)
            .unwrap_or(usize::MAX)
            .min(DEFAULT_MAX_OUTPUT_BYTES);
        let projected = projection.is_some();
        if let Some(projection) = projection {
            pipeline = pipeline.with(projection);
        }
        if let Some(target) = args.target {
            let mut pack = if target == EngineTarget::Unity && !self.gltf_output {
                PackPbrChannels::unity_metallic_smoothness()
            } else {
                PackPbrChannels::orm()
            };
            if self.keep_smaller_source {
                pack = pack.with_keep_smaller_source(true);
            }
            let pack = pack
                .with_limits(decode_limits)
                .with_max_output_bytes(output_cap);
            pipeline = if projected {
                pipeline.with(pack)
            } else {
                pipeline.insert_before(Flags::REMOVE_REDUNDANT_MATERIALS, pack)
            };
        }
        if projected {
            pipeline = pipeline.with(RemoveRedundantMaterials::default());
        }
        if let Some(target) = normal_target {
            pipeline = pipeline.with(
                FlipNormalGreen::to_handedness(target)
                    .with_limits(decode_limits)
                    .with_max_output_bytes(output_cap),
            );
        }
        if let Some(transcoder) = transcoder {
            pipeline = pipeline.with(transcoder.into_pass().with_max_output_bytes(output_cap));
        }
        Some(pipeline)
    }

    fn default_space(&self, args: &ConvertArgs) -> SceneSpace {
        if let Some(target) = args.target {
            return match (self.gltf_output, target) {
                (false, EngineTarget::Unreal) => SceneSpace::UNREAL,
                (false, EngineTarget::Unity) => SceneSpace::UNITY,
                _ => SceneSpace::GLTF,
            };
        }
        if !matches!(args.preset, Preset::Gpu | Preset::Web) {
            SceneSpace::UNKNOWN
        } else if self.gltf_output || ["usda", "usdc", "usdz"].iter().any(|ext| args.writes(ext)) {
            SceneSpace::GLTF
        } else if args.writes("3mf") {
            SceneSpace::BLENDER
        } else {
            SceneSpace::WGPU
        }
    }

    pub(super) fn normal_handedness(&self, args: &ConvertArgs) -> NormalHandedness {
        args.normal_handedness
            .filter(|&value| value != NormalHandedness::Auto)
            .unwrap_or(
                if args.target == Some(EngineTarget::Unreal) && !self.gltf_output {
                    NormalHandedness::Directx
                } else {
                    NormalHandedness::Opengl
                },
            )
    }

    fn transcoder(&self, limits: DecodeLimits) -> Option<TextureTranscoder> {
        let mut transcoder = match self.texture_format {
            TextureFormat::Preserve if self.max_texture_size.is_none() => return None,
            TextureFormat::Preserve => TextureTranscoder::preserve(),
            TextureFormat::Png => TextureTranscoder::png().with_native_passthrough(false),
            TextureFormat::Jpeg => TextureTranscoder::jpeg(),
            TextureFormat::Webp => TextureTranscoder::webp(),
            TextureFormat::Web => {
                TextureTranscoder::web().with_keep_smaller_source(self.keep_smaller_source)
            }
            TextureFormat::Ktx2 => TextureTranscoder::ktx2_uastc().with_mipmaps(self.mipmaps),
        }
        .with_max_dimension(self.max_texture_size)
        .with_limits(limits);
        if let Some(compression) = self.ktx2_supercompression {
            transcoder = transcoder.with_ktx2_supercompression(compression.into());
        }
        if let Some(quality) = self.jpeg_quality {
            transcoder = transcoder.with_jpeg_quality(quality);
        }
        Some(transcoder)
    }
}

impl EngineTarget {
    pub(super) const fn gltf_profile(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Unreal => Some((
                "target.unreal_gltf_profile",
                "glTF and GLB keep glTF axes and meters. The default for Unreal's glTF importer is OpenGL +Y normals. The --normal-handedness setting selects between OpenGL +Y and DirectX -Y normals.",
            )),
            Self::Unity => Some((
                "target.unity_gltf_profile",
                "glTF and GLB use glTF space and standard ORM for Unity glTFast and UnityGLTF. Other outputs use Unity space and Metallic + Smoothness packing by default.",
            )),
            _ => None,
        }
    }
}
