//! Recipe-level contracts shared by JSON authoring and the fluent builder.

use std::collections::BTreeMap;

use baozi_model::csg::{BooleanOp, CsgControl};
use baozi_model::external::{MemoryAssetResolver, NoopAssetResolver};
use baozi_model::ops::{Axis, DeformKind, ShellDirection};
use baozi_model::profile::Profile2D;
use baozi_model::recipe::{InstanceNode, NodeDef, ParamValue, PathSpec, TransformDef};
use baozi_model::selector::{EdgeSelector, FaceSelector, SelectorAssertion};
use baozi_model::{
    CompileOptions, CompiledModel, LoftSection, ModelBudget, ModelError, ModelErrorKind, Path3D,
    Recipe, RecipeBuilder, compile_recipe,
};
use serde_json::{Value, json};

fn parse(value: &Value) -> Recipe {
    Recipe::from_json_bounded(&serde_json::to_vec(value).unwrap(), &ModelBudget::default()).unwrap()
}

fn compile(recipe: &Recipe) -> Result<CompiledModel, ModelError> {
    compile_recipe(
        recipe,
        &ModelBudget::default(),
        &CompileOptions::default().with_f32_export_precision_validation(true),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
}

fn literal() -> Recipe {
    let profile = Profile2D::rect(2., 2.).unwrap();
    let mut path = Path3D::polyline(vec![[0.; 3], [0., 2., 0.]], false).unwrap();
    path.up_hint = Some([1., 0., 0.]);
    let sections = [0., 2.].map(|y| LoftSection {
        profile: profile.clone(),
        transform: TransformDef {
            translate: [0., y, 0.],
            ..Default::default()
        },
        seam_index: Some(0),
    });
    let mut builder = RecipeBuilder::new()
        .box_part("block", [2.; 3])
        .sweep("rail", profile, path, Some(1.))
        .loft("post", sections.to_vec(), false, Some(4))
        .shell(
            "tray",
            "block",
            0.25,
            ShellDirection::Inward,
            Some(FaceSelector::Not(Box::new(FaceSelector::Not(Box::new(
                FaceSelector::Facing {
                    dir: [0., 1., 0.],
                    angle_tol_deg: 1.,
                },
            ))))),
            SelectorAssertion::ExactCount(1),
        )
        .deform(
            "twisted",
            "post",
            DeformKind::Twist {
                axis: Axis::Y,
                angle_deg: 15.,
            },
            Some(2),
        )
        .bevel_edges(
            "cut",
            "block",
            EdgeSelector::And(vec![
                EdgeSelector::DihedralAngleGt(1.),
                EdgeSelector::Convex,
            ]),
            0.125,
            1,
            SelectorAssertion::ExactCount(12),
        );
    for name in ["rail", "post", "tray", "twisted", "cut"] {
        builder = builder.root(InstanceNode::new(name));
    }
    builder.build().unwrap()
}

#[test]
fn m2_template_and_builder_lower_identically() {
    let literal = literal();
    let mut template = serde_json::to_value(&literal).unwrap();
    template["params"] = json!({"one":{"type":"int","default":1}, "flag":{"type":"bool","default":false}, "wall":{"type":"float","default":0.5}});
    for (path, expr) in [
        ("rail/profile/outer/0/0", "-one"),
        ("rail/path/points/1/1", "one + one"),
        ("rail/path/twist_deg", "one - one"),
        ("post/sections/0/profile/outer/0/1", "-one"),
        ("post/sections/1/transform/translate/1", "one * 2"),
        ("post/sections/0/seam_index", "one - 1"),
        ("post/resample_segments", "one * 4"),
        ("twisted/deform/angle_deg", "one * 15"),
        ("twisted/segments", "one * 2"),
        ("cut/width", "wall / 2"),
        ("cut/assertion/exact_count", "one * 12"),
    ] {
        *template.pointer_mut(&format!("/defs/{path}")).unwrap() = json!({"$expr":expr});
    }
    for (path, param) in [
        ("rail/path/closed", "flag"),
        ("rail/path/up_hint/0", "one"),
        ("rail/scale_end", "one"),
        ("post/closed", "flag"),
        ("tray/thickness", "wall"),
        ("tray/open_faces/not/not/facing/angle_tol_deg", "one"),
        ("tray/assertion/exact_count", "one"),
        ("cut/selector/and/0/dihedral_angle_gt", "one"),
        ("cut/segments", "one"),
    ] {
        *template.pointer_mut(&format!("/defs/{path}")).unwrap() = json!({"$param":param});
    }
    let resolved = Recipe::from_json_with_params(
        &serde_json::to_vec(&template).unwrap(),
        &BTreeMap::from([("wall".into(), ParamValue::Float(0.25))]),
        &ModelBudget::default(),
    )
    .unwrap()
    .recipe;
    assert_eq!(
        resolved.to_canonical_json().unwrap(),
        literal.to_canonical_json().unwrap()
    );
    let model = compile(&resolved).unwrap();
    assert_eq!(model.recipe_digest, literal.digest().unwrap());
    assert_eq!(model.scene.mesh_instances.len(), 5);
    assert_eq!(model.scene, compile(&literal).unwrap().scene);
}

#[test]
fn structural_discriminants_stay_literal() {
    for (field, node) in [
        ("op", json!({"op":"box", "size":[1,1,1]})),
        (
            "direction",
            json!({"op":"shell", "source":"base", "direction":"inward", "thickness":0.2}),
        ),
        (
            "deform/kind",
            json!({"op":"deform", "source":"base", "deform":{"kind":"twist","axis":"x","angle_deg":1}}),
        ),
        (
            "deform/axis",
            json!({"op":"deform", "source":"base", "deform":{"kind":"twist","axis":"x","angle_deg":1}}),
        ),
        (
            "deform/bend_axis",
            json!({"op":"deform", "source":"base", "deform":{"kind":"bend","axis":"y","bend_axis":"z","angle_deg":1}}),
        ),
    ] {
        let mut template = json!({"schema_version":1,"defs":{"$param":node}});
        let leaf = template
            .pointer_mut(&format!("/defs/$param/{field}"))
            .unwrap();
        let original = std::mem::replace(leaf, json!({"$param":"tag"}));
        template["params"] = json!({"tag":{"type":"string","default":original}});
        let err = Recipe::from_json_bounded(
            &serde_json::to_vec(&template).unwrap(),
            &ModelBudget::default(),
        )
        .unwrap_err();
        assert_eq!(err.kind, ModelErrorKind::InvalidRecipe, "{field}");
    }
}

#[test]
fn unreachable_modifier_dependencies_are_checked() {
    let mut recipe = literal();
    recipe.roots = vec![InstanceNode::new("block")];
    for name in ["tray", "twisted", "cut"] {
        for (source, kind) in [
            ("absent", ModelErrorKind::UnknownReference),
            (name, ModelErrorKind::CycleDetected),
        ] {
            let mut broken = recipe.clone();
            match broken.defs.get_mut(name).unwrap() {
                NodeDef::Shell { source: s, .. }
                | NodeDef::Deform { source: s, .. }
                | NodeDef::BevelEdges { source: s, .. } => *s = source.into(),
                _ => unreachable!(),
            }
            assert_eq!(compile(&broken).unwrap_err().kind, kind);
        }
    }
}

#[test]
fn unreachable_m2_defs_are_billed_without_building_geometry() {
    let mut recipe = literal();
    recipe.roots.clear();
    let build = |max_nodes| {
        compile_recipe(
            &recipe,
            &{
                let mut budget = ModelBudget::default();
                budget.max_nodes = max_nodes;
                budget.max_vertices = 0;
                budget.max_triangles = 0;
                budget
            },
            &CompileOptions::default(),
            &mut NoopAssetResolver,
            CsgControl::default(),
        )
    };
    let count = recipe.defs.len();
    assert_eq!(
        build(count - 1).unwrap_err().kind,
        ModelErrorKind::BudgetExceeded
    );
    assert_eq!(build(count).unwrap().stats.usage.nodes, count);
}

#[test]
fn typed_invalid_numbers_fail_before_canonical_serialization() {
    let mut recipe = literal();
    for name in ["rail", "post", "twisted", "tray", "cut"] {
        let mut invalid = recipe.clone();
        match invalid.defs.get_mut(name).unwrap() {
            NodeDef::Sweep {
                path: PathSpec::Polyline(path),
                ..
            } => path.up_hint = Some([0., f64::NAN, 0.]),
            NodeDef::Loft { sections, .. } => sections[0].profile.outer[2][1] = f64::NAN,
            NodeDef::Deform { deform, .. } => {
                *deform = DeformKind::Taper {
                    axis: Axis::Y,
                    scale_start: [1.; 2],
                    scale_end: [1., f64::NAN],
                }
            }
            NodeDef::Shell { open_faces, .. } => {
                *open_faces = Some(FaceSelector::Not(Box::new(FaceSelector::AreaGt(f64::NAN))))
            }
            NodeDef::BevelEdges { selector, .. } => {
                *selector = EdgeSelector::Or(vec![EdgeSelector::Not(Box::new(
                    EdgeSelector::DihedralAngleGt(f64::NAN),
                ))])
            }
            _ => unreachable!(),
        }
        assert_eq!(
            invalid.to_canonical_json().unwrap_err().kind,
            ModelErrorKind::InvalidRecipe
        );
        assert_eq!(
            compile(&invalid).unwrap_err().kind,
            ModelErrorKind::InvalidRecipe
        );
    }
    let NodeDef::Sweep { scale_end, .. } = recipe.defs.get_mut("rail").unwrap() else {
        unreachable!()
    };
    *scale_end = Some(f64::NAN);
    assert!(recipe.digest().is_err());
    let mut negative = literal();
    let NodeDef::Sweep {
        path: PathSpec::Polyline(path),
        ..
    } = negative.defs.get_mut("rail").unwrap()
    else {
        unreachable!()
    };
    path.twist_deg = -0.0;
    assert_eq!(negative.digest().unwrap(), literal().digest().unwrap());
}

fn near(actual: [f64; 3], expected: [f64; 3]) {
    for (a, b) in actual.into_iter().zip(expected) {
        assert!((a - b).abs() < 1e-8, "{actual:?} != {expected:?}");
    }
}

#[test]
fn reflected_metric_shell_and_modifier_sockets() {
    let mut doc = json!({"schema_version":1,"defs":{
        "box":{"op":"box","size":[2,2,2]},
        "pin":{"op":"define_sockets","source":"box","sockets":[{"name":"pin","origin":[0.5,1,0],"up":[0,1,0],"forward":[0,0,1]}]},
        "scaled":{"op":"transform","source":"pin","transform":{"translate":[10,4,2],"scale":[-2,3,1]}},
        "tray":{"op":"shell","source":"scaled","thickness":0.25},
        "cut":{"op":"bevel_edges","source":"scaled","selector":"all","width":0.125},
        "mapped":{"op":"deform","source":"scaled","deform":{"kind":"taper","axis":"y","scale_start":[1,1],"scale_end":[2,1]}}
    },"roots":[{"source":"tray","name":"tray"},{"source":"cut","name":"cut"},{"source":"mapped","name":"mapped"}]});
    let model = compile(&parse(&doc)).unwrap();
    for name in ["tray/pin", "cut/pin"] {
        near(model.sockets[name].origin, [9., 7., 2.]);
        near(model.sockets[name].up, [0., 1., 0.]);
    }
    let pin = &model.sockets["mapped/pin"];
    near(pin.origin, [8., 7., 2.]);
    let length = 37f64.sqrt();
    near(pin.up, [-1. / length, 6. / length, 0.]);
    near(pin.forward, [0., 0., 1.]);
    let tray = &model.scene[model.scene.mesh_instances[0].mesh];
    let points: Vec<_> = tray
        .primitives
        .iter()
        .flat_map(|p| (0..p.positions.len()).map(|i| p.positions.get_f64(i)))
        .collect();
    for corner in [
        [8., 1., 1.],
        [12., 7., 3.],
        [8.25, 1.25, 1.25],
        [11.75, 6.75, 2.75],
    ] {
        assert!(points.contains(&corner), "missing {corner:?}");
    }
    doc["defs"]["pin"]["sockets"][0]["origin"] = json!([10, 0, 0]);
    doc["defs"]["mapped"]["deform"] =
        json!({"kind":"bend","axis":"y","bend_axis":"z","angle_deg":30});
    let err = compile(&parse(&doc)).unwrap_err();
    assert!(err.message.contains("Jacobian"), "{err}");
}

#[test]
fn modifiers_require_polygon_runtime_shapes() {
    let base = literal();
    let mut assets = MemoryAssetResolver::new();
    let mut single = base.clone();
    single.roots = vec![InstanceNode::new("block")];
    assets.insert("box", compile(&single).unwrap().scene);
    for (op, success) in [
        ("external_part", false),
        ("group", false),
        ("external_solid", true),
    ] {
        let mut doc = serde_json::to_value(&base).unwrap();
        doc["defs"]["block"] = if op == "group" {
            json!({"op":"group","children":[]})
        } else {
            json!({"op":op,"logical_ref":"box"})
        };
        doc["defs"]["mapped"] = json!({"op":"deform","source":"block","deform":{"kind":"twist","axis":"y","angle_deg":0}});
        doc["roots"] = json!([{"source":"mapped"}]);
        let result = compile_recipe(
            &parse(&doc),
            &ModelBudget::default(),
            &CompileOptions::default(),
            &mut assets,
            CsgControl::default(),
        );
        if success {
            result.unwrap();
        } else {
            let err = result.unwrap_err();
            assert_eq!(err.kind, ModelErrorKind::InvalidRecipe);
            assert!(err.message.contains("closed polygon solid"));
        }
    }
}

#[test]
fn external_solid_rejects_intersections_and_non_finite_corner_uvs() {
    use baozi_core::TexcoordValues;

    let mut source = parse(&json!({
        "schema_version": 1,
        "defs": {"box": {"op": "box", "size": [2, 2, 2]}},
        "roots": [{"source": "box"}]
    }));
    let mut invalid_uv = compile(&source).unwrap().scene;
    let TexcoordValues::Vec2(uvs) = &mut invalid_uv.meshes[0].primitives[0].texcoords[0].values
    else {
        panic!("box must have two-component corner UVs");
    };
    uvs[0][0] = f32::NAN;
    source.roots.push(InstanceNode {
        transform: TransformDef {
            translate: [0.5, 0.25, 0.125],
            ..Default::default()
        },
        ..InstanceNode::new("box")
    });
    let overlap = compile(&source).unwrap().scene;
    let recipe = parse(&json!({
        "schema_version": 1,
        "defs": {"solid": {"op": "external_solid", "logical_ref": "bad"}},
        "roots": [{"source": "solid"}]
    }));
    for (scene, kind, message) in [
        (overlap, ModelErrorKind::NonManifoldInput, "intersect"),
        (invalid_uv, ModelErrorKind::ExternalAssetError, "non-finite"),
    ] {
        let mut assets = MemoryAssetResolver::new();
        assets.insert("bad", scene);
        let error = compile_recipe(
            &recipe,
            &ModelBudget::default(),
            &CompileOptions::default(),
            &mut assets,
            CsgControl::default(),
        )
        .unwrap_err();
        assert_eq!(error.kind, kind);
        assert!(error.message.contains(message), "{error}");
    }
}

// These operands and their differences each lower to one identity-placed mesh.
fn volume(model: &CompiledModel) -> f64 {
    use baozi_model::math::{cross, dot};
    let mesh = &model.scene[model.scene.mesh_instances[0].mesh];
    let mut six_volume = 0.;
    for p in &mesh.primitives {
        assert_eq!(p.topology, baozi_core::TopologyKind::Triangles);
        for corner in (0..p.corner_count()).step_by(3) {
            let [a, b, c] = [0, 1, 2].map(|i| p.positions.get_f64(p.vertex_index(corner + i)));
            six_volume += dot(a, cross(b, c));
        }
    }
    six_volume / 6.
}

#[test]
fn boolean_cuts_closed_hollow_sweep_and_open_top_shell() {
    let mut recipe = literal();
    let mut hole = Profile2D::rect(0.5, 0.5).unwrap().outer;
    hole.reverse();
    let mut profile = Profile2D::rect(1., 1.).unwrap();
    profile.holes.push(hole);
    let mut path = Path3D::arc([0.; 3], 4., [0., 0., 1.], [1., 0., 0.], 360., 12).unwrap();
    path.up_hint = Some([0., 0., 1.]);
    recipe.defs.insert(
        "pipe".into(),
        NodeDef::Sweep {
            profile,
            path: path.into(),
            scale_end: None,
            profile_scale_curve: None,
        },
    );
    recipe.defs.insert(
        "blade".into(),
        NodeDef::Box {
            size: [0.4, 12., 1.5],
        },
    );
    for source in ["pipe", "tray"] {
        recipe.defs.insert(
            "difference".into(),
            NodeDef::Boolean {
                left: source.into(),
                right: "blade".into(),
                op: BooleanOp::Difference,
                engine: None,
            },
        );
        recipe.roots = vec![InstanceNode::new("difference")];
        let result = compile(&recipe);
        if baozi_model::has_csg_backend() {
            let model = result.unwrap();
            assert!(model.stats.boolean_seam_edge_count > 0, "{source}");
            assert_eq!(model.scene.mesh_instances.len(), 1);
            recipe.roots = vec![InstanceNode::new(source)];
            let original_volume = volume(&compile(&recipe).unwrap());
            let cut_volume = volume(&model);
            assert!(cut_volume > 0. && cut_volume < original_volume);
            if source == "tray" {
                // The blade spans the cavity depth and removes only a strip of the floor.
                let expected = 8. - 1.5 * 1.5 * 1.75 - 0.4 * 1.5 * 0.25;
                assert!((cut_volume - expected).abs() < 1e-7, "{cut_volume}");
            }
            recipe.defs.insert(
                "rework".into(),
                NodeDef::Deform {
                    source: "difference".into(),
                    deform: DeformKind::Twist {
                        axis: Axis::Y,
                        angle_deg: 0.,
                    },
                    segments: None,
                },
            );
            recipe.roots = vec![InstanceNode::new("rework")];
            let reworked = compile(&recipe).expect("a closed Boolean surface can be deformed");
            assert_eq!(reworked.scene.mesh_instances.len(), 1);
            let reworked_volume = volume(&reworked);
            assert!(
                (reworked_volume - cut_volume).abs() < 1e-8,
                "{source}: {reworked_volume} != {cut_volume}"
            );
        } else {
            assert_eq!(
                result.unwrap_err().kind,
                ModelErrorKind::CsgBackendUnavailable
            );
        }
    }
}
