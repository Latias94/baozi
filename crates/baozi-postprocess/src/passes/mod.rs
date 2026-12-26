//! Built-in geometry and scene processing passes.

mod animation;
pub(crate) mod attribute_remap;
mod bake_uv_transforms;
mod batch_materials;
mod bone_weights;
mod bounds;
mod cache_opt;
mod clone_bytes;
mod convert_materials;
#[cfg(feature = "fingerprint")]
mod fingerprint;
mod fix_normals;
mod float_scale;
mod join_vertices;
mod lightmap_uv;
mod lod;
mod metadata_hash;
mod narrow_positions;
mod normal_flip;
mod normalize;
mod normalize_vrm;
mod normals;
mod optimize_graph;
mod optimize_meshes;
mod ordered;
mod overdraw;
mod pack_decal_atlas;
pub mod pack_uvs;
mod position_ids;
mod pretransform;
pub mod project_multiview;
mod redundant_materials;
mod reorder_skin;
mod sanitize;
pub(crate) mod scene_references;
mod simplify;
mod space;
mod split_bones;
mod split_meshes;
mod surface_positions;
mod tangents;
pub(crate) mod topology;
mod transcode_images;
pub(crate) mod triangulate;
mod vertex_fetch;
pub(crate) mod vertex_map;

pub use animation::{
    BakeEulerRotations, BakeEulerRotationsStats, ClipSelector, ClipSplitSpec, SanitizeAnimations,
    SanitizeAnimationsStats, SplitAnimationClips, SplitAnimationClipsStats,
};
pub use bake_uv_transforms::BakeTextureTransforms;
pub use batch_materials::BatchMaterials;
pub use bone_weights::LimitBoneWeights;
pub use bounds::{GenerateBounds, GenerateBoundsStats, GenerateReferencedBounds};
pub use cache_opt::OptimizeVertexCache;
pub use convert_materials::ConvertMaterialsToMetallicRoughness;
#[cfg(feature = "fingerprint")]
pub use fingerprint::canonical_geometry_hash;
pub use fix_normals::{FixInfacingNormals, FixInfacingNormalsStats};
pub use join_vertices::{UnifyAndJoinVertices, UnifyAndJoinVerticesStats};
pub use lightmap_uv::GenerateLightmapUv;
pub use lod::{LodEntry, LodLevelSpec, build_lod_chain, into_lod_chain};
pub use narrow_positions::NarrowPositionsToF32;
pub use normal_flip::FlipNormalGreen;
pub use normalize::{NormalizeAnchor, NormalizeMode, NormalizeScene};
pub use normalize_vrm::{NormalizeVrm, NormalizeVrmStats};
pub use normals::{GenerateNormals, GenerateNormalsStats, NormalMode};
pub use optimize_graph::OptimizeGraph;
pub use optimize_meshes::OptimizeMeshes;
pub use overdraw::OptimizeOverdraw;
pub use pack_decal_atlas::PackDecalAtlas;
pub use pack_uvs::{PackUvs, UvPackDestination, UvPackLimits, UvPackScope, UvTexelDensity};
pub use pretransform::PreTransformVertices;
pub use project_multiview::{
    MultiviewViewInput, ProjectMultiviewConfig, ProjectMultiviewPass, ProjectedViewImage,
    ProjectionView,
};
pub use redundant_materials::RemoveRedundantMaterials;
pub use reorder_skin::{
    IntermediateJointPolicy, ReorderSkinMeshSplit, ReorderSkinPalette, ReorderSkinPaletteReport,
    ReorderSkinPaletteStats,
};
pub use sanitize::{
    RemoveDegenerates, RemoveDegeneratesStats, SanitizeInvalidData, SanitizeInvalidDataStats,
};
pub use simplify::{SimplifyMesh, SimplifyMeshStats};
pub use space::{ConvertSpace, FlipUVs};
pub use split_bones::SplitByBoneCount;
pub use split_meshes::SplitLargeMeshes;
pub use tangents::{GenerateBakedTextureTangents, GenerateTangents, GenerateTangentsStats};
pub use transcode_images::{
    ImageTextureUsage, ImageTranscodeRequest, ImageTranscoder, TranscodeImages, TranscodedImage,
};
pub use triangulate::Triangulate;
pub use vertex_fetch::OptimizeVertexFetch;
