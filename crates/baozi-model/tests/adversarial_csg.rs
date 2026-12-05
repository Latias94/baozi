#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![allow(unexpected_cfgs)]
//! Deterministic stress cases for the recipe compiler and profile geometry.

#[cfg(feature = "csg")]
extern crate baozi_model;

// The facade's integration test includes this file to run the same CSG recipes
// through the exporters. Its feature name for the backend is `model-csg`.
#[cfg(any(feature = "csg", feature = "model-csg"))]
pub(crate) mod csg_recipes {
    use crate::baozi_model::csg::BooleanOp;
    use crate::baozi_model::material::MaterialDef;
    use crate::baozi_model::profile::Profile2D;
    use crate::baozi_model::recipe::{InstanceNode, MirrorAxis, NodeDef, TransformDef};
    use crate::baozi_model::selector::FaceSelector;
    use crate::baozi_model::{Recipe, RecipeBuilder};

    use super::{Random, rectangle};

    pub(crate) const MATERIALS: [&str; 3] = ["steel", "copper", "enamel"];

    fn paint(source: &str, material: &str, selector: FaceSelector) -> NodeDef {
        NodeDef::PaintMaterial {
            source: source.into(),
            material: material.into(),
            selector,
            assertion: Default::default(),
        }
    }

    fn leaf(kind: u64, rng: &mut Random) -> (NodeDef, Option<FaceSelector>) {
        let radius = rng.range(0.55, 1.3);
        let height = rng.range(0.8, 2.2);
        let segments = 8 + 2 * rng.below(5) as u32;
        let caps = FaceSelector::Or(vec![
            FaceSelector::Tag("cap_bottom".into()),
            FaceSelector::Tag("cap_top".into()),
        ]);
        match kind {
            0 => (
                NodeDef::Box {
                    size: [radius, height, 2.0 * radius],
                },
                None,
            ),
            1 => (
                NodeDef::ChamferedBox {
                    size: [radius, height, 2.0 * radius],
                    chamfer: radius / 8.0,
                },
                None,
            ),
            2 => (
                NodeDef::Cylinder {
                    radius_bottom: radius,
                    radius_top: rng.range(0.65, 1.1) * radius,
                    height,
                    segments,
                },
                Some(FaceSelector::Not(Box::new(caps))),
            ),
            3 => (
                NodeDef::Cone {
                    radius,
                    height,
                    segments,
                },
                Some(FaceSelector::Not(Box::new(caps))),
            ),
            4 => (
                NodeDef::Sphere {
                    radius,
                    segments_u: segments,
                    segments_v: 6,
                },
                Some(FaceSelector::All),
            ),
            5 => {
                let mut hole = rectangle([0.0; 2], [radius / 3.0; 2]);
                hole.reverse();
                let mut profile =
                    Profile2D::from_loops(rectangle([0.0; 2], [radius; 2]), vec![hole]).unwrap();
                profile.fillet_corner(0, radius / 4.0, 3).unwrap();
                profile
                    .chamfer_corner(profile.outer.len() - 1, radius / 5.0)
                    .unwrap();
                (
                    NodeDef::Extrude {
                        profile,
                        height,
                        top_chamfer: None,
                        bottom_chamfer: None,
                    },
                    None,
                )
            }
            _ => (
                NodeDef::Revolve {
                    points_rz: vec![
                        [0.0, -height],
                        [radius / 2.0, -height],
                        [radius, 0.0],
                        [radius / 3.0, height],
                        [0.0, height],
                    ],
                    segments,
                },
                Some(FaceSelector::Not(Box::new(caps))),
            ),
        }
    }

    fn boolean(left: &str, right: &str, op: BooleanOp) -> NodeDef {
        NodeDef::Boolean {
            op,
            left: left.into(),
            right: right.into(),
            engine: None,
        }
    }

