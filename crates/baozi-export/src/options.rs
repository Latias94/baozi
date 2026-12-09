use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use crate::{CancellationToken, ExportError, ExportErrorKind};

/// Policy for losses encountered while encoding a scene.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum ExportMode {
    /// Report representation losses and export the supported data.
    #[default]
    Lenient,
    /// Reject representation losses as unsupported features.
    Strict,
}

/// Physics schema used to represent OpenUSD joint mimic couplings.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum UsdPhysicsDialect {
    /// Use core UsdPhysics and report mimic couplings stored only in Baozi attributes.
    #[default]
    Core,
    /// Write single-apply `NewtonMimicAPI` couplings. Newton requires matching joint types.
    Newton,
    /// Write `PhysxMimicJointAPI` couplings for PhysX articulations.
    Physx,
}

impl UsdPhysicsDialect {
    /// Returns the lowercase name used by delivery requests.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Core => "core",
            Self::Newton => "newton",
            Self::Physx => "physx",
        }
    }
}

impl std::str::FromStr for UsdPhysicsDialect {
    type Err = &'static str;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name {
            "core" => Ok(Self::Core),
            "newton" => Ok(Self::Newton),
            "physx" => Ok(Self::Physx),
            _ => Err("expected core, newton, or physx"),
        }
    }
}

/// Marker for an export option. Plugins implement this for their option types.
pub trait ExportOption: Any + Send + Sync + 'static {}

/// Controls how native file exports handle existing sidecars.
///
/// Supply this option with [`ExportOptions::with_option`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum SidecarPolicy {
    /// Reuse byte-identical sidecars and report conflicts for other existing paths.
    #[default]
    ReuseIdentical,
    /// Reuse byte-identical sidecars and atomically replace conflicting regular files.
    Overwrite,
}

impl ExportOption for SidecarPolicy {}

/// A progress update from the export driver or a format plugin.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct ProgressEvent<'a> {
    /// The current stage. The driver emits `validate`, `encode`, `publish`, and `complete`.
    /// Only file and sink exports have a `publish` stage.
    pub stage: &'a str,
    /// Fraction of the stage completed, in `0.0..=1.0`, when known.
    pub fraction: Option<f32>,
    /// The requested name of the primary asset.
    pub name: &'a str,
}

impl<'a> ProgressEvent<'a> {
    /// Creates an export progress event for a stage, optional completion fraction, and asset name.
    pub const fn new(stage: &'a str, fraction: Option<f32>, name: &'a str) -> Self {
        Self {
            stage,
            fraction,
            name,
        }
    }
}

/// A synchronous, thread-safe receiver of export progress updates.
pub type ProgressCallback = dyn Fn(ProgressEvent<'_>) + Send + Sync;

/// Shared export policy and one option per Rust type.
#[derive(Clone)]
#[non_exhaustive]
pub struct ExportOptions {
    mode: ExportMode,
    check_f32_position_precision: bool,
    format_id: Option<String>,
    animation_clip: Option<String>,
    options: HashMap<TypeId, Arc<dyn Any + Send + Sync>>,
    cancellation: CancellationToken,
    progress: Option<Arc<ProgressCallback>>,
    max_diagnostics: usize,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            mode: ExportMode::default(),
            check_f32_position_precision: true,
            format_id: None,
            animation_clip: None,
            options: HashMap::new(),
            cancellation: CancellationToken::new(),
            progress: None,
            max_diagnostics: 1024,
        }
    }
}

impl fmt::Debug for ExportOptions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExportOptions")
            .field("mode", &self.mode)
            .field(
                "check_f32_position_precision",
                &self.check_f32_position_precision,
            )
            .field("format_id", &self.format_id)
            .field("animation_clip", &self.animation_clip)
            .field("option_count", &self.options.len())
            .field("cancelled", &self.cancellation.is_cancelled())
            .field("max_diagnostics", &self.max_diagnostics)
            .finish_non_exhaustive()
    }
}

