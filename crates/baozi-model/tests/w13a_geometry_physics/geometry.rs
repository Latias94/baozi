#![cfg(feature = "csg")]

use std::f64::consts::TAU;

use baozi_core::{GeometryRoleFlags as Roles, MeshInstanceId, Scene};
use baozi_model::external::extract_closed_solid_from_scene;
use baozi_model::math::{cross, length, sub, transform_point};
use baozi_model::{ModelBudget, ModelLedger};
use serde_json::json;

use super::fixtures::{
    close, compile, labeled_cube, machined_half_volume, pendulum, shaft_bore, two_material_bore,
};

fn placed_points(scene: &Scene, instance: MeshInstanceId) -> impl Iterator<Item = [f64; 3]> + '_ {
    let worlds = scene.compute_world_transforms_f64();
    let columns = scene
        .instance_transforms_f64(instance, &worlds)
        .next()
        .unwrap();
    let frame = std::array::from_fn(|i| std::array::from_fn(|j| columns[j][i]));
    scene[scene[instance].mesh]
        .primitives
        .iter()
        .flat_map(move |primitive| {
            (0..primitive.positions.len())
                .map(move |i| transform_point(&frame, primitive.positions.get_f64(i)))
        })
}

#[test]
fn decal_lift_does_not_move_the_seated_part_or_change_the_solid_roles() {
    let scene = compile(&labeled_cube()).unwrap().scene;
    let stock = scene
        .nodes
        .iter()
        .find(|node| node.name.as_deref() == Some("stock"))
        .unwrap();
    let mut roles: Vec<_> = stock
        .mesh_instances
        .iter()
        .map(|id| scene[*id].collision_role.bits())
        .collect();
    roles.sort_unstable();
    assert_eq!(
        roles,
        [
            Roles::DECAL_OVERLAY.bits(),
            Roles::COLLIDER_ONLY.bits(),
            Roles::STRUCTURAL_VISUAL.bits()
        ]
    );
    let (seated, _) = scene
        .nodes_iter()
        .find(|(_, node)| node.name.as_deref() == Some("seated"))
        .unwrap();
    let (instance, cap) = scene
        .mesh_instances_iter()
        .find(|(_, instance)| instance.collision_role == Roles::SOLID_DEFAULT)
        .unwrap();
    assert!(std::iter::successors(Some(cap.node), |&id| scene[id].parent).any(|id| id == seated));
    let lowest = placed_points(&scene, instance)
        .map(|p| p[1])
        .fold(f64::INFINITY, f64::min);
    close(lowest, 0.01, 1e-15);
}

#[test]
fn movable_pendulum_pivots_require_rigid_endpoints_and_support_virtual_inertia() {
    let document = pendulum();
    let scene = compile(&document).unwrap().scene;
    let site = scene.nodes.iter().find(|node| node.is_site).unwrap();
    assert_eq!(site.name.as_deref(), Some("tcp"));
    assert!(site.mesh_instances.is_empty() && site.rigid_body.is_none() && site.joint.is_none());

    let mut non_rigid = document.clone();
    let root = &mut non_rigid["roots"][0];
    *root = json!({"name": "base", "children": document["roots"][0]["children"]});
    let error = compile(&non_rigid).unwrap_err();
    assert!(
        error.message.contains("physics.joint_on_non_rigid_pivot"),
        "{error}"
    );
    assert!(error.message.contains("parent link \"base\""), "{error}");
    non_rigid["roots"][0]["rigid_body"] = json!({"kind": "dynamic", "virtual_inertia": true});
    let scene = compile(&non_rigid).unwrap().scene;
    assert!(scene[scene.roots[0]].rigid_body.unwrap().virtual_inertia);

    let mut non_rigid = document;
    non_rigid["roots"][0]["children"][0]
        .as_object_mut()
        .unwrap()
        .remove("rigid_body");
    let error = compile(&non_rigid).unwrap_err();
    assert!(
        error.message.contains("physics.joint_on_non_rigid_pivot"),
        "{error}"
    );
    assert!(
        error.message.contains("child link \"upper_arm\""),
        "{error}"
    );
}