    pub(crate) fn randomized_recipe(case: u64) -> Recipe {
        let mut rng = Random::new(case);
        let levels = 3 + rng.below(5);
        let mut builder = RecipeBuilder::new().named(format!("csg-{case}"));
        for (name, color) in MATERIALS.into_iter().zip([
            [0.3, 0.4, 0.6, 1.0],
            [0.7, 0.24, 0.1, 1.0],
            [0.1, 0.6, 0.3, 1.0],
        ]) {
            builder = builder.material(
                name,
                MaterialDef {
                    base_color: color,
                    ..Default::default()
                },
            );
        }
        builder = builder.box_part("stock-geometry", [4.0; 3]).define(
            "stock",
            paint("stock-geometry", MATERIALS[0], FaceSelector::All),
        );
        let (op, offset, scale) = match case % 5 {
            // Full flush face, tangency along an edge, internal void,
            // disjoint subtraction, and partially overlapping shared geometry.
            0 => (BooleanOp::Union, [4., 0., 0.], [1.; 3]),
            1 => (BooleanOp::Difference, [4., 4., 0.], [1.; 3]),
            2 => (BooleanOp::Difference, [0.25, 0.13, -0.19], [0.4, 0.3, 0.2]),
            3 => (BooleanOp::Difference, [8., 0., 0.], [1.; 3]),
            _ => (BooleanOp::Difference, [0.6, 0.7, 0.8], [1.; 3]),
        };
        builder = builder
            .define(
                "shared",
                NodeDef::Transform {
                    source: "stock".into(),
                    transform: TransformDef {
                        translate: offset,
                        scale,
                        ..Default::default()
                    },
                },
            )
            .define("first", boolean("stock", "shared", op));
        let mut previous = "first".to_owned();
        for level in 1..levels - 1 {
            let geometry = format!("geometry-{level}");
            let base = format!("base-{level}");
            let painted = format!("painted-{level}");
            let mirrored = format!("mirrored-{level}");
            let placed = format!("placed-{level}");
            let result = format!("boolean-{level}");
            let op = match rng.below(4) {
                0 => BooleanOp::Union,
                1 if level > 1 => BooleanOp::Intersection,
                _ => BooleanOp::Difference,
            };
            let (node, curved) = if op == BooleanOp::Intersection {
                (
                    NodeDef::Box {
                        size: [5.0, 3.2, 4.3],
                    },
                    None,
                )
            } else {
                leaf((case + level - 1) % 7, &mut rng)
            };
            builder = builder
                .define(&geometry, node)
                .define(&base, paint(&geometry, MATERIALS[1], FaceSelector::All));
            let source = if let Some(selector) = curved {
                builder = builder.define(&painted, paint(&base, MATERIALS[2], selector));
                &painted
            } else {
                &base
            };
            let axis = [MirrorAxis::X, MirrorAxis::Y, MirrorAxis::Z][rng.below(3) as usize];
            builder = builder.define(
                &mirrored,
                NodeDef::Mirror {
                    source: source.into(),
                    axis,
                },
            );
            let intersecting = op == BooleanOp::Intersection;
            let transform = TransformDef {
                translate: if intersecting {
                    [0.1, -0.35, 0.2]
                } else {
                    [
                        rng.range(-2.35, 2.35),
                        rng.range(-1.7, 1.7),
                        rng.range(-1.7, 1.7),
                    ]
                },
                rotate_deg: std::array::from_fn(|_| rng.range(-25.0, 25.0)),
                scale: if intersecting {
                    [1.0; 3]
                } else {
                    std::array::from_fn(|_| rng.range(0.6, 1.25))
                },
            };
            builder = builder
                .define(
                    &placed,
                    NodeDef::Transform {
                        source: mirrored,
                        transform,
                    },
                )
                .define(&result, boolean(&previous, &placed, op));
            previous = result;
        }
        builder
            .define(
                "sphere",
                NodeDef::Sphere {
                    radius: rng.range(0.5, 0.9),
                    segments_u: 12,
                    segments_v: 6,
                },
            )
            .define("enamel", paint("sphere", MATERIALS[2], FaceSelector::All))
            .define(
                "disjoint",
                NodeDef::Transform {
                    source: if case.is_multiple_of(5) {
                        "stock"
                    } else {
                        "enamel"
                    }
                    .into(),
                    transform: TransformDef {
                        translate: [10., 0.2, -0.3],
                        ..Default::default()
                    },
                },
            )
            .define("result", boolean(&previous, "disjoint", BooleanOp::Union))
            .root(InstanceNode::new("result"))
            .build()
            .unwrap()
    }
}

