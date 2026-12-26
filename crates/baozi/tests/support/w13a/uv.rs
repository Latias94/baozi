use baozi::eval::preview::{
    PreviewImage, PreviewLayout, PreviewTexture, PreviewTextures, PreviewView, VisualDiffConfig,
    VisualDiffMode, compare_scene_visuals_with_textures,
};
use baozi::image_codec::{DecodeLimits, decode_image_rgba8};
use baozi::scene::{TexcoordValues, TextureRole};
use baozi::{CancellationToken, Exporter, ImportMode, Importer, Scene};
use serde_json::json;

use super::fixtures::{compile, labeled_cube};

fn restored(scene: &Scene, name: &str) -> Scene {
    let (bytes, _) = Exporter::default().export_to_bytes(name, scene).unwrap();
    Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes(name, &bytes)
        .unwrap()
        .scene
}

fn decoded(scene: &Scene, cancel: &CancellationToken) -> PreviewTextures {
    let mut textures = PreviewTextures::default();
    for (id, image) in scene.images_iter() {
        let data = decode_image_rgba8(image, DecodeLimits::default(), cancel).unwrap();
        textures.images.insert(
            id,
            PreviewTexture::new(data.width, data.height, data.bytes.to_vec()).unwrap(),
        );
    }
    assert_eq!(textures.images.len(), 1, "expected the baked F7 texture");
    textures
}

fn albedo_comparison(left: &Scene, right: &Scene) -> PreviewImage {
    let mut config = VisualDiffConfig::default();
    config.mode = VisualDiffMode::Albedo;
    config.layout = PreviewLayout::Single(PreviewView::Top);
    config.width = 256;
    config.height = 256;
    config.heatmap = true;
    let cancel = CancellationToken::new();
    let report = compare_scene_visuals_with_textures(
        left,
        right,
        &config,
        &decoded(left, &cancel),
        &decoded(right, &cancel),
        &cancel,
    )
    .unwrap();
    assert_eq!(
        report.panels[0].left_frustum,
        report.panels[0].right_frustum
    );
    assert_eq!(report.left_coverage.uncomparable_appearance_faces, 0);
    assert_eq!(report.right_coverage.uncomparable_appearance_faces, 0);
    report.heatmap.unwrap()
}

fn f7_pixels_and_mse(image: &PreviewImage) -> ([usize; 2], f64) {
    let width = image.width as usize / 3;
    let ink = |pixel: &[u8; 4]| pixel[0] > 190 && pixel[1] < 200 && pixel[2] < 48;
    let mut count = [0; 2];
    let mut squared_error = 0.0;
    for row in image.rgba.as_chunks::<4>().0.chunks_exact(3 * width) {
        for (left, right) in row[..width].iter().zip(&row[width..2 * width]) {
            count[0] += usize::from(ink(left));
            count[1] += usize::from(ink(right));
            for (&left, &right) in left.iter().zip(right) {
                squared_error += (f64::from(left.abs_diff(right)) / 255.0).powi(2);
            }
        }
    }
    (
        count,
        squared_error / (4 * width * image.height as usize) as f64,
    )
}

#[test]
fn f7_mesh_card_matches_between_reimported_glb_and_usdz_albedo() {
    let mut document = labeled_cube();
    document["roots"] = json!([{"source": "label", "material": "housing"}]);
    let source = compile(&document).unwrap().scene;
    let glb = restored(&source, "label.glb");
    let usdz = restored(&source, "label.usdz");

    let image = albedo_comparison(&glb, &usdz);
    let (ink, mse) = f7_pixels_and_mse(&image);
    assert!(
        ink.into_iter().all(|pixels| pixels > 200),
        "missing F7 ink: {ink:?}"
    );
    assert!(mse < 1e-6, "GLB to USDZ albedo MSE {mse:e}");

    let (_, source_mse) = f7_pixels_and_mse(&albedo_comparison(&source, &glb));
    assert!(source_mse < 1e-6, "source to GLB albedo MSE {source_mse:e}");

    let mut mirrored = glb;
    let mut flipped = 0;
    for primitive in mirrored
        .meshes
        .iter_mut()
        .flat_map(|mesh| &mut mesh.primitives)
    {
        if primitive.material.is_some_and(|material| {
            mirrored.materials[material.index()]
                .binding(TextureRole::BaseColor)
                .is_some()
        }) {
            let TexcoordValues::Vec2(uv) = &mut primitive.texcoords[0].values else {
                panic!("F7 card must have two-dimensional UVs");
            };
            for point in uv {
                point[1] = 1.0 - point[1];
            }
            flipped += 1;
        }
    }
    assert!(flipped > 0);
    let (_, mirrored_mse) = f7_pixels_and_mse(&albedo_comparison(&mirrored, &usdz));
    assert!(
        mirrored_mse > 1e-3,
        "V-flip negative control MSE {mirrored_mse:e}"
    );
}
