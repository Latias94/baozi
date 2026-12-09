use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use crate::{CancellationToken, ImportLimits, ImportMode, ProgressCallback, ProgressEvent};

/// A format-specific setting that a plugin can retrieve by type.
///
/// Implement this trait for the option types your format plugin accepts.
///
/// ```
/// use baozi_import::{ImportOption, ImportOptions};
///
/// struct SceneIndex(usize);
/// impl ImportOption for SceneIndex {}
///
/// let options = ImportOptions::default().with_option(SceneIndex(2));
/// assert_eq!(options.option::<SceneIndex>().map(|index| index.0), Some(2));
/// ```
pub trait ImportOption: Any + Send + Sync + 'static {}

/// Numeric validation preset for Strict glTF imports.
///
/// Set this with [`ImportOptions::with_gltf_strict_preset`] and select [`ImportMode::Strict`].
/// Explicit numeric tolerances in the glTF options take precedence.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum GltfStrictPreset {
    /// Uses the numeric checks of Khronos `glTF-Validator 2.0.0-dev.3.10`.
    #[default]
    KhronosValidator,
    /// Uses Baozi's 0.1.x checks, including encoding-aware rounding tolerances.
    Exact,
}

impl ImportOption for GltfStrictPreset {}

#[derive(Debug, Clone, Default)]
pub(crate) struct FormatOptions(HashMap<TypeId, Arc<dyn Any + Send + Sync>>);

impl FormatOptions {
    pub(crate) fn get<T: ImportOption>(&self) -> Option<&T> {
        self.0.get(&TypeId::of::<T>())?.downcast_ref()
    }

    pub(crate) fn insert<T: ImportOption>(&mut self, option: T) {
        self.0.insert(TypeId::of::<T>(), Arc::new(option));
    }
}

/// Controls which authored image payloads built-in importers load.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ImageLoadPolicy {
    /// Loads embedded images and opens referenced image resources.
    #[default]
    Load,
    /// Loads inline image payloads and preserves image references without opening them.
    ///
    /// A package member referenced by path is treated as a referenced image, not an inline payload.
    /// The reference retains the source namespace. The caller must resolve it to load the image.
    ExternalRefOnly,
    /// Omits image resources and their texture bindings while preserving other scene data.
    Skip,
}

/// Selects authored custom properties to retain in scenes from FBX, OpenUSD, and COLLADA.
///
/// Pass this to [`ImportOptions::with_option`]. The import's [`ImportLimits`] cap the
/// total captured properties and their storage.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum CustomPropertiesOptions {
    /// Skip custom property capture.
    #[default]
    Disabled,
    /// Capture all supported custom properties.
    CaptureAll,
    /// Capture source property names that start with any of these case-sensitive prefixes.
    PrefixAllowlist(Vec<String>),
}

impl ImportOption for CustomPropertiesOptions {}

impl CustomPropertiesOptions {
    /// Returns whether the source name matches the capture policy.
    pub fn captures(&self, name: &str) -> bool {
        match self {
            Self::Disabled => false,
            Self::CaptureAll => true,
            Self::PrefixAllowlist(prefixes) => {
                prefixes.iter().any(|prefix| name.starts_with(prefix))
            }
        }
    }
}

/// Policy, resource limits, and typed settings for an import operation.
///
/// Clones share the cancellation token, progress callback, host pool, and existing typed
/// values. Replacing a setting on a clone leaves the original options intact.
#[derive(Clone, Default)]
#[non_exhaustive]
pub struct ImportOptions {
    mode: ImportMode,
    image_load_policy: ImageLoadPolicy,
    format_id: Option<String>,
    limits: ImportLimits,
    cancellation: CancellationToken,
    progress: Option<Arc<ProgressCallback>>,
    options: FormatOptions,
    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    thread_pool: Option<Arc<rayon::ThreadPool>>,
}

