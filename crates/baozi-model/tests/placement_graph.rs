use std::time::{Duration, Instant};

use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::recipe::{InstanceNode, MirrorAxis, NodeDef, TransformDef};
use baozi_model::socket::{BuiltInAnchor, Socket, SocketRef};
use baozi_model::{
    CompileOptions, CompiledModel, ModelBudget, ModelError, ModelErrorKind, Recipe, RecipeBuilder,
    compile_recipe,
};

fn compile(recipe: &Recipe, control: CsgControl<'_>) -> Result<CompiledModel, ModelError> {
    compile_recipe(
        recipe,
        &ModelBudget::default(),
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        control,
    )
}

fn pin() -> Socket {
    Socket {
        name: "pin".into(),
        origin: [0.0; 3],
        up: [0.0, 1.0, 0.0],
        forward: [0.0, 0.0, 1.0],
    }
}

fn attach(target: &str) -> NodeDef {
    NodeDef::AttachSocket {
        target_name: None,
        child_name: None,
        target: target.into(),
        target_socket: SocketRef::Named("pin".into()),
        child: "box".into(),
        child_socket: SocketRef::Anchor(BuiltInAnchor::Center),
    }
}

#[test]
fn missing_socket_on_shared_group_dag_obeys_deadline() {
    let mut builder = RecipeBuilder::new().box_part("box", [1.0; 3]);
    let mut previous = "box".to_owned();
    for i in 0..30 {
        let next = format!("group_{i}");
        builder = builder.define(
            &next,
            NodeDef::Group {
                children: vec![InstanceNode::new(&previous); 2],
            },
        );
        previous = next;
    }
    let recipe = builder
        .define("attached", attach(&previous))
        .root(InstanceNode::new("attached"))
        .build()
        .unwrap();
    let deadline = Instant::now() + Duration::from_millis(250);
    let error = compile(
        &recipe,
        CsgControl {
            deadline: Some(deadline),
            ..CsgControl::default()
        },
    )
    .unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::MissingSocket);
    assert!(Instant::now() < deadline);
}

#[test]
fn socket_on_explicit_placement_child_is_resolved_and_checked_for_ambiguity() {
    let pin_part = InstanceNode::new("pinned").transformed(TransformDef {
        translate: [1.0, 2.0, 3.0],
        ..TransformDef::default()
    });
    let mut parent = InstanceNode::new("shifted_box").transformed(TransformDef {
        translate: [4.0, 5.0, 6.0],
        ..TransformDef::default()
    });
    parent.children.push(pin_part.clone());
    let mut recipe = RecipeBuilder::new()
        .box_part("box", [1.0; 3])
        .define(
            "shifted_box",
            NodeDef::Transform {
                source: "box".into(),
                transform: TransformDef {
                    translate: [100.0, 0.0, 0.0],
                    ..TransformDef::default()
                },
            },
        )
        .define(
            "pinned",
            NodeDef::DefineSockets {
                source: "box".into(),
                sockets: vec![pin()],
            },
        )
        .define(
            "group",
            NodeDef::Group {
                children: vec![parent],
            },
        )
        .define(
            "target",
            NodeDef::Transform {
                source: "group".into(),
                transform: TransformDef {
                    translate: [10.0, 0.0, 0.0],
                    ..TransformDef::default()
                },
            },
        )
        .define("attached", attach("target"))
        .root(InstanceNode::new("attached"))
        .build()
        .unwrap();
    let compiled = compile(&recipe, CsgControl::default()).unwrap();
    assert_eq!(compiled.sockets["@0/@0/@0/@0/pin"].origin, [15.0, 7.0, 9.0]);
    let root = &compiled.scene[compiled.scene.roots[0]];
    let worlds = compiled.scene.compute_world_transforms();
    let placed = compiled
        .scene
        .placements(&worlds)
        .find(|placed| placed.node == Some(root.children[1]))
        .unwrap();
    let positions = &compiled.scene[placed.mesh].primitives[0].positions;
    let mut center = [0.0; 3];
    let matrix = baozi_model::external::core_affine_to_row_major(placed.transform);
    for i in 0..positions.len() {
        let point = baozi_model::math::transform_point(&matrix, positions.get_f64(i));
        for (center, value) in center.iter_mut().zip(point) {
            *center += value / positions.len() as f64;
        }
    }
    assert_eq!(center, [15.0, 7.0, 9.0]);

    let NodeDef::Group { children } = recipe.defs.get_mut("group").unwrap() else {
        unreachable!()
    };
    children[0].children.push(pin_part);
    let error = compile(&recipe, CsgControl::default()).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::DuplicateName);
}

