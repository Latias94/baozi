#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Evaluates authored Baozi scenes and packs mesh streams for runtime use.

#[cfg(feature = "derive")]
extern crate self as baozi_eval;

mod animation;
pub mod audit;
mod bake;
#[cfg(feature = "vrm")]
mod constraints;
mod deform;
mod error;
pub mod meshlets;
mod occurrence;
pub mod pack;
mod pose;
mod pose_memory;
pub mod preview;
pub mod quality;
mod selector;
mod spatial;
#[cfg(feature = "vrm")]
mod spring_bone;
mod winding;

pub use audit::{
    ColliderProxySealsCavity, ContactAnalysis, ContactAuditConfig, ContactAuditReport, ContactBody,
    ContactClassification, ContactDiagnostics, ContactMatingExemption, ContactPairReport,
    ContactStatusCounts, ContactTriangleRef, ContactUnknownReason, KinematicSweepCollision,
    KinematicSweepConfig, KinematicSweepReport, SweepCoverage, analyze_kinematic_sweep,
    analyze_pose_contacts, analyze_scene_contacts, evaluate_joint_pose,
};
pub use bake::{BakeErrorDetail, BakeOptions, bake_frame};
pub use baozi_core::{AnimationPointerValue, GltfAnimationPointer};
#[cfg(feature = "derive")]
pub use baozi_eval_derive::VertexLayout;
pub use deform::{EvaluatedPrimitive, WidePose};
pub use error::EvalError;
pub use occurrence::{VisibleMeshSource, visible_mesh_placements, visible_occurrence_labels};
pub use pose::{SceneEvaluator, ScenePose};
pub use preview::render_contact_preview_with_analysis_and_inspection;
pub use selector::{ClipSelector, PoseRequest, evaluate_pose_request, resolve_clip};
pub use spatial::{WorldCameraFrame, WorldLightFrame, world_camera_frame, world_light_frame};
#[cfg(feature = "vrm")]
pub use spring_bone::VrmSpringBoneSolver;

#[cfg(all(doctest, feature = "derive"))]
#[doc = include_str!("../tests/vertex_layout_derive_ui.md")]
mod vertex_layout_derive_ui {}

fn check_cancelled(token: Option<&baozi_core::CancellationToken>) -> Result<(), EvalError> {
    if token.is_some_and(baozi_core::CancellationToken::is_cancelled) {
        return Err(EvalError::Cancelled);
    }
    Ok(())
}

fn checkpoint(
    token: Option<&baozi_core::CancellationToken>,
    index: usize,
) -> Result<(), EvalError> {
    if index & 1023 == 1023 {
        check_cancelled(token)?;
    }
    Ok(())
}
