use baozi_core::{LogicalMesh, Node, Primitive, Scene, SceneSpace, TopologyKind};
use baozi_model::csg::CsgControl;
use baozi_model::external::{ExternalAssetResolver, MemoryAssetResolver, NoopAssetResolver};
use baozi_model::material::OriginSet;
use baozi_model::math::{Vec3D, length, sub};
use baozi_model::mesh::EdgeMarks;
use baozi_model::ops::subdivide::{SubdivisionScheme, subdivide_with_control};
use baozi_model::ops::{Axis, DeformKind, make_deform, slice_along_axis};
use baozi_model::primitives::make_box;
use baozi_model::selector::{EdgeSelector, FaceSelector};
use baozi_model::{
    CompileOptions, CompiledModel, ModelBudget, ModelError, ModelErrorKind, ModelLedger, Recipe,
    compile_recipe,
};
use serde_json::{Value, json};

fn build(
    doc: &Value,
    resolver: &mut dyn ExternalAssetResolver,
) -> Result<CompiledModel, ModelError> {
    let budget = ModelBudget::default();
    let recipe = Recipe::from_json_bounded(&serde_json::to_vec(doc).unwrap(), &budget)?;
    compile_recipe(
        &recipe,
        &budget,
        &CompileOptions::default(),
        resolver,
        CsgControl::default(),
    )
}

fn close(actual: Vec3D, expected: Vec3D) {
    assert!(
        length(sub(actual, expected)) < 1e-6,
        "{actual:?} != {expected:?}"
    );
}

#[test]
fn directional_selectors_use_y_and_exclude_all_internal_diagonals() {
    let mut mesh = make_box([2.; 3]).unwrap();
    for (selector, count) in [
        (FaceSelector::Top, 1),
        (FaceSelector::Bottom, 1),
        (FaceSelector::Sides, 4),
    ] {
        assert_eq!(selector.select(&mesh).unwrap().len(), count);
    }
    for (selector, count) in [
        (EdgeSelector::Vertical, 4),
        (EdgeSelector::Horizontal, 8),
        (EdgeSelector::TopRim, 4),
        (EdgeSelector::BottomRim, 4),
        (EdgeSelector::Sharp, 12),
    ] {
        assert_eq!(selector.select(&mesh).unwrap().len(), count);
    }
    let [a, b] = mesh.edges()[0].vertices;
    // Every selector, including negation and All, sees the same filtered edge domain.
    mesh.mark_edge_categories(a, b, EdgeMarks::TRIANGULATION_DIAGONAL);
    assert_eq!(EdgeSelector::All.select(&mesh).unwrap().len(), 11);
    assert_eq!(
        EdgeSelector::Not(Box::new(EdgeSelector::BooleanSeam))
            .select(&mesh)
            .unwrap()
            .len(),
        11
    );
}

#[test]
fn mesh_rebuilders_copy_part_origins_and_preserve_edge_descendants() {
    let mut mesh = make_box([2.; 3]).unwrap();
    let body = mesh.origins.intern("body");
    for face in &mut mesh.faces {
        face.meta.origins = OriginSet::Assigned(vec![body]);
    }
    let edge = mesh
        .edges()
        .iter()
        .find(|edge| {
            let [a, b] = edge.vertices.map(|v| mesh.positions[v.0 as usize]);
            a[0] != b[0]
        })
        .unwrap()
        .vertices;
    let marks = EdgeMarks::HARD | EdgeMarks::BOOLEAN_SEAM;
    mesh.mark_edge_categories(edge[0], edge[1], marks);
    let mut ledger = ModelLedger::new(&ModelBudget::default());
    let sliced = slice_along_axis(&mesh, Axis::X, 2, &mut ledger, None).unwrap();
    let deformed = make_deform(
        &sliced,
        DeformKind::Twist {
            axis: Axis::X,
            angle_deg: 0.0,
        },
        None,
        &mut ledger,
        None,
    )
    .unwrap();
    let refined = subdivide_with_control(
        &deformed,
        1,
        SubdivisionScheme::CatmullClark,
        &[],
        true,
        &mut ledger,
        CsgControl::default(),
    )
    .unwrap();
    for (result, count) in [(&sliced, 2), (&deformed, 2), (&refined, 4)] {
        assert_eq!(
            FaceSelector::FromPart("body".into())
                .select(result)
                .unwrap()
                .len(),
            result.faces.len()
        );
        assert_eq!(result.boolean_seam_edges().len(), count);
        assert!(result.boolean_seam_edges().is_subset(result.hard_edges()));
    }
}

