#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Load Baozi models as native Bevy scene assets.

mod animation;
mod material;
mod mesh;
mod projection;
mod report;
mod source;

pub use report::{BaoziAnimationEntry, BaoziDiagnostic, BaoziObservedAsset, BaoziSceneReport};

use std::{
    borrow::Cow,
    sync::{Arc, Weak},
};

use baozi::{
    Diagnostic, ImportError, ImportErrorKind, ImportLimits, ImportOptions, Importer, Pipeline,
    SceneSpace,
    eval::EvalError,
    postprocess::{PassContext, PostProcessErrorKind, Severity as PassSeverity},
};
#[cfg(feature = "format-gltf")]
use baozi::{ImportMode, formats::gltf::GltfStrictPreset};
use bevy::{
    animation::{AnimatedBy, AnimationTargetId, graph::AnimationGraphHandle},
    asset::{AssetApp, AssetLoader, LoadContext, LoadDirectError, ReadAssetBytesError, io::Reader},
    camera::visibility::NoFrustumCulling,
    mesh::{
        morph::{MeshMorphWeights, MorphBuildError, MorphWeights},
        skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
    },
    prelude::*,
    reflect::TypePath,
    transform::components::TransformTreeChanged,
    world_serialization::WorldSerializationPlugin,
};

/// File extensions enabled by this crate's own format features.
///
/// Keying the default extension list to `baozi-bevy`'s own features keeps
/// `default-features = false, features = ["format-fbx"]` free of `.gltf`/`.glb`
/// collisions with Bevy's built-in `GltfPlugin`, even when another crate in the
/// workspace activates `baozi/format-gltf` via Cargo feature unification.
const SUPPORTED_EXTENSIONS: &[&str] = &[
    #[cfg(feature = "format-gltf")]
    "gltf",
    #[cfg(feature = "format-gltf")]
    "glb",
    #[cfg(feature = "format-vrm")]
    "vrm",
    #[cfg(feature = "format-obj")]
    "obj",
    #[cfg(feature = "format-stl")]
    "stl",
    #[cfg(feature = "format-ply")]
    "ply",
    #[cfg(feature = "format-fbx")]
    "fbx",
    #[cfg(feature = "format-collada")]
    "dae",
    #[cfg(feature = "format-3mf")]
    "3mf",
    #[cfg(feature = "format-usd")]
    "usd",
    #[cfg(feature = "format-usd")]
    "usda",
    #[cfg(feature = "format-usd")]
    "usdc",
    #[cfg(feature = "format-usd")]
    "usdz",
];

#[derive(Clone, Copy, Debug, Default)]
struct ImportOverrides {
    limits: Option<ImportLimits>,
    #[cfg(feature = "format-gltf")]
    strict_gltf_preset: Option<GltfStrictPreset>,
}

impl ImportOverrides {
    fn apply<'a>(&self, defaults: &'a ImportOptions) -> Cow<'a, ImportOptions> {
        let mut options = Cow::Borrowed(defaults);
        if let Some(limits) = self.limits {
            options = Cow::Owned(options.into_owned().with_limits(limits));
        }
        #[cfg(feature = "format-gltf")]
        if let Some(preset) = self.strict_gltf_preset {
            options = Cow::Owned(
                options
                    .into_owned()
                    .with_mode(ImportMode::Strict)
                    .with_option(preset),
            );
        }
        options
    }
}

/// Installs [`BaoziAssetLoader`] after Bevy's `AssetPlugin`.
///
/// Use `DefaultPlugins` for rendering. Headless apps can use `MinimalPlugins`,
/// `AssetPlugin`, and `TransformPlugin`.
///
/// By default, the plugin registers only the extensions corresponding to
/// `baozi-bevy`'s enabled format features. Use [`BaoziPlugin::with_limits`] or
/// [`BaoziPlugin::with_extensions`] to customize resource budgets or override
/// the registered file extensions at runtime.
#[derive(Clone, Debug, Default)]
pub struct BaoziPlugin {
    importer: Option<Arc<Importer>>,
    overrides: ImportOverrides,
    extensions: Option<Vec<&'static str>>,
}

