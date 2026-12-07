use baozi::eval::{
    ScenePose,
    preview::{PreviewError, PreviewMode, PreviewTexture, PreviewTextures},
};
use baozi::image_codec::{
    DecodeLimits, ImageContainerFormat, decode_image_rgba8, inspect_image_data,
};
use baozi::scene::{Image, ImageData};
use baozi::{CancellationToken, Scene};

pub(in crate::commands) fn decode_with_remaining(
    scene: &Scene,
    pose: Option<&ScenePose>,
    mode: PreviewMode,
    remaining: &mut usize,
    cancellation: &CancellationToken,
) -> Result<PreviewTextures, PreviewError> {
    let mut textures = PreviewTextures::default();
    let defaults = DecodeLimits::default();
    for id in PreviewTextures::required_image_ids_for_mode(scene, pose, mode, Some(cancellation))? {
        check_cancelled(cancellation)?;
        let limits = defaults.with_max_pixel_bytes((*remaining).min(defaults.max_pixel_bytes));
        let decoded = scene
            .image(id)
            .and_then(|image| decode(image, limits, cancellation));
        check_cancelled(cancellation)?;
        if let Some((texture, bytes)) = decoded {
            *remaining -= bytes;
            textures.images.insert(id, texture);
        } else {
            textures.unsupported_images.insert(id);
        }
    }
    check_cancelled(cancellation)?;
    Ok(textures)
}

fn decode(
    image: &Image,
    limits: DecodeLimits,
    cancellation: &CancellationToken,
) -> Option<(PreviewTexture, usize)> {
    match &image.data {
        ImageData::Encoded { bytes, .. } if bytes.len() <= limits.max_input_bytes => {
            let metadata = inspect_image_data(&image.data);
            if !matches!(
                metadata.format,
                ImageContainerFormat::Png
                    | ImageContainerFormat::Jpeg
                    | ImageContainerFormat::WebP
                    | ImageContainerFormat::Tga
                    | ImageContainerFormat::Bmp
            ) {
                return None;
            }
            check_size(metadata.width?, metadata.height?, limits)?;
        }
        ImageData::Pixels { width, height, .. } => check_size(*width, *height, limits)?,
        _ => return None,
    }
    let decoded = decode_image_rgba8(image, limits, cancellation).ok()?;
    check_size(decoded.width, decoded.height, limits)?;
    let bytes = decoded.bytes.len();
    let texture =
        PreviewTexture::new(decoded.width, decoded.height, decoded.bytes.into_vec()).ok()?;
    Some((texture, bytes))
}

fn check_size(width: u32, height: u32, limits: DecodeLimits) -> Option<()> {
    let bytes = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    (bytes > 0 && bytes <= limits.max_pixel_bytes && width.max(height) <= limits.max_dimension)
        .then_some(())
}

