use std::error::Error;
use std::path::PathBuf;

use baozi::eval::ScenePose;
use baozi::eval::preview::{
    PreviewLayout, PreviewMode, PreviewTextures, PreviewView, VisualDiffConfig, VisualDiffMode,
    VisualDiffOutput, VisualDiffProfile, compare_pose_visuals_with_textures,
    compare_scene_visuals_with_textures, visual_comparison_texture_budget,
};
use baozi::image_codec::encode_rgba8_png;
use baozi::{CancellationToken, Scene};

use crate::cli::{DiffArgs, VisualModeArg, VisualProfileArg, VisualViewArg};
use crate::commands::recipe_input::SceneInput;
use crate::commands::render::textures::decode_with_remaining;

use super::publish::Destination;
use super::world::SampledPose;

mod report;

pub(super) struct Report {
    pub(super) result: VisualDiffOutput,
    pub(super) output_path: Option<PathBuf>,
}

pub(super) fn config(args: &DiffArgs) -> VisualDiffConfig {
    comparison_config(
        args.visual_mode,
        args.visual_view,
        args.visual_profile,
        args.visual_size,
        args.visual_out.is_some(),
    )
}

pub(super) fn comparison_config(
    mode: Option<VisualModeArg>,
    view: Option<VisualViewArg>,
    profile: Option<VisualProfileArg>,
    size: Option<u32>,
    heatmap: bool,
) -> VisualDiffConfig {
    let mut config = VisualDiffConfig::default();
    config.mode = match mode.unwrap_or_default() {
        VisualModeArg::Albedo => VisualDiffMode::Albedo,
        VisualModeArg::Clay => VisualDiffMode::Clay,
        VisualModeArg::Normals => VisualDiffMode::Normals,
    };
    config.layout = match view.unwrap_or_default() {
        VisualViewArg::Quad => PreviewLayout::Quad,
        VisualViewArg::Front => PreviewLayout::Single(PreviewView::Front),
        VisualViewArg::Back => PreviewLayout::Single(PreviewView::Back),
        VisualViewArg::Left => PreviewLayout::Single(PreviewView::Left),
        VisualViewArg::Right => PreviewLayout::Single(PreviewView::Right),
        VisualViewArg::Top => PreviewLayout::Single(PreviewView::Top),
        VisualViewArg::Bottom => PreviewLayout::Single(PreviewView::Bottom),
        VisualViewArg::Iso => PreviewLayout::Single(PreviewView::Iso),
    };
    config.profile = match profile.unwrap_or_default() {
        VisualProfileArg::Strict => VisualDiffProfile::Strict,
        VisualProfileArg::Lossy => VisualDiffProfile::Lossy,
    };
    if let Some(size) = size {
        config.width = size;
        config.height = size;
    }
    config.heatmap = heatmap;
    config
}