#[test]
fn align_uses_actual_rotated_bounds_and_preserves_source_sockets_and_nested_mating() {
    let mut doc = json!({
        "schema_version": 1,
        "defs": {
            "base": {"op":"box","size":[2,2,2]},
            "pinned": {"op":"define_sockets","source":"base","sockets":[{"name":"pin","origin":[0,1,0],"up":[0,1,0],"forward":[0,0,1]}]},
            "nested": {"op":"place_on_top","target":"pinned","child":"base","gap":0.25,"target_name":"parent","child_name":"child"},
            "target": {"op":"transform","source":"base","transform":{"rotate_deg":[0,0,45],"translate":[4,2,-3]}},
            "aligned": {"op":"align","source":"nested","target":"target","x":{"source":"center","target":"center"},"y":{"source":"min","target":"max","offset":0.5},"z":{"source":"center","target":"center"}}
        },
        "roots": [{"source":"aligned","name":"assembly"}]
    });
    let moved = build(&doc, &mut NoopAssetResolver).unwrap();
    assert_eq!(moved.scene.mesh_instances.len(), 2);
    let delta = [4., 3.5 + 2_f64.sqrt(), -3.];
    close(
        moved.sockets["assembly/@0/parent/pin"].origin,
        [delta[0], delta[1] + 1., delta[2]],
    );
    assert_eq!(moved.mating_relations.len(), 1);
    doc["defs"]["aligned"] =
        json!({"op":"transform","source":"nested","transform":{"translate":delta}});
    let translated = build(&doc, &mut NoopAssetResolver).unwrap();
    assert_eq!(moved.mating_relations, translated.mating_relations);
}

#[test]
fn align_accepts_point_bounds_and_rejects_empty_target() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mesh = scene.add_mesh(LogicalMesh::new(vec![Primitive::new(
        TopologyKind::Points,
        vec![[2., 3., 4.]].into(),
    )]));
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, mesh).unwrap();
    let mut assets = MemoryAssetResolver::new();
    assets.insert("point", scene);
    let mut doc = json!({
        "schema_version":1,
        "defs": {
            "part":{"op":"box","size":[1,1,1]},
            "target":{"op":"external_part","logical_ref":"point"},
            "aligned":{"op":"align","source":"part","target":"target","x":{"source":"center","target":"min"},"y":{"source":"center","target":"max"}}
        },
        "roots":[{"source":"aligned"}]
    });
    let result = build(&doc, &mut assets).unwrap();
    let scene = &result.scene;
    let worlds = scene.compute_world_transforms();
    let placed = scene.placements(&worlds).next().unwrap();
    let positions = &scene[placed.mesh].primitives[0].positions;
    let mut center = [0.0; 3];
    for i in 0..positions.len() {
        let point = placed.transform.transform_point3_f64(positions.get_f64(i));
        for (value, component) in center.iter_mut().zip(point) {
            *value += component / positions.len() as f64;
        }
    }
    close(center, [2., 3., 0.]);
    doc["defs"]["target"] = json!({"op":"group","children":[]});
    let error = build(&doc, &mut assets).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(
        error.message.contains("target") && error.message.contains("bounds"),
        "{error}"
    );
}

#[test]
fn polygon_paint_and_tag_use_transformed_selection_and_empty_matches_reuse_geometry() {
    let mut doc = json!({
        "schema_version": 1,
        "materials": {"blue": {"base_color": [0.1,0.2,0.8,1.0]}},
        "defs": {
            "base": {"op":"box","size":[2,2,2]},
            "placed": {"op":"transform","source":"base","transform":{"translate":[10,0,0]}},
            "painted": {"op":"paint_material","source":"placed","material":"blue",
                "selector":{"in_box":{"min":[9,1,-1],"max":[11,1,1]}},"assertion":{"exact_count":1}},
            "paint_empty": {"op":"paint_material","source":"placed","material":"blue","selector":{"tag":"absent"}},
            "tag_empty": {"op":"tag_faces","source":"paint_empty","tag":"new","selector":{"tag":"absent"}}
        },
        "roots": [{"source":"placed"}]
    });
    let reference = build(&doc, &mut NoopAssetResolver).unwrap();
    doc["roots"][0]["source"] = json!("tag_empty");
    let empty = build(&doc, &mut NoopAssetResolver).unwrap();
    assert_eq!(empty.stats.usage.vertices, reference.stats.usage.vertices);
    assert_eq!(empty.stats.usage.triangles, reference.stats.usage.triangles);
    doc["roots"][0]["source"] = json!("painted");
    assert_eq!(
        build(&doc, &mut NoopAssetResolver).unwrap().scene.meshes[0]
            .primitives
            .len(),
        2
    );
}