struct Random(u64);

impl Random {
    fn new(case: u64) -> Self {
        Self(case ^ 0x3d18_146c_b517_2d09)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut bits = self.0;
        bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        bits ^ (bits >> 31)
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }

    fn range(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * ((self.next() >> 11) as f64 / (1u64 << 53) as f64)
    }
}

fn rectangle([x, y]: [f64; 2], [w, h]: [f64; 2]) -> Vec<[f64; 2]> {
    vec![
        [x - w, y - h],
        [x + w, y - h],
        [x + w, y + h],
        [x - w, y + h],
    ]
}

#[cfg(not(feature = "model-csg"))]
mod properties {
    use std::f64::consts::TAU;

    use baozi_model::csg::CsgControl;
    use baozi_model::external::{NoopAssetResolver, core_affine_to_row_major};
    use baozi_model::math::{invert_affine, transform_point};
    use baozi_model::primitives::{extrude_profile, make_box};
    use baozi_model::profile::Profile2D;
    use baozi_model::recipe::{InstanceNode, NodeDef, TransformDef};
    use baozi_model::socket::{BuiltInAnchor, Socket, SocketRef};
    use baozi_model::{
        CompileOptions, CompiledModel, ModelBudget, ModelError, ModelErrorKind, Recipe,
        RecipeBuilder, compile_recipe,
    };

    use super::{Random, rectangle};

    fn compile(
        recipe: &Recipe,
        budget: &ModelBudget,
        options: &CompileOptions,
    ) -> Result<CompiledModel, ModelError> {
        compile_recipe(
            recipe,
            budget,
            options,
            &mut NoopAssetResolver,
            CsgControl::default(),
        )
    }

    fn signed_area(points: &[[f64; 2]]) -> f64 {
        points
            .iter()
            .zip(points.iter().cycle().skip(1))
            .map(|(a, b)| a[0] * b[1] - a[1] * b[0])
            .sum::<f64>()
            / 2.0
    }