#[test]
fn difference_preserves_nested_placements_and_each_material_volume() {
    let model = compile(&two_material_bore()).unwrap();
    assert_eq!(model.scene.mesh_instances.len(), 2);
    assert!(
        !model
            .diagnostics
            .iter()
            .any(|d| d.code.starts_with("geometry."))
    );
    for (name, x, material) in [
        ("aluminum_half", -0.005, "aluminum"),
        ("copper_half", 0.005, "copper"),
    ] {
        let node = model
            .scene
            .nodes
            .iter()
            .find(|n| n.name.as_deref() == Some(name))
            .unwrap();
        assert_eq!(node.local_transform_f64().to_matrix_f64()[3][0], x);
        let id = node.mesh_instances[0];
        let instance = &model.scene[id];
        for primitive in &model.scene[instance.mesh].primitives {
            assert_eq!(
                model.scene[primitive.material.unwrap()].name.as_deref(),
                Some(material)
            );
        }
        let mesh = extract_closed_solid_from_scene(
            &model.scene,
            Some(name),
            None,
            &mut ModelLedger::new(&ModelBudget::default()),
        )
        .unwrap();
        close(
            mesh.validate_closed_manifold().unwrap().signed_volume,
            machined_half_volume(),
            1e-16,
        );
        assert!(placed_points(&model.scene, id).all(|p| p[0] * x.signum() >= -1e-12));
    }
}

#[test]
fn two_material_bore_has_the_sum_of_the_individual_solid_masses() {
    let mut doc = two_material_bore();
    doc["roots"][0]["rigid_body"] = json!({"kind": "dynamic"});
    let model = compile(&doc).unwrap();
    let body = model.scene[model.scene.roots[0]].rigid_body.unwrap();
    close(
        body.mass_kg,
        machined_half_volume() * (2700.0 + 8960.0),
        1e-12,
    );
    assert!(body.center_of_mass[0] > 0.0);
}

#[test]
fn intersection_rebases_the_mask_and_removes_empty_nested_placements() {
    let mut doc = two_material_bore();
    doc["defs"]["placed"] = json!({
        "op": "transform", "source": "halves",
        "transform": {"translate": [0.04, 0, 0.02], "rotate_deg": [0, 90, 0]}
    });
    doc["defs"]["slab"] = json!({"op": "box", "size": [0.01, 0.02, 0.004]});
    doc["defs"]["mask"] = json!({"op": "group", "children": [
        {"source": "slab", "transform": {"translate": [0.04, 0, 0.015]}},
        {"source": "slab", "transform": {"translate": [0.14, 0, 0.015]}}
    ]});
    doc["defs"]["machined"] = json!({
        "op": "boolean", "operation": "intersection", "left": "placed", "right": "mask"
    });
    let model = compile(&doc).unwrap();
    assert_eq!(model.scene.mesh_instances.len(), 1);
    for dropped in ["left", "aluminum_half"] {
        assert!(
            model
                .scene
                .nodes
                .iter()
                .all(|n| n.name.as_deref() != Some(dropped))
        );
    }
    let node = model
        .scene
        .nodes
        .iter()
        .find(|n| n.name.as_deref() == Some("copper_half"))
        .unwrap();
    assert_eq!(node.local_transform_f64().to_matrix_f64()[3][0], 0.005);
    let (min, max) = model.scene.compute_bounds_f64().unwrap();
    for (actual, expected) in min
        .into_iter()
        .chain(max)
        .zip([0.035, -0.005, 0.013, 0.045, 0.005, 0.017])
    {
        close(actual, expected, 1e-12);
    }
}

