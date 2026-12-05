use std::collections::BTreeMap;

use baozi::Scene;
use baozi::model::csg::{BooleanOp, CsgControl};
use baozi::model::external::NoopAssetResolver;
use baozi::model::material::MaterialDef;
use baozi::model::ops::{Axis, DeformKind, ShellDirection};
use baozi::model::profile::Profile2D;
use baozi::model::recipe::{InstanceNode, NodeDef, ParamValue, TransformDef};
use baozi::model::selector::{EdgeSelector, FaceSelector, SelectorAssertion};
use baozi::model::socket::Socket;
use baozi::model::{
    CompileOptions, CompiledModel, LoftSection, ModelBudget, Path3D, Recipe, RecipeBuilder,
    compile_recipe,
};
use baozi_eval::quality::analyze_scene_quality;
use serde_json::json;

pub(super) const MATERIALS: [(&str, [f32; 4]); 3] = [
    ("blue_body", [0.0, 0.0, 1.0, 1.0]),
    ("red_foot", [1.0, 0.0, 0.0, 1.0]),
    ("yellow_cut", [1.0, 1.0, 0.0, 1.0]),
];
const BODY_DEPTH: f64 = 3.0;
const BODY_HEIGHT: f64 = 2.5;
const FOOT_WIDTH: f64 = 1.5;
const FOOT_DEPTH: f64 = 1.125;
const FOOT_PROJECTION: f64 = 0.75;
const CUTTER: [f64; 3] = [1.5, 1.25, 0.75];
const CUTTER_CENTER_YZ: [f64; 2] = [1.75, -0.125];
const LOCAL_OFFSET: [f64; 3] = [0.25, 0.125, 0.5];
const ROOT_OFFSET: [f64; 3] = [1.5, 0.5, -1.25];
const UP: [f64; 3] = [0.0, 1.0, 0.0];
const POSITION_TOLERANCE: f64 = 3e-6;

pub(super) struct Part {
    half_width: f64,
    thickness: f64,
    bevel_steps: i64,
    taper: [f64; 2],
    turn: f64,
}

impl Part {
    pub(super) fn from_selector(selector: u8) -> Self {
        Self {
            half_width: 2.0 + f64::from(selector & 3) / 8.0,
            thickness: (5.0 + f64::from((selector >> 2) & 3)) / 16.0,
            bevel_steps: 4 + i64::from((selector >> 4) & 3),
            taper: if selector & 64 == 0 {
                [0.75, 0.875]
            } else {
                [0.875, 0.75]
            },
            turn: if selector & 128 == 0 { 1.0 } else { -1.0 },
        }
    }

    fn bevel(&self) -> f64 {
        self.bevel_steps as f64 / 64.0
    }

    pub(super) fn compile(&self) -> Scene {
        let budget = ModelBudget::default();
        let literal = self.literal();
        let resolved = self.resolve(&literal, &budget);
        let digest = literal.digest().expect("literal recipe digest");
        assert_eq!(
            resolved
                .to_canonical_json()
                .expect("resolved Recipe v1 JSON"),
            literal.to_canonical_json().expect("literal Recipe v1 JSON")
        );
        assert_eq!(resolved.digest().expect("resolved recipe digest"), digest);
        let reference = compile(&literal, &budget);
        let compiled = compile(&resolved, &budget);
        assert_eq!(compiled.recipe_digest, digest);
        assert_eq!(compiled.recipe_digest, reference.recipe_digest);
        assert_eq!(compiled.build_key, reference.build_key);
        assert_eq!(compiled.scene, reference.scene);
        assert_eq!(compiled.stats.usage.csg_ops, 2);
        assert!(compiled.stats.boolean_seam_edge_count > 0);
        assert!(
            compiled.diagnostics.is_empty(),
            "{:?}",
            compiled.diagnostics
        );
        self.verify_sockets(&compiled);
        compiled.scene
    }