#[cfg(feature = "csg")]
mod booleans {
    use super::*;

    fn drilled() -> Value {
        json!({
            "schema_version":1,
            "materials":{"blue":{"base_color":[0.1,0.2,0.8,1.0]}},
            "defs":{
                "a":{"op":"box","size":[4,2,4]},
                "pin":{"op":"box","size":[1,4,1]},
                "b":{"op":"align","source":"pin","target":"a","x":{"source":"center","target":"center","offset":-1}},
                "c":{"op":"align","source":"pin","target":"a","x":{"source":"center","target":"center","offset":1}},
                "cut":{"op":"boolean","operation":"difference","left":"a","right":"b"},
                "ab":{"op":"tag_faces","source":"cut","selector":{"from_part":"a"},"tag":"body","assertion":"non_empty"},
                "cut2":{"op":"boolean","operation":"difference","left":"ab","right":"c"}
            },
            "roots":[{"source":"cut2"}]
        })
    }

    #[test]
    fn old_and_new_seams_select_their_exclusive_parts_after_reentry() {
        let mut doc = drilled();
        doc["roots"] = json!([{"source":"beveled"}]);
        let seam = |a, b| json!({"on_seam":{"a":a,"b":b}});
        let exclusive = |first, second| json!({"and":[first,{"not":second}]});
        let old = seam("a", "b");
        let new = seam("ab", "c");
        let from_a = seam("a", "c");
        let nested_self = seam("ab", "ab");
        for (selector, matches) in [
            (old.clone(), true),
            (new.clone(), true),
            (from_a.clone(), true),
            (nested_self.clone(), true),
            (seam("ab", "a"), false),
            (exclusive(old.clone(), seam("b", "a")), false),
            (exclusive(old.clone(), nested_self.clone()), false),
            (exclusive(nested_self, old), false),
            (exclusive(new.clone(), from_a.clone()), false),
            (exclusive(from_a, new), false),
        ] {
            let assertion = if matches {
                json!("non_empty")
            } else {
                json!({"exact_count":0})
            };
            doc["defs"]["beveled"] = json!({
                "op":"bevel_edges","source":"cut2","selector":selector,
                "width":0.04,"assertion":assertion
            });
            build(&doc, &mut NoopAssetResolver).unwrap_or_else(|err| panic!("{selector}: {err}"));
        }
    }

    #[test]
    fn provenance_paint_and_tag_do_not_leak_into_other_consumers_or_bevel_strips() {
        let mut doc = drilled();
        doc["defs"]["rounded"] = json!({"op":"bevel_edges","source":"ab","selector":{"on_seam":{"a":"a","b":"b"}},"width":0.04,"assertion":"non_empty"});
        doc["defs"]["painted"] = json!({"op":"paint_material","source":"rounded","selector":{"from_part":"a"},"material":"blue","assertion":"non_empty"});
        doc["defs"]["checked"] = json!({"op":"tag_faces","source":"painted","selector":{"and":[{"from_part":"painted"},{"tag":"bevel"}]},"tag":"wrong","assertion":{"exact_count":0}});
        doc["defs"]["original"] = json!({"op":"tag_faces","source":"a","selector":{"from_part":"a"},"tag":"original","assertion":{"exact_count":6}});
        doc["roots"] = json!([{"source":"checked"},{"source":"original"}]);
        let result = build(&doc, &mut NoopAssetResolver).unwrap();
        assert_eq!(result.scene.meshes[0].primitives.len(), 2);
        assert_eq!(result.scene.meshes[1].primitives.len(), 1);
        let blue = |primitive: &Primitive| {
            primitive
                .material
                .is_some_and(|id| result.scene[id].name.as_deref() == Some("blue"))
        };
        let on_stock = |p: &Primitive, start: usize| {
            let points = [0, 1, 2].map(|i| p.positions.get_f64(p.vertex_index(start + i)));
            [2., 1., 2.].into_iter().enumerate().any(|(i, bound)| {
                [-bound, bound]
                    .into_iter()
                    .any(|plane| points.iter().all(|point| point[i] == plane))
            })
        };
        for primitive in &result.scene.meshes[0].primitives {
            for corner in (0..primitive.corner_count()).step_by(3) {
                assert_eq!(blue(primitive), on_stock(primitive, corner));
            }
        }
        assert!(!blue(&result.scene.meshes[1].primitives[0]));
    }