    fn sketch(case: u64, rng: &mut Random) -> (Vec<[f64; 2]>, Vec<Vec<[f64; 2]>>) {
        let inner = rng.range(0.6, 1.4);
        let mut holes = Vec::new();
        let outer = match case % 9 {
            0 => vec![
                [0., 0.],
                [4., 0.],
                [4., inner],
                [inner, inner],
                [inner, 3.],
                [0., 3.],
            ],
            1 => vec![
                [0., 0.],
                [5., 0.],
                [5., 4.],
                [4., 4.],
                [4., inner],
                [1., inner],
                [1., 4.],
                [0., 4.],
            ],
            2 => {
                let teeth = 5 + rng.below(4);
                (0..2 * teeth)
                    .map(|i| {
                        let angle = TAU * i as f64 / (2 * teeth) as f64;
                        let radius = if i % 2 == 0 { 3.0 } else { inner };
                        [radius * angle.cos(), radius * angle.sin()]
                    })
                    .collect()
            }
            3 => {
                let count = 3 + rng.below(5);
                let width = 2.0 * count as f64;
                let mut comb = vec![[0., 0.], [width, 0.]];
                for i in (0..count).rev() {
                    let right = 2.0 * (i + 1) as f64;
                    comb.extend([
                        [right, 3.],
                        [right - inner, 3.],
                        [right - inner, 1.],
                        [right - 2.0, 1.],
                    ]);
                }
                comb
            }
            4 => {
                let aligned = case.is_multiple_of(2);
                for i in 0..2 + rng.below(3) {
                    holes.push(rectangle(
                        [
                            -4.5 + 3.0 * i as f64,
                            if aligned {
                                inner / 2.0
                            } else {
                                rng.range(-0.4, 0.4)
                            },
                        ],
                        [rng.range(0.25, 0.9), inner / 2.],
                    ));
                }
                let mut plate = rectangle([0.; 2], [6., 2.]);
                if aligned {
                    plate.push([-6., 0.]);
                }
                plate
            }
            5 => vec![
                [0., 0.],
                [4., 0.],
                [5., rng.range(1e-4, 5e-4)],
                [3., 0.02],
                [0., 2.],
            ],
            6 => {
                let offset = if case.is_multiple_of(2) {
                    0.
                } else {
                    rng.range(1e-9, 1e-7)
                };
                vec![[0., 0.], [2., -offset], [4., 0.], [4., 2.], [0., 2.]]
            }
            7 => {
                holes.push(rectangle([1.5, 0.], [0.5, inner / 2.0]));
                rectangle([0.; 2], [2.; 2])
            }
            _ => vec![[0., 0.], [3., inner + 1.], [0., 2.], [2.5, 0.]],
        };
        (outer, holes)
    }

    fn check_profile(case: u64) {
        let mut rng = Random::new(case);
        let (mut outer, mut holes) = sketch(case, &mut rng);
        let scale = [rng.range(0.2, 2.0), rng.range(0.2, 2.0)];
        let offset = [rng.range(-2.0, 2.0), rng.range(-2.0, 2.0)];
        for point in outer.iter_mut().chain(holes.iter_mut().flatten()) {
            *point = std::array::from_fn(|a| point[a] * scale[a] + offset[a]);
        }
        for contour in std::iter::once(&mut outer).chain(&mut holes) {
            let start = rng.below(contour.len() as u64) as usize;
            contour.rotate_left(start);
        }
        for hole in &mut holes {
            hole.reverse();
        }
        let expected =
            signed_area(&outer).abs() - holes.iter().map(|h| signed_area(h).abs()).sum::<f64>();
        let profile = Profile2D::from_loops(outer, holes);
        if case % 9 >= 7 {
            assert_eq!(
                profile.unwrap_err().kind,
                ModelErrorKind::InvalidProfile,
                "profile seed {case}"
            );
            return;
        }
        let profile = profile.unwrap_or_else(|err| panic!("profile seed {case}: {err}"));
        let triangulated = profile
            .triangulate()
            .unwrap_or_else(|err| panic!("profile seed {case}: {err}"));
        let mut area = 0.0;
        for face in triangulated.triangles {
            let signed = signed_area(&face.map(|i| triangulated.positions[i]));
            assert!(
                signed > 0.0,
                "profile seed {case}: triangle signed area {signed}"
            );
            area += signed;
        }
        assert!(
            (area - expected).abs() < 1e-6,
            "profile seed {case}: area {area} != {expected}"
        );
        let height = rng.range(0.01, 3.0);
        let mesh = extrude_profile(&profile, height, None, None)
            .unwrap_or_else(|err| panic!("profile seed {case}: {err}"));
        let summary = mesh
            .validate_closed_manifold()
            .unwrap_or_else(|err| panic!("profile seed {case}: {err}"));
        assert!(
            (summary.signed_volume - expected * height).abs() < 1e-6,
            "profile seed {case}: {summary:?}"
        );
        // An almost straight corner can fit a large radius with a small setback.
        for result in [
            profile.clone().fillet_corner(0, 1e18, 6),
            profile.clone().chamfer_corner(0, 1e18),
        ] {
            assert!(
                matches!(
                    result.unwrap_err().kind,
                    ModelErrorKind::InvalidProfile | ModelErrorKind::InvalidBevel
                ),
                "profile seed {case}"
            );
        }
    }