fn check_cancelled(cancellation: &CancellationToken) -> Result<(), PreviewError> {
    if cancellation.is_cancelled() {
        return Err(PreviewError::Cancelled);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use baozi::eval::SceneEvaluator;
    use baozi::eval::preview::{PreviewConfig, PreviewView};
    use baozi::image_codec::encode_rgba8_png;
    use baozi::scene::{
        AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
        AttributeDomain, LogicalMesh, Material, Node, PbrMetallicRoughness, Primitive,
        TexcoordChannel, TexcoordValues, Texture, TextureBinding, TextureRole, TopologyKind,
    };

    use super::*;
    use crate::commands::render::encode_preview;

    fn textured_triangle(scene: &mut Scene, size: u32, color: [u8; 4]) -> Primitive {
        let image = scene.add_image(png(size, color));
        let texture = scene.add_texture(Texture::new(image));
        let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness::default());
        material
            .bindings
            .push(TextureBinding::new(TextureRole::BaseColor, texture));
        let mut triangle = Primitive::new(
            TopologyKind::Triangles,
            vec![[-1.0_f32, -1.0, 0.0], [1.0, -1.0, 0.0], [0.0, 1.0, 0.0]].into(),
        );
        triangle.material = Some(scene.add_material(material));
        triangle.texcoords.push(TexcoordChannel::new(
            AttributeDomain::Vertex,
            TexcoordValues::Vec2(vec![[0.5; 2]; 3]),
        ));
        triangle
    }

    fn png(size: u32, color: [u8; 4]) -> Image {
        let rgba = color.repeat((size * size) as usize);
        let bytes = encode_rgba8_png(size, size, &rgba).unwrap();
        encoded_png(bytes)
    }

    fn encoded_png(bytes: Vec<u8>) -> Image {
        Image::new(ImageData::Encoded {
            bytes: bytes.into(),
            media_type: Some("image/png".into()),
            uri: None,
        })
    }

    #[test]
    fn unused_encoded_images_do_not_starve_the_visible_png() {
        let mut scene = Scene::new();
        let unused = textured_triangle(&mut scene, 512, [255, 0, 0, 255]);
        let visible = textured_triangle(&mut scene, 1, [0, 255, 0, 255]);
        let visible = scene.add_mesh(LogicalMesh::new(vec![visible]));
        let config = PreviewConfig::single(PreviewView::Front)
            .with_mode(PreviewMode::Albedo)
            .with_width(32)
            .with_height(32)
            .with_show_grid(false)
            .with_show_overlay(false);
        let config = config.with_budget(config.budget.with_max_memory_bytes(512 * 512 * 4));
        let cancellation = CancellationToken::new();
        let check = |scene: &Scene, pose: Option<&ScenePose>| {
            let (bytes, report) = encode_preview(
                scene,
                pose,
                &config,
                &Default::default(),
                None,
                None,
                &cancellation,
            )
            .unwrap();
            assert_eq!(report.coverage.fallback_texture_triangles, 0);
            assert_eq!(report.coverage.textured_triangles, 1);
            let decoded =
                decode_image_rgba8(&encoded_png(bytes), DecodeLimits::default(), &cancellation)
                    .unwrap();
            assert_eq!(
                decoded.bytes.as_chunks::<4>().0[16 * 32 + 16],
                [0, 237, 0, 255]
            );
        };
        check(&scene, None);

        let unused = scene.add_mesh(LogicalMesh::new(vec![unused]));
        let owner = scene.add_root_node(Node::new());
        scene.add_mesh_instance(owner, visible).unwrap();
        check(&scene, None);

        let empty = scene.add_mesh_instance(owner, unused).unwrap();
        scene[empty].instance_transforms = Some(Vec::new());
        let mut hidden = Node::new();
        hidden.visible = false;
        let hidden = scene.add_root_node(hidden);
        let child = scene.add_child_node(hidden, Node::new()).unwrap();
        scene.add_mesh_instance(child, unused).unwrap();
        check(&scene, None);

        scene[hidden].visible = true;
        let clip = scene.add_animation(AnimationClip::new(
            1.0,
            vec![AnimationChannel::new(
                AnimationTarget::Pointer(format!(
                    "/nodes/{}/extensions/KHR_node_visibility/visible",
                    hidden.index(),
                )),
                AnimationInterpolation::Step,
                vec![0.0, 1.0],
                AnimationValues::Bool(vec![true, false]),
            )],
        ));
        let mut pose = ScenePose::default();
        SceneEvaluator::new()
            .evaluate_clip(&scene, clip, 1.0, &mut pose)
            .unwrap();
        check(&scene, Some(&pose));
    }

    #[test]
    fn shaded_needs_all_pbr_images_but_albedo_keeps_its_base_color_budget() {
        let mut scene = Scene::new();
        let auxiliary = [
            TextureRole::MetallicRoughness,
            TextureRole::Normal,
            TextureRole::Emissive,
            TextureRole::Occlusion,
        ]
        .map(|role| {
            let image = scene.add_image(png(1, [255, 0, 0, 255]));
            let texture = scene.add_texture(Texture::new(image));
            (image, TextureBinding::new(role, texture))
        });
        let triangle = textured_triangle(&mut scene, 1, [0, 255, 0, 255]);
        let base_image = scene.images_iter().last().unwrap().0;
        scene[triangle.material.unwrap()]
            .bindings
            .extend(auxiliary.iter().map(|(_, binding)| *binding));
        scene.add_mesh(LogicalMesh::new(vec![triangle]));

        let cancellation = CancellationToken::new();
        let mut remaining = 4;
        let albedo = decode_with_remaining(
            &scene,
            None,
            PreviewMode::Albedo,
            &mut remaining,
            &cancellation,
        )
        .unwrap();
        assert_eq!(remaining, 0);
        assert_eq!(
            albedo.images.keys().copied().collect::<Vec<_>>(),
            [base_image]
        );
        assert!(albedo.unsupported_images.is_empty());

        let mut remaining = 20;
        let shaded = decode_with_remaining(
            &scene,
            None,
            PreviewMode::Shaded,
            &mut remaining,
            &cancellation,
        )
        .unwrap();
        assert_eq!(remaining, 0);
        assert_eq!(shaded.images.len(), 5);
        assert!(
            auxiliary
                .iter()
                .all(|(image, _)| shaded.images.contains_key(image))
        );
        assert!(shaded.unsupported_images.is_empty());
    }
}