impl fmt::Debug for ImportOptions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ImportOptions")
            .field("mode", &self.mode)
            .field("image_load_policy", &self.image_load_policy)
            .field("format_id", &self.format_id)
            .field("limits", &self.limits)
            .field("cancellation", &self.cancellation)
            .field("has_progress_callback", &self.progress.is_some())
            .field("option_count", &self.options.0.len())
            .finish()
    }
}

impl ImportOptions {
    /// Creates Lenient options with default limits and automatic format probing.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the policy for handling recoverable format problems.
    pub fn mode(&self) -> ImportMode {
        self.mode
    }

    /// Returns the policy for loading authored images.
    pub fn image_load_policy(&self) -> ImageLoadPolicy {
        self.image_load_policy
    }

    /// Returns the explicit format ID, or `None` to select by automatic probing.
    pub fn format_id(&self) -> Option<&str> {
        self.format_id.as_deref()
    }

    /// Returns the configured resource limits.
    pub fn limits(&self) -> &ImportLimits {
        &self.limits
    }

    /// Returns the token used to cancel operations using these options.
    pub fn cancellation(&self) -> &CancellationToken {
        &self.cancellation
    }

    /// Retrieves the setting of type `T`, if configured.
    pub fn option<T: ImportOption>(&self) -> Option<&T> {
        self.options.get()
    }

    /// Returns the configured progress callback, if any.
    pub fn progress(&self) -> Option<&ProgressCallback> {
        self.progress.as_deref()
    }

    /// Clones the shared callback so it can be retained or wrapped by a caller.
    pub fn shared_progress(&self) -> Option<Arc<ProgressCallback>> {
        self.progress.clone()
    }

    /// Borrows the host-owned pool for native parallel decoding, if configured.
    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    pub fn thread_pool(&self) -> Option<&rayon::ThreadPool> {
        self.thread_pool.as_deref()
    }

    /// Shares a host-owned pool with formats that support native parallel decoding.
    ///
    /// No worker pool is created by default. Format plugins can retain serial execution
    /// when there is insufficient independent work. Results, diagnostics, and progress
    /// observers preserve source order.
    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    pub fn with_thread_pool(mut self, pool: Arc<rayon::ThreadPool>) -> Self {
        self.thread_pool = Some(pool);
        self
    }

    /// Sets the policy for handling recoverable format problems.
    pub fn with_mode(mut self, mode: ImportMode) -> Self {
        self.mode = mode;
        self
    }

    /// Sets the policy for loading authored images.
    pub fn with_image_load_policy(mut self, policy: ImageLoadPolicy) -> Self {
        self.image_load_policy = policy;
        self
    }

    /// Selects a registered format by its case-sensitive ID instead of probing.
    ///
    /// Applies to both imports and discovery. The source name still identifies
    /// the asset and is used to resolve relative references.
    pub fn with_format_id(mut self, id: impl Into<String>) -> Self {
        self.format_id = Some(id.into());
        self
    }

    /// Restores automatic probing while retaining the other options.
    pub fn without_format_id(mut self) -> Self {
        self.format_id = None;
        self
    }

    /// Sets the resource limits.
    pub fn with_limits(mut self, limits: ImportLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Sets the token used to cancel operations using these options.
    pub fn with_cancellation(mut self, token: CancellationToken) -> Self {
        self.cancellation = token;
        self
    }

    /// Stores a format setting, replacing any previously configured value of the same type.
    pub fn with_option<T: ImportOption>(mut self, option: T) -> Self {
        self.options.insert(option);
        self
    }

    /// Selects the numeric validation preset for Strict glTF imports.
    /// Explicit numeric tolerances in the glTF options take precedence.
    pub fn with_gltf_strict_preset(self, preset: GltfStrictPreset) -> Self {
        self.with_option(preset)
    }

    /// Sets the callback that observes the operation's progress.
    pub fn with_progress(
        mut self,
        callback: impl Fn(ProgressEvent<'_>) + Send + Sync + 'static,
    ) -> Self {
        self.progress = Some(Arc::new(callback));
        self
    }
}