impl BaoziPlugin {
    /// Creates a plugin with default import limits and feature-selected extensions.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Shares a configured Baozi [`Importer`] with the asset loader.
    ///
    /// The importer's limits apply to discovery, import, and default image decoding.
    /// An explicit [`Self::with_limits`] takes precedence regardless of builder order.
    #[must_use]
    pub fn with_importer(mut self, importer: Arc<Importer>) -> Self {
        self.importer = Some(importer);
        self
    }

    /// Overrides the [`ImportLimits`] used for discovery, import, and default image decoding.
    #[must_use]
    pub fn with_limits(mut self, limits: ImportLimits) -> Self {
        self.overrides.limits = Some(limits);
        self
    }

    /// Enables [`ImportMode::Strict`] and selects the glTF tolerance preset.
    ///
    /// Strict mode applies to every format handled by this loader. Explicit tolerances in
    /// [`baozi::formats::gltf::GltfOptions`] on the importer take precedence over the preset.
    #[cfg(feature = "format-gltf")]
    #[must_use]
    pub fn with_strict_gltf(mut self, preset: GltfStrictPreset) -> Self {
        self.overrides.strict_gltf_preset = Some(preset);
        self
    }

    /// Overrides the file extensions registered with Bevy's [`AssetServer`].
    ///
    /// Pass an explicit subset (for example `["fbx", "usd", "usda", "usdc", "usdz"]`)
    /// when keeping `default` features enabled while letting Bevy's `GltfPlugin`
    /// handle `.gltf` and `.glb`.
    #[must_use]
    pub fn with_extensions(mut self, extensions: impl IntoIterator<Item = &'static str>) -> Self {
        self.extensions = Some(extensions.into_iter().collect());
        self
    }
}

impl Plugin for BaoziPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<WorldSerializationPlugin>() {
            app.add_plugins(WorldSerializationPlugin);
        }
        if !app.is_plugin_added::<AnimationPlugin>() {
            app.add_plugins(AnimationPlugin);
        }
        init_asset::<Mesh>(app);
        init_asset::<Image>(app);
        init_asset::<StandardMaterial>(app);
        init_asset::<SkinnedMeshInverseBindposes>(app);
        init_asset::<BaoziSceneReport>(app);
        let importer = self.importer.clone().unwrap_or_default();
        let mut loader =
            BaoziAssetLoader::configured(importer, self.overrides).with_scene_reports();
        if let Some(extensions) = &self.extensions {
            loader = loader.with_extensions(extensions.iter().copied());
        }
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
            .register_type::<AnimatedBy>();
        loader.register(app);
    }
}

fn init_asset<A: Asset>(app: &mut App) {
    if !app.world().contains_resource::<Assets<A>>() {
        app.init_asset::<A>();
    }
}

/// Imports a model and its relative sidecars from a Bevy asset source.
///
/// The primary asset is a Bevy [`WorldAsset`]. The loader also produces labeled meshes,
/// materials, images, inverse bind poses, and animation clips. [`BaoziPlugin`] enables
/// [`BaoziSceneReport`] assets. For manual registration, initialize the report asset type
/// and call [`Self::with_scene_reports`]. Use [`Self::register`] to enable sidecar loading.
/// The GPU pipeline includes
/// [`baozi::postprocess::ConvertMaterialsToMetallicRoughness`] before the raw image pass.
#[derive(TypePath)]
pub struct BaoziAssetLoader {
    importer: Arc<Importer>,
    sidecar_server: Weak<AssetServer>,
    overrides: ImportOverrides,
    pipeline: Pipeline,
    custom_pipeline: bool,
    scene_reports: bool,
    extensions: Vec<&'static str>,
}

impl Default for BaoziAssetLoader {
    fn default() -> Self {
        Self::configured(Arc::default(), ImportOverrides::default())
    }
}

impl BaoziAssetLoader {
    /// Creates a loader with default importer, GPU conditioning pipeline, and
    /// feature-selected extensions.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers this loader and its bounded sidecar loader with the app's [`AssetServer`].
    ///
    /// Call this after Bevy's [`bevy::asset::AssetPlugin`] and after initializing the asset
    /// types used by the loader. [`BaoziPlugin`] initializes the types it needs.
    ///
    /// Bevy tracks sidecar paths for hot reload. Its supplied-reader API records a default
    /// dependency hash when the loader runs inside a custom asset processor.
    pub fn register(mut self, app: &mut App) {
        self.sidecar_server = source::register_sidecar_loader(app);
        app.register_asset_loader(self);
    }

