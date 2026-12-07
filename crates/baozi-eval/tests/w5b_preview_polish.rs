#![forbid(unsafe_code)]

use baozi_core::{
    CollisionRole, LogicalMesh, Node, NodeId, Primitive, RigidBodyKind, RigidBodyPhysics, Scene,
    SceneSpace, TopologyKind,
};
use baozi_eval::audit::ContactAuditConfig;
use baozi_eval::preview::{
    PreviewConfig, PreviewImage, PreviewInspection, PreviewMode, PreviewView,
    render_configured_contact_preview, render_scene_preview,
};

fn named(name: &str) -> Node {
    let mut node = Node::new();
    node.name = Some(name.into());
    node
}

fn add_box(
    scene: &mut Scene,
    node: NodeId,
    [x, y, z]: [f64; 3],
    [w, h, d]: [f64; 3],
    role: CollisionRole,
) {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [x, y, z],
            [x + w, y, z],
            [x + w, y + h, z],
            [x, y + h, z],
            [x, y, z + d],
            [x + w, y, z + d],
            [x + w, y + h, z + d],
            [x, y + h, z + d],
        ]
        .into(),
    );
    primitive.indices = Some(vec![
        0, 3, 2, 0, 2, 1, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 2, 3, 7, 2, 7, 6, 0, 4, 7, 0, 7, 3,
        1, 2, 6, 1, 6, 5,
    ]);
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    scene[instance].collision_role = role;
}

fn pixel(image: &PreviewImage, x: u32, y: u32) -> [u8; 4] {
    image.rgba.as_chunks::<4>().0[(y * image.width + x) as usize]
}

#[test]
fn visible_link_parts_inherit_their_proxies_contact_color_without_pair_examples() {
    let mut scene = Scene::new();
    let [base, jaw] = ["base", "jaw"].map(|name| {
        let mut link = named(name);
        link.rigid_body = Some(RigidBodyPhysics::new(
            RigidBodyKind::Static,
            0.0,
            [0.0; 3],
            [0.0; 6],
        ));
        scene.add_root_node(link)
    });
    for (link, x) in [(base, 0.0), (jaw, 1.0)] {
        let collider = scene.add_child_node(link, named("proxy")).unwrap();
        add_box(
            &mut scene,
            collider,
            [x, 0.0, 0.0],
            [1.0; 3],
            CollisionRole::Collision,
        );
        let visual = scene.add_child_node(link, named("shell")).unwrap();
        add_box(
            &mut scene,
            visual,
            [x + 0.25, 0.2, 0.2],
            [0.5; 3],
            CollisionRole::Visual,
        );
    }
    let config = PreviewConfig::single(PreviewView::Front)
        .with_width(200)
        .with_height(100)
        .with_show_grid(false)
        .with_show_overlay(false);
    let mut contacts = ContactAuditConfig::default();
    contacts.max_reported_pairs = 0;
    let render = |scene: &Scene| {
        render_configured_contact_preview(
            scene,
            None,
            &config,
            &contacts,
            &PreviewInspection::default(),
            None,
        )
        .unwrap()
    };
    let output = render(&scene);
    let report = output.report.contacts.unwrap();
    assert_eq!(report.status_counts.contact, 1);
    assert!(report.pairs.is_empty());
    assert_eq!(output.report.coverage.rendered_instances, 2);
    for x in [42, 158] {
        assert_eq!(pixel(&output.image, x, 50), [30, 205, 170, 255]);
    }

    let extra = scene.add_child_node(base, named("extra_proxy")).unwrap();
    add_box(
        &mut scene,
        extra,
        [1.25, 0.25, 0.25],
        [0.5, 1.0, 0.5],
        CollisionRole::Collision,
    );
    let output = render(&scene);
    let report = output.report.contacts.unwrap();
    assert_eq!(report.status_counts.contact, 1);
    assert_eq!(report.status_counts.intersecting, 1);
    assert_eq!(output.report.coverage.rendered_instances, 2);
    for x in [42, 158] {
        assert_eq!(pixel(&output.image, x, 50), [255, 44, 53, 255]);
    }
}

#[test]
fn part_id_legend_retains_the_leaf_of_a_deep_path() {
    let preview = |names: &[&str]| {
        let mut scene = Scene::new();
        let mut node = scene.add_root_node(named(names[0]));
        for name in &names[1..] {
            node = scene.add_child_node(node, named(name)).unwrap();
        }
        add_box(&mut scene, node, [0.0; 3], [1.0; 3], CollisionRole::Visual);
        render_scene_preview(
            &scene,
            &PreviewConfig::single(PreviewView::Front)
                .with_width(320)
                .with_height(196)
                .with_mode(PreviewMode::PartId)
                .with_show_grid(false),
            None,
        )
        .unwrap()
        .image
    };
    for (leaf, expected) in [
        ("left_rubber_pad", ".../LEFT_RUBBER_PAD"),
        ("left_jaw", ".../GUIDE_RAIL/LEFT_JAW"),
    ] {
        let short = preview(&[expected]);
        let deep = preview(&["base_link", "actuator_housing", "guide_rail", leaf]);
        assert!(short == deep, "expected the legend to display {expected}");
    }
}

#[test]
fn vlm_dimensions_leave_the_tall_model_clear_in_front_and_right_views() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    scene.space.unit_scale_to_meters = Some(0.001);
    let node = scene.add_root_node(Node::new());
    add_box(
        &mut scene,
        node,
        [0.0; 3],
        [116.04, 136.02, 58.02],
        CollisionRole::Visual,
    );
    for view in [PreviewView::Front, PreviewView::Right] {
        let config = PreviewConfig::single(view)
            .with_width(320)
            .with_height(196)
            .with_show_grid(false)
            .with_show_overlay(false);
        let bare = render_scene_preview(&scene, &config, None).unwrap();
        let hud = render_scene_preview(&scene, &config.with_show_vlm_hud(true), None).unwrap();
        assert_eq!(hud.report, bare.report);
        for x in 188..195 {
            for y in 156..176 {
                assert_eq!(
                    pixel(&hud.image, x, y),
                    pixel(&bare.image, x, y),
                    "{view:?} at {x},{y}"
                );
            }
        }
        let ink = [231, 238, 248, 255];
        let readout_pixels = (64..316)
            .flat_map(|x| (0..182).map(move |y| (x, y)))
            .filter(|&(x, y)| pixel(&hud.image, x, y) == ink)
            .count();
        assert!(readout_pixels > 100, "missing dimensions in {view:?}");
    }
}
