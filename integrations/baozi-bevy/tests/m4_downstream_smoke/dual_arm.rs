use baozi::model::{ModelBudget, Recipe};
use bevy::{animation::AnimationTargetId, mesh::skinning::SkinnedMesh, prelude::*};

use super::{
    Loader, TOLERANCE, advance_animation, deformed_vertices, export_glb, global, load_asset,
    named_entity, near, only, spawn_world, start_animation,
};

#[test]
fn baozi_plays_eccentric_socket_dual_arm() {
    play_dual_arm(Loader::Baozi);
}

#[test]
fn native_gltf_plays_eccentric_socket_dual_arm() {
    play_dual_arm(Loader::Native);
}

fn play_dual_arm(loader: Loader) {
    let recipe = Recipe::from_json_bounded(
        include_bytes!("../fixtures/eccentric_socket_dual_arm.json"),
        &ModelBudget::default(),
    )
    .unwrap();
    let mut app = loader.app(&export_glb(&recipe));
    let scene = load_asset(&mut app, loader.scene_path());
    let root = spawn_world(&mut app, scene);
    let world = app.world_mut();
    let left = Arm::get(world, root, "LeftArm");
    let right = Arm::get(world, root, "RightArm");
    for (left_joint, right_joint) in left.joints.into_iter().zip(right.joints) {
        assert_ne!(left_joint, right_joint);
        assert_ne!(
            world.get::<AnimationTargetId>(left_joint).unwrap(),
            world.get::<AnimationTargetId>(right_joint).unwrap(),
        );
    }

    let playback = start_animation(&mut app, root, loader, 0.25);
    let axes = loader.gltf_axis_signs();
    // The carrier maps (x, y, z) to (10 - y, 7 + 2x, -2 + z/2).
    // The mount origins along its local X are -2.25 and +1.875, including the gaps.
    let left_pivot = Vec3::new(10.0, 2.5, -2.0);
    let right_pivot = Vec3::new(10.0, 10.75, -2.0);
    // At the endpoint the left elbow turns the bind corner (-1, 1, 1) into
    // (1.5, 1.5, 1). The socket offset, scale and +90° pivot turn then give
    // (-3, 0.625, 2) in the carrier frame. The right arm stays at rest.
    for (time, left_corner) in [
        (0.0, Vec3::new(9.5, -2.5, -1.0)),
        (0.25, Vec3::new(9.375, 1.0, -1.0)),
    ] {
        advance_animation(&mut app, playback, 0.0, time);
        left.verify_pose(app.world(), axes, 1.0, left_pivot, left_corner);
        right.verify_pose(
            app.world(),
            axes,
            -1.0,
            right_pivot,
            Vec3::new(9.0, 14.75, -1.5),
        );
    }
}

struct Arm {
    pivot: Entity,
    draw: Entity,
    joints: [Entity; 2],
}

impl Arm {
    fn get(world: &mut World, root: Entity, name: &str) -> Self {
        let mut children = world.query::<&Children>();
        let children = children.query(world);
        // Native glTF can give a primitive draw the same name as the pivot node.
        let nodes = children
            .iter_descendants(root)
            .filter(|&entity| world.get::<Mesh3d>(entity).is_none());
        let pivot = named_entity(world, nodes, name);
        let draw = only(
            children
                .iter_descendants(pivot)
                .filter(|&entity| world.get::<Mesh3d>(entity).is_some()),
            name,
        );
        let base = named_entity(world, children.iter_descendants(pivot), "Base");
        let elbow = named_entity(world, children.iter_descendants(base), "Elbow");
        let joints = [base, elbow];
        assert_eq!(world.get::<SkinnedMesh>(draw).unwrap().joints, joints);
        Self {
            pivot,
            draw,
            joints,
        }
    }

    fn verify_pose(&self, world: &World, axes: Vec3, socket_x: f32, pivot: Vec3, corner: Vec3) {
        near(
            global(world, self.pivot).translation(),
            pivot * axes,
            "mount pivot",
        );
        near(
            global(world, self.draw).transform_point(Vec3::new(socket_x, 0.0, 0.0) * axes),
            pivot * axes,
            "eccentric socket",
        );
        let bind_corner = Vec3::new(-socket_x, 1.0, 1.0) * axes;
        let mut found = false;
        for (position, deformed) in deformed_vertices(world, self.draw) {
            if position.abs_diff_eq(bind_corner, TOLERANCE) {
                found = true;
                near(deformed, corner * axes, "deformed arm corner");
            }
        }
        assert!(found, "arm mesh must contain its outboard corner");
    }
}
