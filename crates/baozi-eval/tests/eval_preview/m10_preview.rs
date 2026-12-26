use baozi_core::{
    AuthoredTransform, LogicalMesh, Material, Node, NodeId, PbrMetallicRoughness, Primitive, Quat,
    Scene, TopologyKind, Vec3,
};
use baozi_eval::preview::{
    PreviewConfig, PreviewImage, PreviewInspection, PreviewMode, PreviewOutput, PreviewTextures,
    PreviewView, render_scene_preview, render_scene_preview_with_inspection,
};

#[path = "../m10_preview/camera_lighting.rs"]
mod camera_lighting;
#[path = "../m10_preview/clipping.rs"]
mod clipping;
#[path = "../m10_preview/contact.rs"]
mod contact;
#[path = "../m10_preview/depth.rs"]
mod depth;
#[path = "../m10_preview/focus.rs"]
mod focus;
#[path = "../m10_preview/ghost_blending.rs"]
mod ghost_blending;
#[path = "../m10_preview/mimic.rs"]
mod mimic;

fn bare(view: PreviewView) -> PreviewConfig {
    PreviewConfig::single(view)
        .with_width(160)
        .with_height(128)
        .with_show_grid(false)
        .with_show_overlay(false)
}

fn inspect(scene: &Scene, config: PreviewConfig, options: &PreviewInspection) -> PreviewOutput {
    render_scene_preview_with_inspection(scene, &config, &PreviewTextures::default(), options, None)
        .unwrap()
}

fn pixel(image: &PreviewImage, x: u32, y: u32) -> [u8; 4] {
    let start = ((y * image.width + x) * 4) as usize;
    image.rgba[start..start + 4].try_into().unwrap()
}

fn translation(x: f32, y: f32, z: f32) -> AuthoredTransform {
    AuthoredTransform::Trs {
        translation: Vec3::new(x, y, z),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    }
}

fn part(scene: &mut Scene, mut node: Node, parent: Option<NodeId>, primitive: Primitive) -> NodeId {
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let node = if let Some(parent) = parent {
        scene.add_child_node(parent, node).unwrap()
    } else {
        node.parent = None;
        scene.add_root_node(node)
    };
    scene.add_mesh_instance(node, mesh).unwrap();
    node
}

fn named(name: &str) -> Node {
    let mut node = Node::new();
    node.name = Some(name.into());
    node
}

fn quad([left, bottom]: [f64; 2], [right, top]: [f64; 2], z: f64) -> Primitive {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [left, bottom, z],
            [right, bottom, z],
            [right, top, z],
            [left, top, z],
        ]
        .into(),
    );
    primitive.indices = Some(vec![0, 1, 2, 0, 2, 3]);
    primitive
}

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

#[test]
fn existing_modes_keep_their_default_rgba_output() {
    fn copy_eq<T: Copy + Eq>() {}
    copy_eq::<PreviewConfig>();
    copy_eq::<PreviewView>();
    assert!(!PreviewConfig::default().studio_ibl);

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
    // FNV-1a of the entire default RGBA output from the renderer before Wave 1B.
    for (mode, expected) in [
        (PreviewMode::Clay, 6_589_653_532_402_502_698),
        (PreviewMode::Normals, 3_831_859_427_278_882_301),
        (PreviewMode::Wireframe, 10_517_657_800_232_488_218),
        (PreviewMode::Meshlets, 1_118_670_325_606_611_055),
        (PreviewMode::Albedo, 2_213_256_647_766_512_787),
        (PreviewMode::Shaded, 13_071_873_833_544_211_517),
        (PreviewMode::Contact, 4_496_941_666_840_216_629),
        (PreviewMode::PartId, 69_367_016_433_431_371),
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