    #[test]
    fn randomized_profiles_conserve_area_and_extrude_closed() {
        for case in 0..162 {
            check_profile(case);
        }
    }

    #[test]
    fn profile_seed_4_preserves_aligned_hole_bridges() {
        check_profile(4);
    }

    #[test]
    fn hostile_world_scales_and_invalid_affines() {
        let budget = ModelBudget::default();
        let precision = CompileOptions {
            validate_f32_export_precision: true,
            ..Default::default()
        };
        for side in [1e-5_f64, 1e4] {
            let mesh = make_box([side; 3]).unwrap();
            let volume = mesh.validate_closed_manifold().unwrap().signed_volume;
            assert!((volume / side.powi(3) - 1.0).abs() < 1e-12);
            let recipe = RecipeBuilder::new()
                .box_part("box", [side; 3])
                .root(InstanceNode::new("box"))
                .build()
                .unwrap();
            compile(&recipe, &budget, &precision)
                .unwrap()
                .scene
                .validate()
                .unwrap();
        }
        for (transform, kind) in [
            (
                TransformDef {
                    translate: [1e7, 0., 0.],
                    ..Default::default()
                },
                ModelErrorKind::PrecisionCollapse,
            ),
            (
                TransformDef {
                    scale: [0., 1., 1.],
                    ..Default::default()
                },
                ModelErrorKind::SingularTransform,
            ),
        ] {
            let recipe = RecipeBuilder::new()
                .box_part("box", [0.5; 3])
                .define(
                    "hostile",
                    NodeDef::Transform {
                        source: "box".into(),
                        transform,
                    },
                )
                .root(InstanceNode::new("hostile"))
                .build()
                .unwrap();
            let error = compile(&recipe, &budget, &precision).unwrap_err();
            assert_eq!(error.kind, kind, "{error}");
        }
        let singular_shear = [
            [1., 2., 0., 0.],
            [0., 0., 0., 0.],
            [0., 0., 1., 0.],
            [0., 0., 0., 1.],
        ];
        assert_eq!(
            invert_affine(&singular_shear).unwrap_err().kind,
            ModelErrorKind::SingularTransform
        );
    }

    #[test]
    fn hostile_json_is_rejected_before_building_geometry() {
        let json = |size| {
            format!(
                r#"{{"schema_version":1,"defs":{{"box":{{"op":"box","size":[1,{size},1]}}}},"roots":[{{"source":"box"}}]}}"#
            )
        };
        let budget = ModelBudget::default();
        for input in [
            json("NaN"),
            json("Infinity"),
            json("-1e999"),
            r#"{"schema_version":1,"roots":[{"source":"a","extra":true}]}"#.into(),
        ] {
            assert_eq!(
                Recipe::from_json_bounded(input.as_bytes(), &budget)
                    .unwrap_err()
                    .kind,
                ModelErrorKind::InvalidRecipe,
                "{input}"
            );
        }
        for duplicate in [
            r#"{"schema_version":1,"schema_version":1}"#,
            r#"{"schema_version":1,"defs":{"a":{"op":"box","size":[1,1,1]},"a":{"op":"sphere","radius":1,"segments_u":8,"segments_v":4}}}"#,
        ] {
            assert_eq!(
                Recipe::from_json_bounded(duplicate.as_bytes(), &budget)
                    .unwrap_err()
                    .kind,
                ModelErrorKind::DuplicateName,
                "{duplicate}"
            );
        }
    }