#[test]
fn anonymous_group_and_explicit_children_share_sibling_index_sequence() {
    let mut root = InstanceNode::new("group");
    root.children.push(InstanceNode::new("pinned"));
    let recipe = RecipeBuilder::new()
        .box_part("box", [1.0; 3])
        .define(
            "pinned",
            NodeDef::DefineSockets {
                source: "box".into(),
                sockets: vec![pin()],
            },
        )
        .define(
            "group",
            NodeDef::Group {
                children: vec![InstanceNode::new("pinned")],
            },
        )
        .root(root)
        .build()
        .unwrap();
    let compiled = compile(&recipe, CsgControl::default()).unwrap();
    assert_eq!(
        compiled
            .sockets
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["@0/@0/pin", "@0/@1/pin"]
    );
}

#[test]
fn grounding_and_stacking_use_the_rotated_spheres_vertex_extents() {
    let rotation = TransformDef {
        rotate_deg: [0.0, 0.0, 45.0],
        ..TransformDef::default()
    };
    let mut recipe = RecipeBuilder::new()
        .box_part("box", [1.0; 3])
        .define(
            "sphere",
            NodeDef::Sphere {
                radius: 1.0,
                segments_u: 32,
                segments_v: 16,
            },
        )
        .define(
            "rotated",
            NodeDef::Transform {
                source: "sphere".into(),
                transform: rotation,
            },
        )
        .define(
            "stack",
            NodeDef::PlaceOnTop {
                target_name: None,
                child_name: None,
                target: "rotated".into(),
                child: "box".into(),
                gap: 0.25,
                center_xy: None,
            },
        )
        .root(InstanceNode::new("sphere").transformed(rotation).grounded())
        .build()
        .unwrap();
    let compiled = compile(&recipe, CsgControl::default()).unwrap();
    let ys = |scene: &baozi_core::Scene| {
        let worlds = scene.compute_world_transforms();
        scene
            .placements(&worlds)
            .map(|placed| {
                scene[placed.mesh]
                    .primitives
                    .iter()
                    .flat_map(|p| {
                        (0..p.positions.len()).map(move |i| {
                            let point = p.positions.get_f64(i);
                            let cols = placed.transform.columns;
                            (0..3)
                                .map(|i| f64::from(cols[i][1]) * point[i])
                                .sum::<f64>()
                                + f64::from(cols[3][1])
                        })
                    })
                    .fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], y| {
                        [lo.min(y), hi.max(y)]
                    })
            })
            .collect::<Vec<_>>()
    };
    assert!(ys(&compiled.scene)[0][0].abs() < 1e-5);

    recipe.roots = vec![InstanceNode::new("stack")];
    let compiled = compile(&recipe, CsgControl::default()).unwrap();
    let extents = ys(&compiled.scene);
    assert!((extents[1][0] - extents[0][1] - 0.25).abs() < 1e-5);
}

#[test]
fn unused_definitions_are_checked_for_cycles_and_unknown_dependencies() {
    let mut recipe = RecipeBuilder::new()
        .box_part("box", [1.0; 3])
        .root(InstanceNode::new("box"))
        .build()
        .unwrap();
    recipe.defs.insert(
        "bad".into(),
        NodeDef::Mirror {
            source: "bad".into(),
            axis: MirrorAxis::X,
        },
    );
    assert_eq!(
        compile(&recipe, CsgControl::default()).unwrap_err().kind,
        ModelErrorKind::CycleDetected,
    );
    let mut placed = InstanceNode::new("box");
    placed.children.push(InstanceNode::new("undefined"));
    recipe.defs.insert(
        "bad".into(),
        NodeDef::Group {
            children: vec![placed],
        },
    );
    assert_eq!(
        compile(&recipe, CsgControl::default()).unwrap_err().kind,
        ModelErrorKind::UnknownReference,
    );
}