#[test]
fn circumscribed_bore_keeps_radial_clearance_through_a_full_turn() {
    for circumscribed in [false, true] {
        let mut doc = shaft_bore(circumscribed);
        doc["roots"] = json!([{"source": "tool"}]);
        let model = compile(&doc).unwrap();
        let mesh = extract_closed_solid_from_scene(
            &model.scene,
            None,
            None,
            &mut ModelLedger::new(&ModelBudget::default()),
        )
        .unwrap();
        let mut ring: Vec<_> = mesh
            .positions
            .iter()
            .filter(|p| p[1] > 0.0)
            .map(|&[x, _, z]| (z.atan2(x), [x, 0.0, z]))
            .collect();
        ring.sort_by(|(a, _), (b, _)| a.total_cmp(b));
        assert_eq!(ring.len(), 12);
        let mut apothem = f64::INFINITY;
        let mut min_clearance = f64::INFINITY;
        for ((_, a), (_, b)) in ring
            .iter()
            .copied()
            .zip(ring.iter().copied().cycle().skip(1))
        {
            let edge = sub(b, a);
            let distance = length(cross(a, b)) / length(edge);
            apothem = apothem.min(distance);
            let angle = (a[2] + b[2]).atan2(a[0] + b[0]);
            for pose in 0..256 {
                let rotation = f64::from(pose) * TAU / 256.0;
                for vertex in 0..12 {
                    let theta = rotation + f64::from(vertex) * TAU / 12.0;
                    let support = 0.00297 * (theta - angle).cos();
                    min_clearance = min_clearance.min(distance - support);
                }
            }
        }
        if circumscribed {
            assert!(apothem >= 0.003 - 1e-15, "apothem {apothem}");
            assert!(
                min_clearance >= 0.00003 - 1e-15,
                "clearance {min_clearance}"
            );
        } else {
            assert!(min_clearance < 0.0, "clearance {min_clearance}");
        }
    }
}

#[test]
fn face_frame_reports_disconnected_region_centers_and_allows_opt_in() {
    let mut doc = json!({
        "schema_version": 1,
        "defs": {
            "stock": {"op": "box", "size": [6, 3, 4]},
            "tool": {"op": "box", "size": [2, 2, 6]},
            "gap": {"op": "transform", "source": "tool", "transform": {"translate": [0, 1, 0]}},
            "channel": {"op": "boolean", "operation": "difference", "left": "stock", "right": "gap"},
            "finish": {"op": "face_feature", "source": "channel", "selector": "all", "operation": {
                "kind": "in_frame",
                "frame": {"kind": "face", "source": "channel", "selector": {"and": ["top",
                    {"in_box": {"min": [-3, 1.499, -2], "max": [3, 1.501, 2]}}]}},
                "operation": {"kind": "cut_extrude", "depth": 0.25,
                    "profile": {"outer": [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]]}}
            }}
        },
        "roots": [{"source": "finish"}]
    });
    let frame = &mut doc["defs"]["finish"]["operation"]["frame"];
    assert!(frame.get("allow_multi_region").is_none());
    let error = compile(&doc).unwrap_err();
    assert_eq!(error.node.as_deref(), Some("finish"));
    assert!(
        error
            .message
            .contains("face_frame matched 2 disconnected regions (centers:"),
        "{error}"
    );
    assert!(
        error.message.contains("[-2.000000, 1.500000, 0.000000]"),
        "{error}"
    );
    assert!(
        error.message.contains("[2.000000, 1.500000, 0.000000]"),
        "{error}"
    );
    assert!(
        error.message.contains("set allow_multi_region = true"),
        "{error}"
    );
    doc["defs"]["finish"]["operation"]["frame"]["allow_multi_region"] = json!(true);
    let model = compile(&doc).unwrap();
    let air_cuts: Vec<_> = model
        .diagnostics
        .iter()
        .filter(|d| d.code == "geometry.noop_boolean_cut")
        .collect();
    assert_eq!(air_cuts.len(), 1);
    assert_eq!(air_cuts[0].node.as_deref(), Some("finish"));
}