    #[test]
    fn thirty_two_level_diamond_queries_and_budgets_stay_bounded() {
        let mut builder = RecipeBuilder::new().box_part("box", [1.; 3]);
        let mut previous = "box".to_owned();
        for depth in 0..32 {
            let next = format!("diamond-{depth}");
            builder = builder.define(
                &next,
                NodeDef::Group {
                    children: vec![InstanceNode::new(&previous); 2],
                },
            );
            previous = next;
        }
        let mut recipe = builder
            .define(
                "attach",
                NodeDef::AttachSocket {
                    target: previous.clone(),
                    target_socket: SocketRef::Named("missing-pin".into()),
                    child: "box".into(),
                    child_socket: SocketRef::Anchor(BuiltInAnchor::Center),
                },
            )
            .root(InstanceNode::new("attach"))
            .build()
            .unwrap();
        let options = CompileOptions::default();
        let budget = ModelBudget::default();
        let missing = compile(&recipe, &budget, &options).unwrap_err();
        assert_eq!(missing.kind, ModelErrorKind::MissingSocket, "{missing}");
        assert!(missing.message.contains("missing-pin"));
        recipe.roots = vec![InstanceNode::new(previous)];
        for (limited, resource) in [
            (
                ModelBudget {
                    max_instances: 256,
                    ..budget.clone()
                },
                "instances",
            ),
            (
                ModelBudget {
                    max_memory_bytes: 128,
                    ..budget.clone()
                },
                "memory",
            ),
            (
                ModelBudget {
                    max_nodes: 16,
                    ..budget
                },
                "nodes",
            ),
        ] {
            let error = compile(&recipe, &limited, &options).unwrap_err();
            assert_eq!(error.kind, ModelErrorKind::BudgetExceeded, "{error}");
            assert!(
                error.message.contains(resource),
                "expected {resource}: {error}"
            );
        }
    }

    fn pin(name: &str, origin: [f64; 3]) -> Socket {
        Socket {
            name: name.into(),
            origin,
            up: [0., 1., 0.],
            forward: [0., 0., 1.],
        }
    }

    #[test]
    fn rotated_grounding_of_nested_socket_and_stack_assemblies() {
        let shapes = [
            NodeDef::Sphere {
                radius: 0.9,
                segments_u: 14,
                segments_v: 8,
            },
            NodeDef::Cylinder {
                radius_bottom: 0.75,
                radius_top: 0.4,
                height: 1.1,
                segments: 13,
            },
            NodeDef::Torus {
                major_radius: 0.8,
                minor_radius: 0.26,
                major_segments: 13,
                minor_segments: 9,
            },
        ];
        for case in 0..12 {
            let mut rng = Random::new(case);
            let mut builder = RecipeBuilder::new();
            for (i, shape) in shapes.iter().cloned().enumerate() {
                builder = builder.define(format!("shape-{i}"), shape).define(
                    format!("tilted-{i}"),
                    NodeDef::Transform {
                        source: format!("shape-{i}"),
                        transform: TransformDef {
                            rotate_deg: std::array::from_fn(|_| rng.range(-72., 72.)),
                            ..Default::default()
                        },
                    },
                );
            }
            let mut previous = format!("tilted-{}", case % 3);
            for level in 0..8 {
                let socket_name = format!("socket-{level}");
                let target = format!("target-{level}");
                let next = format!("assembly-{level}");
                let child = format!("tilted-{}", (case + level + 1) % 3);
                builder = builder.define(
                    &target,
                    NodeDef::DefineSockets {
                        source: previous,
                        sockets: vec![pin(&socket_name, [level as f64 / 3., 2., 0.])],
                    },
                );
                let node = if level % 3 != 1 {
                    NodeDef::AttachSocket {
                        target,
                        target_socket: SocketRef::Named(socket_name),
                        child,
                        child_socket: SocketRef::Anchor(BuiltInAnchor::Center),
                    }
                } else {
                    NodeDef::PlaceOnTop {
                        target,
                        child,
                        gap: 0.2,
                    }
                };
                builder = builder.define(&next, node);
                previous = next;
            }
            let recipe = builder
                .root(
                    InstanceNode::new(previous)
                        .transformed(TransformDef {
                            rotate_deg: std::array::from_fn(|_| rng.range(-180., 180.)),
                            ..Default::default()
                        })
                        .grounded(),
                )
                .build()
                .unwrap();
            let compiled = compile(&recipe, &ModelBudget::default(), &CompileOptions::default())
                .unwrap_or_else(|err| panic!("assembly seed {case}: {err}"));
            compiled.scene.validate().unwrap();
            let worlds = compiled.scene.compute_world_transforms();
            let mut min_y = f64::INFINITY;
            let mut placements = 0;
            for placed in compiled.scene.placements(&worlds) {
                placements += 1;
                let matrix = core_affine_to_row_major(placed.transform);
                for primitive in &compiled.scene[placed.mesh].primitives {
                    for i in 0..primitive.positions.len() {
                        min_y =
                            min_y.min(transform_point(&matrix, primitive.positions.get_f64(i))[1]);
                    }
                }
            }
            assert_eq!(placements, 9);
            assert_eq!(compiled.sockets.len(), 8);
            assert!(min_y.abs() < 1e-5, "assembly seed {case}: min_y {min_y}");
        }
    }