    #[test]
    fn face_edits_materialize_placed_booleans_and_transform_sockets_once() {
        let mut doc = drilled();
        doc["defs"]["socketed"] = json!({"op":"define_sockets","source":"cut",
            "sockets":[{"name":"fixture","origin":[0,1,0],"up":[0,1,0],"forward":[0,0,1]}]});
        doc["defs"]["placed"] =
            json!({"op":"transform","source":"socketed","transform":{"translate":[10,2,0]}});
        doc["defs"]["painted"] = json!({"op":"paint_material","source":"placed","material":"blue",
            "selector":{"and":["top",{"from_part":"a"},{"in_box":{"min":[8,3,-2],"max":[12,3,2]}}]},
            "assertion":"non_empty"});
        doc["defs"]["tagged"] = json!({"op":"tag_faces","source":"placed","tag":"bore","selector":{"from_part":"b"},"assertion":"non_empty"});
        doc["roots"] =
            json!([{"source":"painted","name":"painted"},{"source":"tagged","name":"tagged"}]);
        let result = build(&doc, &mut NoopAssetResolver).unwrap();
        assert_eq!(result.scene.meshes[0].primitives.len(), 2);
        for path in ["painted/fixture", "tagged/fixture"] {
            close(result.sockets[path].origin, [10., 3., 0.]);
        }
    }

    #[test]
    fn boolean_faces_continue_into_inset_extrude_shell_and_subdivide() {
        let mut doc = drilled();
        doc["defs"]["alias"] = json!({"op":"transform","source":"cut","transform":{}});
        let top = json!({"and":["top",{"from_part":"a"}]});
        for op in ["inset_faces", "extrude_faces", "shell", "subdivide"] {
            doc["defs"]["edited"] = match op {
                "shell" => {
                    json!({"op":op,"source":"cut","thickness":0.05,"open_faces":top,"assertion":"non_empty"})
                }
                "subdivide" => json!({"op":op,"source":"alias","levels":1}),
                _ => {
                    json!({"op":op,"source":"cut","distance":0.05,"selector":top,"assertion":"non_empty"})
                }
            };
            doc["roots"] = json!([{"source":"edited"}]);
            let result =
                build(&doc, &mut NoopAssetResolver).unwrap_or_else(|err| panic!("{op}: {err}"));
            assert_eq!(result.scene.mesh_instances.len(), 1, "{op}");
            assert_eq!(
                result
                    .diagnostics
                    .iter()
                    .any(|d| d.code == "model.subdivide_post_boolean"),
                op == "subdivide"
            );
        }
    }
}

#[cfg(feature = "csg")]
#[test]
fn one_millimeter_bevel_continues_over_the_open_notch_seam() {
    let mut doc = json!({
        "schema_version": 1,
        "defs": {
            "stock": {"op":"box", "size":[0.140,0.052,0.096]},
            "housing_outer": {"op":"bevel_edges", "source":"stock", "selector":"vertical", "width":0.006, "segments":3, "assertion":{"exact_count":4}},
            "slot": {"op":"box", "size":[0.048,0.024,0.040]},
            "slot_cut": {"op":"align", "source":"slot", "target":"housing_outer", "y":{"source":"center","target":"max","offset":0.004}, "z":{"source":"center","target":"max","offset":0.008}},
            "notch": {"op":"boolean", "operation":"difference", "left":"housing_outer", "right":"slot_cut"},
            "beveled": {"op":"bevel_edges", "source":"notch", "selector":{"on_seam":{"a":"housing_outer","b":"slot_cut"}}, "width":0.001, "segments":1, "assertion":{"exact_count":6}}
        },
        "roots":[{"source":"beveled"}]
    });
    let result = build(&doc, &mut NoopAssetResolver).unwrap();
    doc["roots"][0]["source"] = json!("notch");
    let before = build(&doc, &mut NoopAssetResolver).unwrap();
    let has_chamfer_corner = |model: &CompiledModel| {
        model.scene.meshes[0].primitives.iter().any(|p| {
            (0..p.positions.len())
                .any(|i| length(sub(p.positions.get_f64(i), [0.024, 0.025, 0.047])) < 1e-12)
        })
    };
    assert!(has_chamfer_corner(&result));
    assert!(!has_chamfer_corner(&before));
}