    fn literal(&self) -> Recipe {
        let mut sweep = Path3D::polyline(vec![[0.0; 3], [0.0, BODY_HEIGHT, 0.0]], false).unwrap();
        sweep.up_hint = Some([1.0, 0.0, 0.0]);
        let foot = Profile2D::rect(FOOT_WIDTH, FOOT_DEPTH).unwrap();
        let sections = [0.0, 1.0].map(|height| LoftSection {
            profile: foot.clone(),
            transform: translation([0.0, height, 0.0]),
            seam_index: Some(0),
        });
        let mut builder = RecipeBuilder::new().named("procedural_tray");
        for (name, base_color) in MATERIALS {
            builder = builder.material(
                name,
                MaterialDef {
                    base_color,
                    ..MaterialDef::default()
                },
            );
        }
        builder
            .sweep(
                "sweep",
                Profile2D::rect(self.half_width * 2.0, BODY_DEPTH).unwrap(),
                sweep,
                None,
            )
            .shell(
                "shell",
                "sweep",
                self.thickness,
                ShellDirection::Inward,
                Some(FaceSelector::Facing {
                    dir: UP,
                    angle_tol_deg: 1.0,
                }),
                SelectorAssertion::ExactCount(2),
            )
            .define("body", paint("shell", MATERIALS[0].0))
            .loft("loft", sections.to_vec(), false, Some(4))
            .deform(
                "deform",
                "loft",
                DeformKind::Taper {
                    axis: Axis::Y,
                    scale_start: [1.0; 2],
                    scale_end: self.taper,
                },
                None,
            )
            .define("foot_material", paint("deform", MATERIALS[1].0))
            .define(
                "foot",
                translated("foot_material", [0.375, -FOOT_PROJECTION, 0.25]),
            )
            .box_part("cutter_stock", CUTTER)
            .bevel_edges(
                "bevel",
                "cutter_stock",
                EdgeSelector::All,
                self.bevel(),
                1,
                SelectorAssertion::ExactCount(12),
            )
            .define("cutter_material", paint("bevel", MATERIALS[2].0))
            .define(
                "cutter",
                translated(
                    "cutter_material",
                    [
                        self.half_width + 0.0625,
                        CUTTER_CENTER_YZ[0],
                        CUTTER_CENTER_YZ[1],
                    ],
                ),
            )
            .define("with_foot", boolean(BooleanOp::Union, "body", "foot"))
            .define(
                "drilled",
                boolean(BooleanOp::Difference, "with_foot", "cutter"),
            )
            .define(
                "with_sockets",
                NodeDef::DefineSockets {
                    source: "drilled".into(),
                    sockets: vec![
                        socket("lid", [0.25, BODY_HEIGHT, -0.5], [0.0, 0.0, 1.0]),
                        socket("mount", [-0.75, 0.25, 0.125], [1.0, 0.0, 0.0]),
                    ],
                },
            )
            .define("shifted", translated("with_sockets", LOCAL_OFFSET))
            .root(
                InstanceNode::new("shifted")
                    .named("tray")
                    .transformed(TransformDef {
                        translate: ROOT_OFFSET,
                        rotate_deg: [0.0, self.turn * 90.0, 0.0],
                        ..Default::default()
                    }),
            )
            .build()
            .expect("well-typed literal Recipe v1")
    }

