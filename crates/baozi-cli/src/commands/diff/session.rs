use std::error::Error;

use baozi::eval::preview::preflight_visual_comparison;
use baozi::image_codec::encode_rgba8_png;
use baozi::{CancellationToken, Scene};
use serde_json::{Value, json};

use crate::cli::session::SessionDiffArgs;

use super::{Diff, visual, world};

pub(in crate::commands) struct Comparison {
    pub(in crate::commands) scene: Option<Value>,
    pub(in crate::commands) visual: Option<Value>,
    pub(in crate::commands) heatmap: Option<Vec<u8>>,
}

pub(in crate::commands) fn compare_session(
    scenes: [&Scene; 2],
    args: &SessionDiffArgs,
    cancellation: &CancellationToken,
) -> Result<Comparison, Box<dyn Error>> {
    let config = (args.visual || args.visual_only).then(|| {
        visual::comparison_config(
            args.visual_mode,
            args.visual_view,
            args.visual_profile,
            args.visual_size,
            args.visual_out.is_some(),
        )
    });
    let poses = if let Some(seconds) = args.pose.pose_at {
        if let Some(config) = &config {
            preflight_visual_comparison(scenes, config, cancellation)?;
        }
        Some(world::sample_pair(
            scenes,
            seconds,
            args.pose.clip.as_deref(),
            cancellation,
        )?)
    } else {
        None
    };
    let scene = if args.compares_scene() {
        let mut diff = Diff {
            tolerance: f64::from(args.tolerance),
            cancellation,
            differences: Vec::new(),
            omitted: 0,
        };
        diff.compare_scenes(scenes[0], scenes[1])?;
        if let Some(poses) = &poses {
            diff.compare_pose(scenes[0], scenes[1], poses)?;
        }
        Some(
            json!({"equal": diff.differences.is_empty(), "differences": diff.differences, "omitted_differences": diff.omitted}),
        )
    } else {
        None
    };
    let (visual, heatmap) = if let Some(config) = config {
        let mut result = visual::capture(scenes, poses.as_ref(), &config, cancellation)?;
        let heatmap = result
            .heatmap
            .take()
            .map(|image| encode_rgba8_png(image.width, image.height, &image.rgba))
            .transpose()?;
        let report = visual::Report {
            result,
            output_path: args.visual_out.clone(),
        };
        (Some(report.json()), heatmap)
    } else {
        (None, None)
    };
    Ok(Comparison {
        scene,
        visual,
        heatmap,
    })
}
