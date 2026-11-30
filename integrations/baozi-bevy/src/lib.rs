#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Load Baozi models as native Bevy scene assets.

mod animation;
mod material;
mod mesh;
mod projection;
mod source;

use baozi::{
    Diagnostic, ImportError, ImportErrorKind, ImportLimits, Importer, Pipeline, SceneSpace,
    eval::EvalError,
    image_codec::DecodeImagesToRaw,
    postprocess::{PassContext, PostProcessErrorKind},
    scene::UvOrigin,
};
use bevy::{
    animation::{AnimatedBy, AnimationTargetId, graph::AnimationGraphHandle},
    asset::{AssetApp, AssetLoader, AsyncReadExt, LoadContext, ReadAssetBytesError, io::Reader},
    camera::visibility::NoFrustumCulling,
    mesh::{
        morph::{MeshMorphWeights, MorphBuildError, MorphWeights},
        skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
    },
    prelude::*,
    reflect::TypePath,
    scene::ScenePlugin,
    transform::components::TransformTreeChanged,
};

/// Installs [`BaoziAssetLoader`] after Bevy's `AssetPlugin`.
///
/// Use `DefaultPlugins` for rendering. Headless apps can use `MinimalPlugins`,
/// `AssetPlugin`, and `TransformPlugin`. Add Bevy's
/// [`MorphPlugin`](bevy::render::mesh::MorphPlugin) to synchronize animated
/// morph weights with the projected meshes when running without `RenderPlugin`.
#[derive(Default)]
pub struct BaoziPlugin;

impl Plugin for BaoziPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<ScenePlugin>() {
            app.add_plugins(ScenePlugin);
        }
        if !app.is_plugin_added::<AnimationPlugin>() {
            app.add_plugins(AnimationPlugin);
        }
        init_asset::<Mesh>(app);
        init_asset::<Image>(app);
        init_asset::<StandardMaterial>(app);
        init_asset::<SkinnedMeshInverseBindposes>(app);
        app.register_type::<Name>()
            .register_type::<Transform>()
            .register_type::<GlobalTransform>()
            .register_type::<TransformTreeChanged>()
            .register_type::<ChildOf>()
            .register_type::<Children>()
            .register_type::<Visibility>()
            .register_type::<InheritedVisibility>()
            .register_type::<ViewVisibility>()
            .register_type::<Mesh3d>()
            .register_type::<MeshMaterial3d<StandardMaterial>>()
            .register_type::<NoFrustumCulling>()
            .register_type::<SkinnedMesh>()
            .register_type::<MorphWeights>()
            .register_type::<MeshMorphWeights>()
            .register_type::<AnimationPlayer>()
            .register_type::<AnimationGraphHandle>()
            .register_type::<AnimationTargetId>()
            .register_type::<AnimatedBy>()
            .register_asset_loader(BaoziAssetLoader::default());
    }
}

fn init_asset<A: Asset>(app: &mut App) {
    if !app.world().contains_resource::<Assets<A>>() {
        app.init_asset::<A>();
    }
}

/// Imports a model and its relative sidecars from a Bevy asset source.
///
/// The primary asset is a Bevy [`Scene`]. The loader also produces labeled meshes,
/// materials, images, inverse bind poses, and animation clips. The GPU pipeline
/// includes [`baozi::postprocess::ConvertMaterialsToMetallicRoughness`] before the
/// raw image pass.
#[derive(TypePath)]
pub struct BaoziAssetLoader {
    importer: Importer,
    pipeline: Pipeline,
}

impl Default for BaoziAssetLoader {
    fn default() -> Self {
        Self {
            importer: Importer::default(),
            pipeline: Pipeline::for_gpu(SceneSpace::WGPU).with(DecodeImagesToRaw::new()),
        }
    }
}

/// A failed read, import, or Bevy projection.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum BaoziLoadError {
    /// Reading the primary Bevy asset failed.
    #[error("could not read model: {0}")]
    Read(#[from] std::io::Error),
    /// Reading a referenced asset from the same Bevy source failed.
    #[error("could not read model dependency {path}: {source}")]
    Dependency {
        /// Resolved path in the Bevy asset source.
        path: String,
        /// Bevy's underlying read error.
        source: Box<ReadAssetBytesError>,
    },
    /// The asset path cannot be represented in Baozi's relative namespace.
    #[error("invalid relative Bevy asset path: {0}")]
    Path(String),
    /// Baozi rejected the source data or could not run the conditioning pipeline.
    #[error(transparent)]
    Import(#[from] ImportError),
    /// The authored pose or instance palette could not be evaluated.
    #[error(transparent)]
    Evaluation(#[from] EvalError),
    /// The scene uses data that cannot safely be represented in Bevy.
    #[error("cannot project Baozi scene to Bevy: {0}")]
    Projection(String),
    /// Bevy could not build the morph target data.
    #[error(transparent)]
    Morph(#[from] MorphBuildError),
}

impl AssetLoader for BaoziAssetLoader {
    type Asset = Scene;
    type Settings = ();
    type Error = BaoziLoadError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &(),
        context: &mut LoadContext<'_>,
    ) -> Result<Scene, Self::Error> {
        let limits = self.importer.limits();
        let maximum = limits.max_file_bytes.min(limits.max_total_bytes);
        let mut bytes = Vec::new();
        reader
            .take(maximum.saturating_add(1))
            .read_to_end(&mut bytes)
            .await?;
        ImportLimits::check_bytes("primary file bytes", bytes.len() as u64, maximum)?;
        let path = source::primary_path(context)?;
        let io = source::preload(&self.importer, &path, bytes, context).await?;
        let mut report = self.importer.read_asset(&io, &path)?;
        let restore_authored_uv_signs = report.scene.space.uv_origin == Some(UvOrigin::BottomLeft);
        let mut passes = PassContext::default()
            .with_cancellation(self.importer.options().cancellation().clone())
            .with_max_diagnostics(
                limits
                    .max_diagnostics
                    .saturating_sub(report.diagnostics.len()),
            );
        let result = self
            .pipeline
            .run_with(&mut report.scene, &mut passes)
            .map_err(|error| {
                ImportError::from(if matches!(error.kind(), PostProcessErrorKind::Cancelled) {
                    ImportErrorKind::Cancelled
                } else {
                    ImportErrorKind::Processing(Box::new(error))
                })
            });
        report.diagnostics.extend(
            passes
                .into_diagnostics()
                .into_iter()
                .map(|warning| Diagnostic::warning(warning.code, warning.message)),
        );
        if let Err(error) = result.and_then(|()| limits.validate_scene(&report.scene)) {
            return Err(error
                .with_import_context(
                    Some(report.format),
                    Some(path),
                    report.observed_assets,
                    report.diagnostics,
                )
                .into());
        }
        for diagnostic in report.diagnostics.iter() {
            bevy::log::warn!(
                "{}: {}: {}",
                context.path(),
                diagnostic.code,
                diagnostic.message
            );
        }
        projection::scene(report.scene, context, limits, restore_authored_uv_signs)
    }

    fn extensions(&self) -> &[&str] {
        &[
            "gltf", "glb", "vrm", "obj", "stl", "ply", "fbx", "dae", "3mf", "usd", "usda", "usdc",
            "usdz",
        ]
    }
}

fn labeled<A: Asset>(context: &mut LoadContext<'_>, label: String, value: A) -> Handle<A> {
    context.add_labeled_asset(label.clone(), value);
    context.get_label_handle(label)
}