impl ExportOptions {
    /// Creates Lenient options with a limit of 1024 unique diagnostics.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the configured loss policy.
    pub fn mode(&self) -> ExportMode {
        self.mode
    }

    /// Returns whether supporting exporters diagnose narrowing positions to `f32`.
    pub fn f32_position_precision_check(&self) -> bool {
        self.check_f32_position_precision
    }

    /// Returns the explicit encoder ID, or `None` to select by the output extension.
    pub fn format_id(&self) -> Option<&str> {
        self.format_id.as_deref()
    }

    /// Returns the exact clip name requested for exporters that support clip selection.
    pub fn animation_clip(&self) -> Option<&str> {
        self.animation_clip.as_deref()
    }

    /// Returns the configured option of type `T`, if supplied.
    pub fn option<T: ExportOption>(&self) -> Option<&T> {
        self.options.get(&TypeId::of::<T>())?.downcast_ref()
    }

    /// Returns the cancellation token shared by operations using these options.
    pub fn cancellation(&self) -> &CancellationToken {
        &self.cancellation
    }

    /// Returns the maximum number of unique Lenient diagnostics to retain.
    pub fn max_diagnostics(&self) -> usize {
        self.max_diagnostics
    }

    /// Selects how the encoder handles representation losses.
    pub fn with_mode(mut self, mode: ExportMode) -> Self {
        self.mode = mode;
        self
    }

    /// Sets the single-precision position diagnostic policy for supporting exporters.
    ///
    /// Enabled by default. The setting controls diagnostics while position encoding
    /// still uses the precision required by the output format.
    pub fn with_f32_position_precision_check(mut self, enabled: bool) -> Self {
        self.check_f32_position_precision = enabled;
        self
    }

    /// Selects a registered encoder by ID instead of by the output extension.
    ///
    /// The output name is still passed to the encoder. An encoder may use it to
    /// select an output variant, such as `.glb` versus `.gltf`.
    pub fn with_format_id(mut self, format_id: impl Into<String>) -> Self {
        self.format_id = Some(format_id.into());
        self
    }

    /// Restores encoder selection by output extension while retaining the other options.
    pub fn without_format_id(mut self) -> Self {
        self.format_id = None;
        self
    }

    /// Selects an animation clip by exact name for exporters that support clip selection.
    ///
    /// By default, exporters use their usual clip selection.
    pub fn with_animation_clip(mut self, name: impl Into<String>) -> Self {
        self.animation_clip = Some(name.into());
        self
    }

    /// Sets an option, replacing any existing value of the same type.
    pub fn with_option<T: ExportOption>(mut self, option: T) -> Self {
        self.options.insert(TypeId::of::<T>(), Arc::new(option));
        self
    }

    /// Uses the given cooperative cancellation token.
    pub fn with_cancellation(mut self, token: CancellationToken) -> Self {
        self.cancellation = token;
        self
    }

    /// Installs a callback that receives driver events and optional plugin updates.
    pub fn with_progress(
        mut self,
        callback: impl Fn(ProgressEvent<'_>) + Send + Sync + 'static,
    ) -> Self {
        self.progress = Some(Arc::new(callback));
        self
    }

    /// Sets how many unique Lenient diagnostics to keep. Zero suppresses them all.
    pub fn with_max_diagnostics(mut self, max_diagnostics: usize) -> Self {
        self.max_diagnostics = max_diagnostics;
        self
    }

    pub(crate) fn has_progress(&self) -> bool {
        self.progress.is_some()
    }

    pub(crate) fn report_progress(&self, name: &str, stage: &str, fraction: Option<f32>) {
        if let Some(progress) = &self.progress {
            progress(ProgressEvent {
                stage,
                fraction,
                name,
            });
        }
    }
}

pub(crate) fn check_cancelled(token: &CancellationToken) -> Result<(), ExportError> {
    if token.is_cancelled() {
        Err(ExportErrorKind::Cancelled.into())
    } else {
        Ok(())
    }
}