    /// Replaces the underlying Baozi [`Importer`] with an owned or shared importer.
    ///
    /// Explicit loader limits and strict glTF settings take precedence over importer defaults.
    #[must_use]
    pub fn with_importer(mut self, importer: impl Into<Arc<Importer>>) -> Self {
        self.importer = importer.into();
        self.update_default_pipeline();
        self
    }

    /// Replaces the conditioning [`Pipeline`] run before Bevy scene projection.
    /// The supplied passes retain their own settings when the import limits change.
    #[must_use]
    pub fn with_pipeline(mut self, pipeline: Pipeline) -> Self {
        self.pipeline = pipeline;
        self.custom_pipeline = true;
        self
    }

    /// Overrides the [`ImportLimits`] used for discovery, import, and default image decoding.
    #[must_use]
    pub fn with_limits(mut self, limits: ImportLimits) -> Self {
        self.overrides.limits = Some(limits);
        self.update_default_pipeline();
        self
    }

    /// Enables [`ImportMode::Strict`] and selects the glTF tolerance preset.
    ///
    /// Strict mode applies to every format handled by this loader. Explicit tolerances in
    /// [`baozi::formats::gltf::GltfOptions`] on the importer take precedence over the preset.
    #[cfg(feature = "format-gltf")]
    #[must_use]
    pub fn with_strict_gltf(mut self, preset: GltfStrictPreset) -> Self {
        self.overrides.strict_gltf_preset = Some(preset);
        self
    }

    /// Overrides the file extensions reported to Bevy's [`AssetServer`].
    #[must_use]
    pub fn with_extensions(mut self, extensions: impl IntoIterator<Item = &'static str>) -> Self {
        self.extensions = extensions.into_iter().collect();
        self
    }

    /// Enables the `#Report` labeled asset on a manually registered loader.
    ///
    /// Call `app.init_asset::<BaoziSceneReport>()` before loading. [`BaoziPlugin`]
    /// performs both steps when it installs the loader.
    #[must_use]
    pub fn with_scene_reports(mut self) -> Self {
        self.scene_reports = true;
        self
    }

    /// Returns the extensions this loader will register with Bevy.
    #[must_use]
    pub fn registered_extensions(&self) -> &[&str] {
        &self.extensions
    }

    fn configured(importer: Arc<Importer>, overrides: ImportOverrides) -> Self {
        let pipeline = default_pipeline(*overrides.apply(importer.options()).limits());
        Self {
            importer,
            sidecar_server: Weak::new(),
            overrides,
            pipeline,
            custom_pipeline: false,
            scene_reports: false,
            extensions: SUPPORTED_EXTENSIONS.to_vec(),
        }
    }

    fn update_default_pipeline(&mut self) {
        if !self.custom_pipeline {
            let options = self.overrides.apply(self.importer.options());
            self.pipeline = default_pipeline(*options.limits());
        }
    }
}

