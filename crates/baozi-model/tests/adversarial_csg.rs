#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Deterministic stress cases for the recipe compiler and profile geometry.

#[cfg(feature = "csg")]
mod csg_recipes {
    use baozi_model::csg::BooleanOp;
    use baozi_model::material::MaterialDef;
    use baozi_model::profile::Profile2D;
    use baozi_model::recipe::{InstanceNode, MirrorAxis, NodeDef, TransformDef};
    use baozi_model::selector::FaceSelector;
    use baozi_model::{Recipe, RecipeBuilder};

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
                    circumscribed: false,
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
                        top_fillet_m: None,
                        bottom_fillet_m: None,
                        fillet_segments: None,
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

#[path = "adversarial_csg/properties.rs"]
mod properties;
