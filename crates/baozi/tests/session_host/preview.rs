use std::io::Write;

use baozi::eval::preview::{
    PreviewConfig, PreviewImage, PreviewMode, PreviewView, render_pose_preview_with_textures,
};
use baozi::eval::{ContactMatingExemption, SceneEvaluator, ScenePose};
use baozi::image_codec::{encode_rgba8_png, inspect_image_data};
use baozi::scene::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    AttributeDomain, Image, ImageData, ImageId, LogicalMesh, Node, PbrMetallicRoughness,
    TexcoordChannel, TexcoordValues, Texture, TextureBinding, TextureRole,
};
use baozi::session::{
    BaoziSessionHost, DeliverySpec, HostDiagnostics, HostPreviewTextures, MemoryStore, Session,
    SessionBudget, SessionControl, SessionError, SessionHost,
};
use baozi::{Scene, SceneSpace};

use super::triangle;

fn png(bytes: Vec<u8>) -> Image {
    Image::new(ImageData::Encoded {
        bytes: bytes.into(),
        media_type: Some("image/png".into()),
        uri: None,
    })
}

fn textured_triangle(scene: &mut Scene, node: baozi::scene::NodeId, image: Image) -> ImageId {
    let id = scene.add_image(image);
    let texture = scene.add_texture(Texture::new(id));
    let mut material =
        baozi::scene::Material::pbr_metallic_roughness(PbrMetallicRoughness::default());
    material
        .bindings
        .push(TextureBinding::new(TextureRole::BaseColor, texture));
    let mut primitive = triangle();
    primitive.positions = vec![[-1.0_f32, -1.0, 0.0], [1.0, -1.0, 0.0], [0.0, 1.0, 0.0]].into();
    primitive.material = Some(scene.add_material(material));
    primitive.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(vec![[0.5; 2]; 3]),
    ));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    scene.add_mesh_instance(node, mesh).unwrap();
    id
}

#[test]
fn preview_uses_visibility_sampled_from_khr_node_visibility() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let red_owner = scene.add_root_node(Node::new());
    let mut hidden = Node::new();
    hidden.visible = false;
    let green_owner = scene.add_root_node(hidden);
    let red = textured_triangle(
        &mut scene,
        red_owner,
        png(encode_rgba8_png(2, 2, &[255, 0, 0, 255].repeat(4)).unwrap()),
    );
    let green = textured_triangle(
        &mut scene,
        green_owner,
        png(encode_rgba8_png(1, 1, &[0, 255, 0, 255]).unwrap()),
    );
    let clip = scene.add_animation(AnimationClip::new(
        1.0,
        [(red_owner, [true, false]), (green_owner, [false, true])]
            .into_iter()
            .map(|(node, visibility)| {
                AnimationChannel::new(
                    AnimationTarget::Pointer(format!(
                        "/nodes/{}/extensions/KHR_node_visibility/visible",
                        node.index(),
                    )),
                    AnimationInterpolation::Step,
                    vec![0.0, 1.0],
                    AnimationValues::Bool(visibility.to_vec()),
                )
            })
            .collect(),
    ));
    let control = SessionControl::default();
    let rest = BaoziSessionHost
        .preview_textures(&scene, None, PreviewMode::Albedo, 4, &control)
        .unwrap();
    assert!(rest.budget_exceeded);
    assert!(rest.textures.unsupported_images.contains(&red));
    assert!(rest.textures.images.is_empty());

    let mut pose = ScenePose::default();
    SceneEvaluator::new()
        .evaluate_clip(&scene, clip, 1.0, &mut pose)
        .unwrap();
    let sampled = BaoziSessionHost
        .preview_textures(&scene, Some(&pose), PreviewMode::Albedo, 4, &control)
        .unwrap();
    assert_eq!(sampled.decoded_bytes, 4);
    assert!(!sampled.budget_exceeded);
    assert!(sampled.textures.images.contains_key(&green));
    assert!(sampled.textures.unsupported_images.is_empty());

    let config = PreviewConfig::single(PreviewView::Front)
        .with_mode(PreviewMode::Albedo)
        .with_width(32)
        .with_height(32)
        .with_show_grid(false)
        .with_show_overlay(false);
    let output =
        render_pose_preview_with_textures(&scene, &pose, &config, &sampled.textures, None).unwrap();
    assert_eq!(output.report.coverage.textured_triangles, 1);
    assert_eq!(output.report.coverage.fallback_texture_triangles, 0);
    assert_eq!(
        output.image.rgba.as_chunks::<4>().0[16 * 32 + 16],
        [0, 237, 0, 255]
    );
}

fn large_rgba16_png() -> Image {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 4096, 4096);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Sixteen);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().unwrap();
    let mut stream = writer.stream_writer().unwrap();
    let row = vec![255; 4096 * 8];
    for _ in 0..4096 {
        stream.write_all(&row).unwrap();
    }
    stream.finish().unwrap();
    writer.finish().unwrap();
    png(bytes)
}

#[test]
fn strict_preview_rejects_excess_png_decode_working_memory() {
    // Supply the fixture as a prepared scene and use the real texture and PNG hooks.
    struct PreviewHost(Scene);

    impl SessionHost for PreviewHost {
        fn condition_scene(
            &self,
            scene: &mut Scene,
            delivery: &DeliverySpec,
            relations: &mut Vec<ContactMatingExemption>,
            control: &SessionControl,
        ) -> Result<HostDiagnostics, SessionError> {
            *scene = self.0.clone();
            BaoziSessionHost.condition_scene(scene, delivery, relations, control)
        }

        fn preview_textures(
            &self,
            scene: &Scene,
            pose: Option<&ScenePose>,
            mode: PreviewMode,
            max_bytes: usize,
            control: &SessionControl,
        ) -> Result<HostPreviewTextures, SessionError> {
            BaoziSessionHost.preview_textures(scene, pose, mode, max_bytes, control)
        }

        fn encode_png(&self, image: &PreviewImage) -> Result<Vec<u8>, SessionError> {
            BaoziSessionHost.encode_png(image)
        }
    }

    let image = large_rgba16_png();
    let budget = SessionBudget::default().max_preview_texture_bytes;
    assert_eq!(
        inspect_image_data(&image.data).decoded_rgba_bytes_estimate,
        Some(budget as u64)
    );
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let node = scene.add_root_node(Node::new());
    let id = textured_triangle(&mut scene, node, image);
    let control = SessionControl::default();
    let result = BaoziSessionHost
        .preview_textures(&scene, None, PreviewMode::Albedo, budget, &control)
        .unwrap();
    assert!(result.budget_exceeded);
    assert_eq!(result.decoded_bytes, 0);
    assert!(result.textures.unsupported_images.contains(&id));

    let receipt = Session::new(MemoryStore::new())
        .with_host(PreviewHost(scene))
        .execute_json(
            r#"{
                "tool":"edit","request_id":"preview","expected_head":"force_latest",
                "ops":[{"op":"replace_recipe","recipe":{"schema_version":1}}],
                "verify":{"strict":true},
                "outputs":{"renders":[{"filename":"preview.png","mode":"albedo","view":"front","size":32}]}
            }"#,
            &control,
        )
        .unwrap();
    assert!(!receipt.committed);
    assert!(receipt.artifacts.is_empty());
    assert!(
        receipt
            .gate_failures
            .iter()
            .any(|failure| failure.code == "preview.texture_budget_exhausted")
    );
}