    #[cfg(feature = "csg")]
    mod csg {
        use std::collections::{BTreeMap, BTreeSet};

        use baozi_core::{AttributeDomain, Scene, TexcoordValues};
        use baozi_model::math::{cross, dot, sub};

        use super::*;
        use crate::csg_recipes::{MATERIALS, randomized_recipe};

        type Vertex = [i64; 3];

        fn assert_solid(scene: &Scene, case: u64) -> (usize, usize) {
            scene
                .validate()
                .unwrap_or_else(|err| panic!("CSG seed {case}: {err}"));
            let (mut vertices, mut triangles, mut curved) = (0, 0, 0);
            let mut edges = BTreeMap::<(Vertex, Vertex), (u32, i32)>::new();
            let mut volume_six = 0.0;
            let mut materials = BTreeSet::new();
            for primitive in scene.meshes.iter().flat_map(|mesh| &mesh.primitives) {
                vertices += primitive.positions.len();
                for i in 0..primitive.positions.len() {
                    assert!(
                        primitive
                            .positions
                            .get_f64(i)
                            .into_iter()
                            .all(f64::is_finite),
                        "CSG seed {case}"
                    );
                }
                let normals = primitive.normals.as_ref().expect("CSG emits normals");
                assert!(
                    normals.values.iter().flatten().all(|n| n.is_finite()),
                    "CSG seed {case}"
                );
                let material = primitive
                    .material
                    .and_then(|id| scene.materials.get(id.index()))
                    .and_then(|m| m.name.as_deref());
                let name = material
                    .filter(|name| MATERIALS.contains(name))
                    .unwrap_or_else(|| panic!("CSG seed {case}: unexpected material {material:?}"));
                materials.insert(name);
                let uv = &primitive.texcoords[0];
                let TexcoordValues::Vec2(uvs) = &uv.values else {
                    panic!("expected UV pairs")
                };
                assert!(
                    uvs.iter().flatten().all(|u| u.is_finite()),
                    "CSG seed {case}"
                );
                let indices = primitive
                    .indices
                    .as_ref()
                    .expect("CSG emits indexed triangles");
                let (faces, remainder) = indices.as_chunks::<3>();
                assert!(remainder.is_empty(), "CSG seed {case}: incomplete triangle");
                for (face, triangle) in faces.iter().enumerate() {
                    triangles += 1;
                    let indices = triangle.map(|i| i as usize);
                    let p = indices.map(|i| primitive.positions.get_f64(i));
                    let quantized = p.map(|point| point.map(|coord| (coord * 1e9).round() as i64));
                    let area = cross(sub(p[1], p[0]), sub(p[2], p[0]));
                    assert!(
                        dot(area, area) > 0.0,
                        "CSG seed {case}: degenerate triangle {p:?}"
                    );
                    for (corner, index) in indices.into_iter().enumerate() {
                        let normal = normals.values[match normals.domain {
                            AttributeDomain::Corner => face * 3 + corner,
                            AttributeDomain::Vertex => index,
                            AttributeDomain::Face => face,
                            other => panic!("unexpected normal domain {other:?}"),
                        }]
                        .map(f64::from);
                        assert!(
                            (dot(normal, normal) - 1.0).abs() < 1e-5,
                            "CSG seed {case}: non-unit normal {normal:?}"
                        );
                        assert!(
                            dot(area, normal) > 0.0,
                            "CSG seed {case}: backfacing normal {normal:?} at {p:?}"
                        );
                    }
                    volume_six += dot(p[0], cross(p[1], p[2]));
                    for corner in 0..3 {
                        let from = quantized[corner];
                        let to = quantized[(corner + 1) % 3];
                        assert_ne!(
                            from, to,
                            "CSG seed {case}: quantization collapsed edge {p:?}"
                        );
                        let (count, direction) = if from < to {
                            edges.entry((from, to)).or_default()
                        } else {
                            edges.entry((to, from)).or_default()
                        };
                        *count += 1;
                        *direction += if from < to { 1 } else { -1 };
                    }
                    if name == MATERIALS[2] {
                        curved += 1;
                        let us = std::array::from_fn::<_, 3, _>(|i| {
                            uvs[match uv.domain {
                                AttributeDomain::Corner => face * 3 + i,
                                AttributeDomain::Vertex => indices[i],
                                other => panic!("unexpected UV domain {other:?}"),
                            }][0]
                        });
                        for i in 0..3 {
                            assert!(
                                (us[i] - us[(i + 1) % 3]).abs() <= 0.55,
                                "CSG seed {case}: UV seam {us:?} at {p:?}"
                            );
                        }
                    }
                }
            }
            assert!(
                triangles > 0 && materials.len() >= 2,
                "CSG seed {case}: {materials:?}, {triangles} triangles"
            );
            if !case.is_multiple_of(5) {
                assert!(curved > 0, "CSG seed {case}: missing curved faces");
            }
            for (edge, incidences) in edges {
                assert_eq!(
                    incidences,
                    (2, 0),
                    "CSG seed {case}: half-edges for {edge:?}"
                );
            }
            assert!(
                volume_six.is_finite() && volume_six > 0.0,
                "CSG seed {case}: signed volume {}",
                volume_six / 6.0
            );
            (vertices, triangles)
        }