pub(super) fn run(
    args: &DiffArgs,
    [left, right]: [&SceneInput; 2],
    poses: Option<&[SampledPose; 2]>,
    config: &VisualDiffConfig,
    cancellation: &CancellationToken,
) -> Result<Report, Box<dyn Error>> {
    let destination = args
        .visual_out
        .as_deref()
        .map(|path| {
            Destination::new(
                path,
                left.inputs.iter().chain(&right.inputs).cloned().collect(),
                args.overwrite,
            )
            .map_err(|error| format!("prepare heatmap {}: {error}", path.display()))
        })
        .transpose()?;
    let mut result = capture([&left.scene, &right.scene], poses, config, cancellation)?;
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

pub(super) fn capture(
    [left, right]: [&Scene; 2],
    poses: Option<&[SampledPose; 2]>,
    config: &VisualDiffConfig,
    cancellation: &CancellationToken,
) -> Result<VisualDiffOutput, Box<dyn Error>> {
    let left_pose = poses.map(|sample| &sample[0].pose);
    let right_pose = poses.map(|sample| &sample[1].pose);
    let [left_textures, right_textures] =
        decode_textures((left, left_pose), (right, right_pose), config, cancellation)?;
    match left_pose.zip(right_pose) {
        Some((left_pose, right_pose)) => compare_pose_visuals_with_textures(
            (left, left_pose),
            (right, right_pose),
            config,
            &left_textures,
            &right_textures,
            cancellation,
        ),
        None => compare_scene_visuals_with_textures(
            left,
            right,
            config,
            &left_textures,
            &right_textures,
            cancellation,
        ),
    }
    .map_err(|error| format!("compare visual surfaces: {error}").into())
}

fn decode_textures(
    left: (&Scene, Option<&ScenePose>),
    right: (&Scene, Option<&ScenePose>),
    config: &VisualDiffConfig,
    cancellation: &CancellationToken,
) -> Result<[PreviewTextures; 2], Box<dyn Error>> {
    if config.mode != VisualDiffMode::Albedo {
        return Ok(std::array::from_fn(|_| PreviewTextures::default()));
    }
    let mut remaining = visual_comparison_texture_budget(left, right, config, cancellation)
        .map_err(|error| format!("prepare visual comparison: {error}"))?;
    // Use only images admitted by the root-confined imports and share the remaining budget.
    Ok([
        decode_with_remaining(
            left.0,
            left.1,
            PreviewMode::Albedo,
            &mut remaining,
            cancellation,
        )?,
        decode_with_remaining(
            right.0,
            right.1,
            PreviewMode::Albedo,
            &mut remaining,
            cancellation,
        )?,
    ])
}

#[cfg(test)]
mod tests {
    use baozi::scene::{
        Image, ImageData, LogicalMesh, Material, Node, PbrMetallicRoughness, Primitive, Texture,
        TextureBinding, TextureRole, TopologyKind,
    };

    use super::*;

    #[test]
    fn both_decoders_share_memory_left_after_pose_and_heatmap_admission() {
        let mut scene = Scene::new();
        let rgba = [0, 0, 255, 255].repeat(64 * 64);
        let image = scene.add_image(Image::new(ImageData::Encoded {
            bytes: encode_rgba8_png(64, 64, &rgba).unwrap().into(),
            uri: None,
            media_type: Some("image/png".into()),
        }));
        let texture = scene.add_texture(Texture::new(image));
        let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness::default());
        material
            .bindings
            .push(TextureBinding::new(TextureRole::BaseColor, texture));
        let mut triangle = Primitive::new(
            TopologyKind::Triangles,
            vec![[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
        );
        triangle.material = Some(scene.add_material(material));
        let mesh = scene.add_mesh(LogicalMesh::new(vec![triangle]));
        let owner = scene.add_root_node(Node::new());
        scene.add_mesh_instance(owner, mesh).unwrap();
        let pose = ScenePose::from_rest(&scene).unwrap();
        let input = (&scene, Some(&pose));
        let cancellation = CancellationToken::new();
        let mut config = VisualDiffConfig::default();
        config.width = 32;
        config.height = 32;
        config.heatmap = true;
        let remaining =
            visual_comparison_texture_budget(input, input, &config, &cancellation).unwrap();
        let mut without_heatmap = config;
        without_heatmap.heatmap = false;
        let without_heatmap =
            visual_comparison_texture_budget(input, input, &without_heatmap, &cancellation)
                .unwrap();
        assert_eq!(without_heatmap - remaining, 3 * 32 * 32 * 4);
        let reserved = config.budget.max_memory_bytes - remaining;
        config.budget = config.budget.with_max_memory_bytes(reserved + rgba.len());
        assert!(config.budget.max_memory_bytes >= 2 * rgba.len());
        let [left, right] = decode_textures(input, input, &config, &cancellation).unwrap();
        let expected = baozi::eval::preview::PreviewTexture::new(64, 64, rgba).unwrap();
        assert_eq!(left.images[&image], expected);
        assert!(right.images.is_empty());
        assert!(right.unsupported_images.contains(&image));
    }
}
