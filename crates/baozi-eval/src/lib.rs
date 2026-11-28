#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Evaluates authored Baozi scenes and packs mesh streams for runtime use.

mod animation;
#[cfg(feature = "vrm")]
mod constraints;
mod deform;
mod error;
pub mod pack;
mod pose;
mod spatial;

pub use deform::EvaluatedPrimitive;
pub use error::EvalError;
pub use pose::{SceneEvaluator, ScenePose};
pub use spatial::{WorldCameraFrame, WorldLightFrame, world_camera_frame, world_light_frame};