    fn resolve(&self, literal: &Recipe, budget: &ModelBudget) -> Recipe {
        let mut template = serde_json::to_value(literal).expect("serialize literal Recipe v1");
        template["params"] = json!({
            "wall": {"type":"float", "default":0.3125, "min":0.3125, "max":0.5},
            "half_width": {"type":"float", "default":2.0, "min":2.0, "max":2.375},
            "bevel_steps": {"type":"int", "default":4, "min":4, "max":7},
            "single_segment": {"type":"int", "default":1}
        });
        for (path, expression) in [
            ("/defs/shell/thickness", json!({"$param":"wall"})),
            ("/defs/bevel/segments", json!({"$param":"single_segment"})),
            ("/defs/bevel/width", json!({"$expr":"bevel_steps / 64"})),
            (
                "/defs/cutter/transform/translate/0",
                json!({"$expr":"half_width + 0.0625"}),
            ),
        ] {
            *template.pointer_mut(path).expect("template parameter leaf") = expression;
        }
        for corner in [0, 3] {
            template["defs"]["sweep"]["profile"]["outer"][corner][0] =
                json!({"$expr":"-half_width"});
        }
        for corner in [1, 2] {
            template["defs"]["sweep"]["profile"]["outer"][corner][0] =
                json!({"$param":"half_width"});
        }
        Recipe::from_json_with_params(
            &serde_json::to_vec(&template).expect("serialize parameterized Recipe v1"),
            &BTreeMap::from([
                ("wall".into(), ParamValue::Float(self.thickness)),
                ("half_width".into(), ParamValue::Float(self.half_width)),
                ("bevel_steps".into(), ParamValue::Int(self.bevel_steps)),
            ]),
            budget,
        )
        .expect("resolve parameterized Recipe v1")
        .recipe
    }

    fn verify_sockets(&self, compiled: &CompiledModel) {
        assert_eq!(compiled.sockets.len(), 2);
        for (key, name, local, forward) in [
            (
                "tray/lid",
                "lid",
                [0.25, BODY_HEIGHT, -0.5],
                [self.turn, 0.0, 0.0],
            ),
            (
                "tray/mount",
                "mount",
                [-0.75, 0.25, 0.125],
                [0.0, 0.0, -self.turn],
            ),
        ] {
            let socket = &compiled.sockets[key];
            assert_eq!(socket.name, name);
            assert_point(socket.origin, self.world(local), 1e-10);
            assert_point(socket.up, UP, 1e-10);
            assert_point(socket.forward, forward, 1e-10);
        }
    }

    pub(super) fn verify_solid(&self, scene: &Scene) {
        assert_eq!(scene.space, baozi_core::SceneSpace::GLTF);
        let quality = analyze_scene_quality(scene).expect("recipe solid quality");
        assert!(quality.is_watertight, "{quality:?}");
        assert_eq!(quality.inconsistent_winding_edges, 0, "{quality:?}");
        let volume = self.expected_volume();
        assert!(
            (quality.signed_volume - volume).abs() <= 2e-5,
            "recipe volume: expected {volume}, got {}",
            quality.signed_volume
        );
        let (min, max) = scene.compute_bounds_f64().expect("nonempty recipe bounds");
        assert_point(
            min,
            self.world([
                self.turn * self.half_width,
                -FOOT_PROJECTION,
                -self.turn * BODY_DEPTH / 2.0,
            ]),
            POSITION_TOLERANCE,
        );
        assert_point(
            max,
            self.world([
                -self.turn * self.half_width,
                BODY_HEIGHT,
                self.turn * BODY_DEPTH / 2.0,
            ]),
            POSITION_TOLERANCE,
        );
        self.verify_face_materials(scene);
    }

    fn verify_face_materials(&self, scene: &Scene) {
        let worlds = scene.compute_world_transforms();
        let mut placements = scene.placements_with_unplaced(&worlds);
        let placement = placements.next().expect("one placed recipe solid");
        assert!(placements.next().is_none());
        let columns = placement.transform.to_cols_array_2d();
        for draw in &scene[placement.mesh].primitives {
            let material = draw.material.expect("recipe face material");
            let actual = scene[material].pbr_metallic_roughness.unwrap().base_color;
            for face in 0..draw.face_count() {
                let vertices = draw
                    .triangle_corners(face)
                    .expect("recipe triangle")
                    .map(|corner| draw.positions.get_f64(draw.vertex_index(corner)));
                let centroid: [f64; 3] = std::array::from_fn(|axis| {
                    vertices.iter().map(|point| point[axis]).sum::<f64>() / 3.0
                });
                let world = std::array::from_fn(|axis| {
                    f64::from(columns[3][axis])
                        + (0..3)
                            .map(|lane| f64::from(columns[lane][axis]) * centroid[lane])
                            .sum::<f64>()
                });
                let local = self.local(world);
                let [local_x, local_y, local_z] = local;
                let trim = local_x > self.half_width - self.thickness + POSITION_TOLERANCE
                    && local_x < self.half_width - POSITION_TOLERANCE
                    && (local_y - CUTTER_CENTER_YZ[0]).abs()
                        <= CUTTER[1] / 2.0 + POSITION_TOLERANCE
                    && (local_z - CUTTER_CENTER_YZ[1]).abs()
                        <= CUTTER[2] / 2.0 + POSITION_TOLERANCE;
                let (name, expected) = if local_y < -POSITION_TOLERANCE {
                    MATERIALS[1]
                } else if trim {
                    MATERIALS[2]
                } else {
                    MATERIALS[0]
                };
                assert_eq!(actual, expected, "face {face} at {local:?} needs {name}");
            }
        }
    }