fn default_pipeline(limits: ImportLimits) -> Pipeline {
    Pipeline::for_gpu(SceneSpace::WGPU).with(material::DecodeImages::new(limits))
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
    /// A loader registered directly with Bevy encountered a model that needs sidecars.
    #[error("register BaoziAssetLoader with BaoziAssetLoader::register to load model sidecars")]
    SidecarLoaderNotRegistered,
    /// Bevy could not load a sidecar from its bounded reader.
    #[error(transparent)]
    SidecarLoad(#[from] Box<LoadDirectError>),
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
    type Asset = WorldAsset;
    type Settings = ();
    type Error = BaoziLoadError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &(),
        context: &mut LoadContext<'_>,
    ) -> Result<WorldAsset, Self::Error> {
        let options = self.overrides.apply(self.importer.options());
        let limits = options.limits();
        let maximum = limits.max_file_bytes.min(limits.max_total_bytes);
        let bytes = source::read_bounded(reader, maximum).await?;
        ImportLimits::check_bytes("primary file bytes", bytes.len() as u64, maximum)?;
        let path = source::primary_path(context)?;
        let sidecar_server = self.sidecar_server.upgrade();
        let io = source::preload(
            &self.importer,
            &options,
            &path,
            bytes,
            context,
            sidecar_server.as_deref(),
        )
        .await?;
        let mut report = self.importer.read_asset_with(&io, &path, &options)?;
        let mut passes = PassContext::default()
            .with_cancellation(options.cancellation().clone())
            .with_max_diagnostics(
                limits
                    .max_diagnostics
                    .saturating_sub(report.diagnostics.len()),
            );
        #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
        if let Some(pool) = options.thread_pool() {
            passes = passes.with_thread_pool(pool);
        }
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
        report
            .diagnostics
            .extend(passes.into_diagnostics().into_iter().map(|diagnostic| {
                let make = match diagnostic.severity {
                    PassSeverity::Info => Diagnostic::info,
                    PassSeverity::Warning => Diagnostic::warning,
                    PassSeverity::Error => Diagnostic::error,
                };
                make(diagnostic.code, diagnostic.message)
            }));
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
        let scene_report = self.scene_reports.then(|| BaoziSceneReport {
            format: report.format.id.into(),
            diagnostics: report.diagnostics,
            observed_assets: report.observed_assets,
            animations: Vec::new(),
        });
        projection::scene(report.scene, scene_report, path, context, limits)
    }

    fn extensions(&self) -> &[&str] {
        &self.extensions
    }
}

fn labeled<A: Asset>(context: &mut LoadContext<'_>, label: String, value: A) -> Handle<A> {
    context.add_labeled_asset(label.clone(), value);
    context.get_label_handle(label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_limits_preserve_an_explicit_pipeline() {
        let loader = BaoziAssetLoader::new()
            .with_pipeline(Pipeline::for_gpu(SceneSpace::BLENDER))
            .with_limits(ImportLimits::default().with_max_image_bytes(128));
        let mut scene = baozi::Scene::new();
        loader.pipeline.run(&mut scene).unwrap();
        assert_eq!(scene.space, SceneSpace::BLENDER);
    }

    #[test]
    fn default_extensions_match_enabled_format_features() {
        let loader = BaoziAssetLoader::default();
        let exts = loader.registered_extensions();
        assert_eq!(exts.contains(&"gltf"), cfg!(feature = "format-gltf"));
        assert_eq!(exts.contains(&"glb"), cfg!(feature = "format-gltf"));
        assert_eq!(exts.contains(&"vrm"), cfg!(feature = "format-vrm"));
        assert_eq!(exts.contains(&"obj"), cfg!(feature = "format-obj"));
        assert_eq!(exts.contains(&"stl"), cfg!(feature = "format-stl"));
        assert_eq!(exts.contains(&"ply"), cfg!(feature = "format-ply"));
        assert_eq!(exts.contains(&"fbx"), cfg!(feature = "format-fbx"));
        assert_eq!(exts.contains(&"dae"), cfg!(feature = "format-collada"));
        assert_eq!(exts.contains(&"3mf"), cfg!(feature = "format-3mf"));
        assert_eq!(exts.contains(&"usd"), cfg!(feature = "format-usd"));
        assert_eq!(exts.contains(&"usda"), cfg!(feature = "format-usd"));
        assert_eq!(exts.contains(&"usdc"), cfg!(feature = "format-usd"));
        assert_eq!(exts.contains(&"usdz"), cfg!(feature = "format-usd"));
        assert!(!exts.contains(&"bvh"));
        assert!(!exts.contains(&"urdf"));
        assert!(!exts.contains(&"mjcf"));
    }

    #[test]
    fn custom_extensions_and_limits_builders_override_defaults() {
        let mut limits = ImportLimits::default();
        limits.max_file_bytes = 4096;
        let loader = BaoziAssetLoader::new()
            .with_limits(limits)
            .with_extensions(["fbx", "usd"]);
        assert_eq!(loader.registered_extensions(), &["fbx", "usd"]);
        let options = loader.overrides.apply(loader.importer.options());
        assert_eq!(options.limits().max_file_bytes, 4096);
    }
}
