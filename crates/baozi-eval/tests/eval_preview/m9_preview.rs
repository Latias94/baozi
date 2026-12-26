use baozi_core::{LogicalMesh, Material, PbrMetallicRoughness, Primitive, Scene, TopologyKind};
use baozi_eval::preview::{PreviewConfig, PreviewMode, render_scene_preview};

#[path = "../m9_preview/dimensions.rs"]
mod dimensions;
#[path = "../m9_preview/part_id.rs"]
mod part_id;
#[path = "../m9_preview/ssao.rs"]
mod ssao;

fn cuboid([x0, y0, z0]: [f64; 3], [x1, y1, z1]: [f64; 3]) -> Primitive {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [x0, y0, z0],
            [x1, y0, z0],
            [x1, y1, z0],
            [x0, y1, z0],
            [x0, y0, z1],
            [x1, y0, z1],
            [x1, y1, z1],
            [x0, y1, z1],
        ]
        .into(),
    );
    primitive.indices = Some(vec![
        0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 4, 7, 0, 7, 3, 1, 2, 6, 1, 6, 5, 0, 1, 5, 0, 5, 4,
        3, 7, 6, 3, 6, 2,
    ]);
    primitive
}

fn image(scene: &Scene, config: PreviewConfig) -> baozi_eval::preview::PreviewImage {
    render_scene_preview(scene, &config, None).unwrap().image
}

fn pixel(image: &baozi_eval::preview::PreviewImage, x: u32, y: u32) -> [u8; 4] {
    let start = ((y * image.width + x) * 4) as usize;
    image.rgba[start..start + 4].try_into().unwrap()
}

#[test]
fn existing_modes_keep_their_default_rgba_output() {
    let mut scene = Scene::new();
    let base = cuboid([-0.5, 0.0, -0.5], [0.5, 0.5, 0.5]);
    let mut lid = cuboid([-0.25, 0.5, -0.25], [0.25, 0.75, 0.25]);
    lid.material = Some(scene.add_material(Material::pbr_metallic_roughness(
        PbrMetallicRoughness {
            base_color: [0.25, 0.5, 0.75, 1.0],
            metallic: 0.25,
            roughness: 0.5,
        },
    )));
    scene.add_mesh(LogicalMesh::new(vec![base]));
    scene.add_mesh(LogicalMesh::new(vec![lid]));
    // FNV-1a of the full RGBA output captured before adding the optional passes.
    for (mode, expected) in [
        (PreviewMode::Clay, 6_589_653_532_402_502_698),
        (PreviewMode::Normals, 3_831_859_427_278_882_301),
        (PreviewMode::Wireframe, 10_517_657_800_232_488_218),
        (PreviewMode::Meshlets, 1_118_670_325_606_611_055),
        (PreviewMode::Albedo, 2_213_256_647_766_512_787),
        (PreviewMode::Shaded, 13_071_873_833_544_211_517),
        (PreviewMode::Contact, 4_496_941_666_840_216_629),
    ] {
        let config = PreviewConfig::default().with_mode(mode);
        let image = render_scene_preview(&scene, &config, None).unwrap().image;
        let hash = image
            .rgba
            .iter()
            .fold(0xcbf2_9ce4_8422_2325_u64, |hash, &byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
            });
        assert_eq!(hash, expected, "{mode:?}");
    }
}