    fn world(&self, [local_x, local_y, local_z]: [f64; 3]) -> [f64; 3] {
        [
            ROOT_OFFSET[0] + self.turn * (local_z + LOCAL_OFFSET[2]),
            ROOT_OFFSET[1] + local_y + LOCAL_OFFSET[1],
            ROOT_OFFSET[2] - self.turn * (local_x + LOCAL_OFFSET[0]),
        ]
    }

    fn local(&self, [world_x, world_y, world_z]: [f64; 3]) -> [f64; 3] {
        [
            (ROOT_OFFSET[2] - world_z) * self.turn - LOCAL_OFFSET[0],
            world_y - ROOT_OFFSET[1] - LOCAL_OFFSET[1],
            (world_x - ROOT_OFFSET[0]) * self.turn - LOCAL_OFFSET[2],
        ]
    }

    fn expected_volume(&self) -> f64 {
        let width = self.half_width * 2.0;
        let wall = self.thickness;
        let shell = width * BODY_HEIGHT * BODY_DEPTH
            - (width - 2.0 * wall) * (BODY_HEIGHT - wall) * (BODY_DEPTH - 2.0 * wall);
        let [dx, dz] = self.taper.map(|value| value - 1.0);
        let height = FOOT_PROJECTION;
        let foot = FOOT_WIDTH
            * FOOT_DEPTH
            * (height + (dx + dz) * height.powi(2) / 2.0 + dx * dz * height.powi(3) / 3.0);
        let hole = wall * (CUTTER[1] * CUTTER[2] - 2.0 * self.bevel().powi(2));
        shell + foot - hole
    }
}

fn compile(recipe: &Recipe, budget: &ModelBudget) -> CompiledModel {
    compile_recipe(
        recipe,
        budget,
        &CompileOptions {
            validate_f32_export_precision: true,
            ..Default::default()
        },
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .expect("compile structured Recipe v1")
}

fn translation(translate: [f64; 3]) -> TransformDef {
    TransformDef {
        translate,
        ..Default::default()
    }
}

fn translated(source: &str, offset: [f64; 3]) -> NodeDef {
    NodeDef::Transform {
        source: source.into(),
        transform: translation(offset),
    }
}

fn paint(source: &str, material: &str) -> NodeDef {
    NodeDef::PaintMaterial {
        source: source.into(),
        selector: FaceSelector::All,
        material: material.into(),
        assertion: SelectorAssertion::default(),
    }
}

fn boolean(op: BooleanOp, left: &str, right: &str) -> NodeDef {
    NodeDef::Boolean {
        op,
        left: left.into(),
        right: right.into(),
        engine: None,
    }
}

fn socket(name: &str, origin: [f64; 3], forward: [f64; 3]) -> Socket {
    Socket {
        name: name.into(),
        origin,
        up: UP,
        forward,
    }
}

fn assert_point(actual: [f64; 3], expected: [f64; 3], tolerance: f64) {
    assert!(
        actual
            .into_iter()
            .zip(expected)
            .all(|(actual, expected)| (actual - expected).abs() <= tolerance),
        "expected {expected:?}, got {actual:?}"
    );
}
