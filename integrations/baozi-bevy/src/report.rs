use baozi::{AssetPath, Severity, SourceLocation};
use bevy::{
    animation::graph::AnimationNodeIndex,
    asset::VisitAssetDependencies,
    prelude::{AnimationClip, Asset, Handle},
    reflect::TypePath,
};

/// An owned diagnostic with a severity, code, message, and optional source location.
pub use baozi::Diagnostic as BaoziDiagnostic;
/// An observed import path and its access outcome, including the byte length when loaded.
pub use baozi::ObservedAsset as BaoziObservedAsset;

/// The diagnostics and animation catalog available at a scene's `#Report` label.
#[derive(Asset, TypePath, Debug, Clone)]
#[non_exhaustive]
pub struct BaoziSceneReport {
    /// Registry ID of the format that imported the scene.
    pub format: String,
    /// Import, conditioning, and Bevy projection diagnostics in emission order.
    /// Retention follows [`baozi::ImportLimits::max_diagnostics`].
    pub diagnostics: Vec<BaoziDiagnostic>,
    /// Distinct paths observed during import, in first-seen order.
    pub observed_assets: Vec<BaoziObservedAsset>,
    /// The scene's animations in the same order as the `#Animation0`, `#Animation1`, … labels.
    #[dependency]
    pub animations: Vec<BaoziAnimationEntry>,
}

impl BaoziSceneReport {
    /// Returns whether the report contains a warning.
    #[must_use]
    pub fn has_warnings(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == Severity::Warning)
    }

    /// Returns the first animation with this exact, case-sensitive name.
    #[must_use]
    pub fn animation_by_name(&self, name: &str) -> Option<&BaoziAnimationEntry> {
        self.animations
            .iter()
            .find(|entry| entry.name.as_deref() == Some(name))
    }

    /// Returns the first animation in clip order, if the scene is animated.
    #[must_use]
    pub fn first_animation(&self) -> Option<&BaoziAnimationEntry> {
        self.animations.first()
    }
}

/// A projected Bevy animation and its playback address in `#AnimationGraph`.
#[derive(Debug, Clone, VisitAssetDependencies)]
#[non_exhaustive]
pub struct BaoziAnimationEntry {
    /// Zero-based animation index after conditioning, as used in the clip label.
    pub index: usize,
    /// Authored display name, when present.
    pub name: Option<String>,
    /// Total clip duration in seconds.
    pub duration_seconds: f32,
    /// The labeled Bevy clip asset.
    #[dependency]
    pub clip: Handle<AnimationClip>,
    /// Node to pass to [`bevy::prelude::AnimationPlayer::play`].
    pub node_index: AnimationNodeIndex,
}

pub(crate) struct ProjectionDiagnostics<'a> {
    diagnostics: Option<&'a mut Vec<BaoziDiagnostic>>,
    location: SourceLocation,
    limit: usize,
}

impl<'a> ProjectionDiagnostics<'a> {
    pub(crate) fn new(
        diagnostics: Option<&'a mut Vec<BaoziDiagnostic>>,
        path: AssetPath,
        limit: usize,
    ) -> Self {
        Self {
            diagnostics,
            location: SourceLocation::new(path),
            limit,
        }
    }

    pub(crate) fn warning(&mut self, code: &'static str, message: std::fmt::Arguments<'_>) {
        if let Some(diagnostics) = &mut self.diagnostics
            && diagnostics.len() < self.limit
        {
            diagnostics.push(
                BaoziDiagnostic::warning(code, message.to_string()).at(self.location.clone()),
            );
        }
    }
}