        fn check_case(case: u64) {
            let recipe = randomized_recipe(case);
            let budget = ModelBudget::default();
            let options = CompileOptions::default();
            let build = || {
                compile(&recipe, &budget, &options)
                    .unwrap_or_else(|err| panic!("CSG seed {case}: {err}"))
            };
            let first = build();
            let first_counts = assert_solid(&first.scene, case);
            let second = build();
            assert_eq!(first.recipe_digest, second.recipe_digest, "CSG seed {case}");
            assert_eq!(first.build_key, second.build_key, "CSG seed {case}");
            assert_eq!(
                first_counts,
                assert_solid(&second.scene, case),
                "CSG seed {case}"
            );
        }

        #[test]
        fn csg_seeds_36_120_and_178_keep_corner_normals_in_the_face_hemisphere() {
            for case in [36, 120, 178] {
                check_case(case);
            }
        }

        macro_rules! check_cases {
            ($name:ident, $seeds:expr) => {
                #[test]
                fn $name() {
                    for case in $seeds {
                        check_case(case);
                    }
                }
            };
        }

        check_cases!(randomized_boolean_chains_seeds_0_to_55, 0..56);
        check_cases!(randomized_boolean_chains_seeds_56_to_111, 56..112);
        check_cases!(randomized_boolean_chains_seeds_112_to_167, 112..168);
        check_cases!(randomized_boolean_chains_seeds_168_to_223, 168..224);
    }
}
