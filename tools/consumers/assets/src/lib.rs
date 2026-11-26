#![forbid(unsafe_code)]
//! Real-asset loading and scene evaluation for the headless renderer and benchmarks.

pub mod comparison;
mod evaluation;

pub use evaluation::{EvaluatedDraw, EvaluatedScene, evaluate};

use std::path::Path;

use baozi::postprocess::{GenerateNormals, NormalMode, Pipeline, PostProcessFlags};
use baozi::scene::{Scene, SceneSpace};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub fn load_for_render(path: impl AsRef<Path>) -> Result<Scene> {
    let mut scene = baozi::load_file(path)?.scene;
    prepare_for_render(&mut scene)?;
    Ok(scene)
}

pub fn prepare_for_render(scene: &mut Scene) -> Result<()> {
    let flags = PostProcessFlags::TRIANGULATE
        | PostProcessFlags::REMOVE_DEGENERATES
        | PostProcessFlags::GENERATE_NORMALS
        | PostProcessFlags::GENERATE_TANGENTS
        | PostProcessFlags::UNIFY_AND_JOIN_VERTICES
        | PostProcessFlags::LIMIT_BONE_WEIGHTS
        | PostProcessFlags::SPLIT_LARGE_MESHES
        | PostProcessFlags::GENERATE_BOUNDS;
    // Known source frames are converted before generating UV-dependent tangent spaces.
    let target = SceneSpace::WGPU;
    Pipeline::from_flags(flags)
        .with_target_space(target)
        .run(scene)?;
    Ok(())
}

/// Prepares only the normal treatment requested by the asset profiler.
pub fn prepare_for_profile(
    scene: &mut Scene,
    normal_intent: &str,
    assume_standard: bool,
) -> Result<()> {
    if assume_standard && scene.space.handedness.is_none() {
        scene.space = SceneSpace {
            uv_origin: scene.space.uv_origin,
            ..SceneSpace::GLTF
        };
    }
    match normal_intent {
        "render" => prepare_for_render(scene),
        "preserve" | "source-format" | "flat" | "smooth" => {
            let mut pipeline = Pipeline::from_flags(PostProcessFlags::TRIANGULATE);
            if matches!(normal_intent, "flat" | "smooth") {
                let mode = if normal_intent == "flat" {
                    NormalMode::Flat
                } else {
                    NormalMode::Smooth {
                        max_angle_radians: 80f32.to_radians(),
                    }
                };
                pipeline = pipeline.with(GenerateNormals {
                    mode,
                    overwrite: true,
                });
            }
            pipeline
                .with(baozi::postprocess::GenerateBounds)
                .run(scene)?;
            Ok(())
        }
        _ => Err("unknown normal intent".into()),
    }
}