#[test]
fn difference_reports_air_and_disconnected_islands_with_centroid_witnesses() {
    let doc = json!({
        "schema_version": 1,
        "defs": {
            "stock": {"op": "box", "size": [6, 3, 4]},
            "blade": {"op": "box", "size": [2, 4, 5]},
            "outside": {"op": "transform", "source": "blade", "transform": {"translate": [10, 0, 0]}},
            "islands": {"op": "boolean", "operation": "difference", "left": "stock", "right": "blade"},
            "air": {"op": "boolean", "operation": "difference", "left": "stock", "right": "outside"},
            "void": {"op": "box", "size": [1, 1, 1]},
            "cavity": {"op": "boolean", "operation": "difference", "left": "stock", "right": "void"}
        },
        "roots": [{"source": "islands"}, {"source": "air"}, {"source": "cavity"}]
    });
    let model = compile(&doc).unwrap();
    let warnings: Vec<_> = model
        .diagnostics
        .iter()
        .filter(|d| d.code.starts_with("geometry."))
        .collect();
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(
        warnings
            .iter()
            .any(|d| d.code == "geometry.noop_boolean_cut" && d.node.as_deref() == Some("air"))
    );
    let islands = warnings
        .iter()
        .find(|d| d.code == "geometry.disconnected_solid_islands")
        .unwrap();
    assert_eq!(islands.node.as_deref(), Some("islands"));
    let (_, centers) = islands.message.split_once("centers: ").unwrap();
    let mut centers: [[f64; 3]; 2] =
        serde_json::from_str(centers.strip_suffix(')').unwrap()).unwrap();
    centers.sort_by(|a, b| a[0].total_cmp(&b[0]));
    assert_eq!(centers, [[-2.0, 0.0, 0.0], [2.0, 0.0, 0.0]]);
}

#[test]
fn convex_proxy_delivers_each_pad_material_and_warns_when_combined_into_one_hull() {
    let doc = json!({
        "schema_version": 1,
        "materials": {
            "aluminum": {"static_friction": 0.3, "dynamic_friction": 0.3},
            "silicone": {"static_friction": 1.2, "dynamic_friction": 1.2}
        },
        "defs": {
            "frame": {"op": "box", "size": [0.04, 0.004, 0.02]},
            "pad": {"op": "box", "size": [0.012, 0.004, 0.014]},
            "grip": {"op": "group", "children": [
                {"source": "frame", "material": "aluminum"},
                {"source": "pad", "material": "silicone", "transform": {"translate": [0.01, 0.004, 0]}}
            ]},
            "proxy": {"op": "collision_proxy", "source": "grip",
                "kind": {"convex_decomposition": {"max_hulls": 4, "max_concavity": 0.01, "resolution": 8}}},
            "hull": {"op": "collision_proxy", "source": "grip", "kind": {"convex_hull": {}}}
        },
        "roots": [{"source": "grip", "name": "decomposed", "collision": "proxy"}, {"source": "hull"}]
    });
    let model = compile(&doc).unwrap();
    let grip = &model.scene[model.scene.roots[0]];
    let mut frictions = Vec::new();
    for &id in &grip.mesh_instances {
        let instance = &model.scene[id];
        if !instance.collision_role.is_collision() {
            continue;
        }
        let mesh = &model.scene[instance.mesh];
        let min_y = placed_points(&model.scene, id)
            .map(|p| p[1])
            .fold(f64::INFINITY, f64::min);
        let expected = if min_y >= 0.002 - 1e-12 { 1.2 } else { 0.3 };
        for primitive in &mesh.primitives {
            let friction = model.scene[primitive.material.unwrap()]
                .physics
                .unwrap()
                .static_friction
                .unwrap();
            close(friction, expected, 0.0);
            frictions.push(friction);
        }
    }
    assert!(
        frictions.contains(&0.3) && frictions.contains(&1.2),
        "{frictions:?}"
    );
    let warning = model
        .diagnostics
        .iter()
        .find(|d| d.code == "physics.heterogeneous_friction_hull")
        .unwrap();
    assert_eq!(warning.node.as_deref(), Some("hull"));
}
