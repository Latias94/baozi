use std::error::Error;
use std::path::PathBuf;

use baozi::eval::preview::{
    PreviewLayout, PreviewTextures, PreviewView, VisualDiffConfig, VisualDiffMode,
    VisualDiffOutput, VisualDiffProfile, compare_pose_visuals_with_textures,
    compare_scene_visuals_with_textures,
};
use baozi::image_codec::encode_rgba8_png;
use baozi::{CancellationToken, ImportReport};

use crate::cli::{DiffArgs, VisualModeArg, VisualProfileArg, VisualViewArg};
use crate::commands::render::textures::decode_with_remaining;

use super::publish::Destination;
use super::world::SampledPose;

mod report;

pub(super) struct Report {
    pub(super) result: VisualDiffOutput,
    output_path: Option<PathBuf>,
}

pub(super) fn run(
    args: &DiffArgs,
    [left, right]: [&ImportReport; 2],
    poses: Option<&[SampledPose; 2]>,
    cancellation: &CancellationToken,
) -> Result<Report, Box<dyn Error>> {
    let destination = args
        .visual_out
        .as_deref()
        .map(|path| {
            Destination::new(
                path,
                [(&args.left, left), (&args.right, right)],
                args.overwrite,
            )
            .map_err(|error| format!("prepare heatmap {}: {error}", path.display()))
        })
        .transpose()?;
    let mut config = VisualDiffConfig::default();
    config.mode = match args.visual_mode.unwrap_or_default() {
        VisualModeArg::Albedo => VisualDiffMode::Albedo,
        VisualModeArg::Clay => VisualDiffMode::Clay,
        VisualModeArg::Normals => VisualDiffMode::Normals,
    };
    config.layout = match args.visual_view.unwrap_or_default() {
        VisualViewArg::Quad => PreviewLayout::Quad,
        VisualViewArg::Front => PreviewLayout::Single(PreviewView::Front),
        VisualViewArg::Back => PreviewLayout::Single(PreviewView::Back),
        VisualViewArg::Left => PreviewLayout::Single(PreviewView::Left),
        VisualViewArg::Right => PreviewLayout::Single(PreviewView::Right),
        VisualViewArg::Top => PreviewLayout::Single(PreviewView::Top),
        VisualViewArg::Bottom => PreviewLayout::Single(PreviewView::Bottom),
        VisualViewArg::Iso => PreviewLayout::Single(PreviewView::Iso),
    };
    config.profile = match args.visual_profile.unwrap_or_default() {
        VisualProfileArg::Strict => VisualDiffProfile::Strict,
        VisualProfileArg::Lossy => VisualDiffProfile::Lossy,
    };
    if let Some(size) = args.visual_size {
        config.width = size;
        config.height = size;
    }
    config.heatmap = destination.is_some();
    let [left_textures, right_textures] = if config.mode == VisualDiffMode::Albedo {
        // Use only the data admitted by the root-confined imports. Never reopen an image URI.
        let mut remaining = config.budget.max_memory_bytes;
        [
            decode_with_remaining(
                &left.scene,
                poses.map(|p| &p[0].pose),
                &mut remaining,
                cancellation,
            )?,
            decode_with_remaining(
                &right.scene,
                poses.map(|p| &p[1].pose),
                &mut remaining,
                cancellation,
            )?,
        ]
    } else {
        std::array::from_fn(|_| PreviewTextures::default())
    };
    let mut result = match poses {
        Some([left_pose, right_pose]) => compare_pose_visuals_with_textures(
            (&left.scene, &left_pose.pose),
            (&right.scene, &right_pose.pose),
            &config,
            &left_textures,
            &right_textures,
            cancellation,
        ),
        None => compare_scene_visuals_with_textures(
            &left.scene,
            &right.scene,
            &config,
            &left_textures,
            &right_textures,
            cancellation,
        ),
    }
    .map_err(|error| format!("compare visual surfaces: {error}"))?;
    drop((left_textures, right_textures));
    let output_path = if let Some(destination) = destination {
        let image = result
            .heatmap
            .take()
            .expect("visual comparison requested a heatmap");
        let bytes = encode_rgba8_png(image.width, image.height, &image.rgba)?;
        Some(
            destination
                .publish(&bytes, cancellation)
                .map_err(|error| format!("publish visual heatmap: {error}"))?,
        )
    } else {
        None
    };
    Ok(Report {
        result,
        output_path,
    })
}
