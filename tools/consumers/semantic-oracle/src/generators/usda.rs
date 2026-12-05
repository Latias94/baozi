//! An authored USD stage with nested transforms and a masked point instancer.

use arbitrary::{Arbitrary, Unstructured};
use baozi::{ExportErrorKind, ExportMode, Exporter, ImportMode, Importer, Scene};
use baozi_core::{AlphaMode, Axis, BlendMode, SceneSpace, UvOrigin};

use crate::{
    CornerTruth, Coverage, FaceMaterialTruth, InstanceGroundTruth, OrientedFaceTruth,
    SemanticGroundTruth, StructuredCase, assert_export_losses, verify_glb_roundtrip,
};

const STAGE_SHIFT: [f64; 3] = [3.0, -7.0, 11.0];
const FRAME_SHIFT: [f64; 3] = [-4.0, 6.0, 2.0];
const FRAME_SCALE: [f64; 3] = [2.0, 3.0, 1.0];
const RIGHT_SHIFT: [f64; 3] = [-8.0, 2.0, 0.0];
const CROWD_SHIFT: [f64; 3] = [1.0, -2.0, 4.0];
const PROTOTYPE_SHIFT: [f64; 3] = [1.0, -1.0, 2.0];
const POSITIONS: [[f64; 3]; 3] = [[6.0, 2.0, 3.0], [14.0, -2.0, 4.0], [22.0, 3.0, -5.0]];
const SCALES: [[f64; 3]; 3] = [[1.0, 1.0, 1.0], [1.0, 2.0, 1.0], [2.0, 1.0, 1.0]];
const IDS: [i64; 3] = [4_294_967_299, -4_294_967_293, 4_294_967_301];
const UVS: [[f64; 2]; 4] = [[0.125, 0.25], [0.875, 0.125], [0.75, 0.875], [0.25, 0.625]];

struct Paint {
    name: &'static str,
    rgba: [f64; 4],
    metallic: f32,
    roughness: f32,
}

const COPPER: Paint = Paint {
    name: "Copper",
    rgba: [0.75, 0.375, 0.125, 1.0],
    metallic: 0.875,
    roughness: 0.25,
};
const ENAMEL: Paint = Paint {
    name: "Enamel",
    rgba: [0.125, 0.25, 0.75, 0.625],
    metallic: 0.125,
    roughness: 0.5,
};

/// A single-byte USDA case varying stage axes, units, geometry and the invisible ID.
#[derive(Debug)]
pub struct StructuredUsda {
    z_up: bool,
    units: f64,
    width: f64,
    height: f64,
    hidden: usize,
}

impl<'a> Arbitrary<'a> for StructuredUsda {
    fn arbitrary(input: &mut Unstructured<'a>) -> arbitrary::Result<Self> {
        Ok(Self::from_byte(input.bytes(1)?[0]))
    }

    fn size_hint(_: usize) -> (usize, Option<usize>) {
        (1, Some(1))
    }
}

impl StructuredCase for StructuredUsda {
    fn verify(&self) -> Coverage {
        let scene = import(&self.source());
        let truth = self.truth();
        truth.verify(&scene).expect("authored USDA semantics");
        self.verify_space(&scene);
        verify_paint(&scene);
        assert_eq!(scene.meshes.len(), 2);
        assert_eq!(scene.mesh_instances.len(), 2);
        let batches: Vec<_> = scene
            .mesh_instances
            .iter()
            .filter_map(|instance| instance.instance_transforms.as_ref())
            .map(Vec::len)
            .collect();
        assert_eq!(batches, [2], "PointInstancer must mask exactly one ID");

        let strict = Exporter::default().with_mode(ExportMode::Strict);
        let error = strict.export_to_bytes("expanded.usda", &scene).unwrap_err();
        assert!(
            matches!(
                error.kind(),
                ExportErrorKind::UnsupportedFeature {
                    code: "usd.instancing",
                    ..
                }
            ),
            "{error}"
        );
        let (bytes, report) = strict
            .with_mode(ExportMode::Lenient)
            .export_to_bytes("expanded.usda", &scene)
            .expect("Lenient USD instance expansion");
        assert_export_losses(&report, &["usd.instancing"]);
        let restored = import(&bytes);
        assert_eq!(restored.meshes.len(), 3);
        assert_eq!(restored.mesh_instances.len(), 3);
        assert!(
            restored
                .mesh_instances
                .iter()
                .all(|instance| instance.instance_transforms.is_none())
        );
        self.verify_space(&restored);
        truth.verify(&restored).expect("expanded USDA semantics");
        verify_paint(&restored);

        verify_paint(&verify_glb_roundtrip(&scene, &truth));
        Coverage {
            point_instancer: 1,
            ..Coverage::default()
        }
    }
}

impl StructuredUsda {
    fn from_byte(bits: u8) -> Self {
        Self {
            z_up: bits & 1 != 0,
            units: [0.01, 0.1, 1.0][usize::from((bits >> 1) & 3) % 3],
            width: f64::from(2 + ((bits >> 3) & 3)),
            height: f64::from(2 + ((bits >> 5) & 1)),
            hidden: usize::from(bits >> 6) % IDS.len(),
        }
    }

    fn points(&self) -> [[f64; 3]; 4] {
        [
            [0.0; 3],
            [self.width, 0.0, 0.0],
            [self.width, self.height, 0.0],
            [0.0, self.height, 0.0],
        ]
    }

    fn source(&self) -> Vec<u8> {
        let axis = if self.z_up { 'Z' } else { 'Y' };
        let copper = material(&COPPER);
        let enamel = material(&ENAMEL);
        let right = self.mesh("Right", false, RIGHT_SHIFT, &COPPER);
        let left = self.mesh("Left", true, PROTOTYPE_SHIFT, &ENAMEL);
        let stage_shift = tuple(STAGE_SHIFT);
        let frame_shift = tuple(FRAME_SHIFT);
        let frame_scale = tuple(FRAME_SCALE);
        let crowd_shift = tuple(CROWD_SHIFT);
        let ids = IDS.map(|id| id.to_string()).join(", ");
        let hidden = IDS[self.hidden];
        let positions = POSITIONS.map(tuple).join(", ");
        let scales = SCALES.map(tuple).join(", ");
        let units = self.units;
        format!(
            r#"#usda 1.0
(
    defaultPrim = "Stage"
    metersPerUnit = {units}
    upAxis = "{axis}"
)
def Xform "Stage" {{
    double3 xformOp:translate = {stage_shift}
    uniform token[] xformOpOrder = ["xformOp:translate"]
    {copper}
    {enamel}
    def Xform "Frame" {{
        float3 xformOp:scale = {frame_scale}
        double3 xformOp:translate = {frame_shift}
        uniform token[] xformOpOrder = ["xformOp:translate", "xformOp:scale"]
        {right}
        def PointInstancer "Crowd" {{
            double3 xformOp:translate = {crowd_shift}
            uniform token[] xformOpOrder = ["xformOp:translate"]
            rel prototypes = [</Stage/Frame/Crowd/Prototypes/Left>]
            int[] protoIndices = [0, 0, 0]
            int64[] ids = [{ids}]
            int64[] invisibleIds = [{hidden}]
            point3f[] positions = [{positions}]
            float3[] scales = [{scales}]
            over "Prototypes" {{
                {left}
            }}
        }}
    }}
}}
"#
        )
        .into_bytes()
    }

    fn mesh(&self, name: &str, left_handed: bool, shift: [f64; 3], paint: &Paint) -> String {
        let (orientation, corners) = if left_handed {
            ("leftHanded", [0, 3, 2, 1])
        } else {
            ("rightHanded", [0, 1, 2, 3])
        };
        let indices = corners.map(|corner| corner.to_string()).join(", ");
        let uvs = corners.map(|corner| tuple(UVS[corner])).join(", ");
        let points = self.points().map(tuple).join(", ");
        let shift = tuple(shift);
        let paint = paint.name;
        format!(
            r#"def Mesh "{name}" (prepend apiSchemas = ["MaterialBindingAPI"]) {{
    double3 xformOp:translate = {shift}
    uniform token[] xformOpOrder = ["xformOp:translate"]
    uniform token subdivisionScheme = "none"
    uniform token orientation = "{orientation}"
    point3f[] points = [{points}]
    int[] faceVertexCounts = [4]
    int[] faceVertexIndices = [{indices}]
    texCoord2f[] primvars:st = [{uvs}] (interpolation = "faceVarying")
    rel material:binding = </Stage/{paint}>
}}"#
        )
    }

    fn truth(&self) -> SemanticGroundTruth {
        let face = |paint: &Paint, local: &dyn Fn([f64; 3]) -> [f64; 3]| {
            let corners = self
                .points()
                .into_iter()
                .zip(UVS)
                .map(|(point, [source_u, source_v])| {
                    let [world_x, world_y, world_z] = add(
                        STAGE_SHIFT,
                        add(FRAME_SHIFT, multiply(FRAME_SCALE, local(point))),
                    );
                    let axes = if self.z_up {
                        [world_x, world_z, -world_y]
                    } else {
                        [world_x, world_y, world_z]
                    };
                    CornerTruth {
                        position_m: axes.map(|coordinate| coordinate * self.units),
                        uv0: Some([source_u, 1.0 - source_v]),
                        normal: Some(if self.z_up {
                            [0.0, 1.0, 0.0]
                        } else {
                            [0.0, 0.0, 1.0]
                        }),
                        ..CornerTruth::default()
                    }
                })
                .collect();
            InstanceGroundTruth::from_faces(vec![OrientedFaceTruth {
                corners,
                material: Some(FaceMaterialTruth {
                    base_color: paint.rgba,
                    metallic_roughness: [paint.metallic, paint.roughness].map(f64::from),
                    alpha_mode: if paint.rgba[3] == 1.0 {
                        AlphaMode::Opaque
                    } else {
                        AlphaMode::Blend(BlendMode::Alpha)
                    },
                    texture_slots: Vec::new(),
                }),
            }])
        };
        let mut instances = vec![face(&COPPER, &|point| add(RIGHT_SHIFT, point))];
        for (index, (translation, scale)) in POSITIONS.into_iter().zip(SCALES).enumerate() {
            if index != self.hidden {
                instances.push(face(&ENAMEL, &|point| {
                    add(
                        CROWD_SHIFT,
                        add(translation, multiply(scale, add(PROTOTYPE_SHIFT, point))),
                    )
                }));
            }
        }
        let mut truth = SemanticGroundTruth::new(instances);
        truth.expected_loss_codes.push("gltf.polygon_triangulation");
        if self.units != 1.0 {
            truth.expected_loss_codes.push("gltf.unit_scale");
        }
        truth
    }

    fn verify_space(&self, scene: &Scene) {
        let (up, front) = if self.z_up {
            (Axis::PosZ, Axis::NegY)
        } else {
            (Axis::PosY, Axis::PosZ)
        };
        assert_eq!(
            scene.space,
            SceneSpace {
                up_axis: Some(up),
                front_axis: Some(front),
                unit_scale_to_meters: Some(self.units),
                uv_origin: Some(UvOrigin::BottomLeft),
                ..SceneSpace::GLTF
            }
        );
    }
}

fn import(bytes: &[u8]) -> Scene {
    let report = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("structured.usda", bytes)
        .expect("strict structured USDA import");
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    report.scene
}

fn material(paint: &Paint) -> String {
    let Paint {
        name,
        rgba: [red, green, blue, opacity],
        metallic,
        roughness,
    } = paint;
    format!(
        r#"def Material "{name}" {{
    token outputs:surface.connect = </Stage/{name}/Preview.outputs:surface>
    def Shader "Preview" {{
        uniform token info:id = "UsdPreviewSurface"
        color3f inputs:diffuseColor = ({red}, {green}, {blue})
        float inputs:metallic = {metallic}
        float inputs:roughness = {roughness}
        float inputs:opacity = {opacity}
        token inputs:opacityMode = "presence"
        token outputs:surface
    }}
}}"#
    )
}

fn verify_paint(scene: &Scene) {
    assert_eq!(scene.materials.len(), 2, "expected two bound paints");
    for paint in [COPPER, ENAMEL] {
        let (material, pbr) = scene
            .materials
            .iter()
            .filter_map(|material| Some((material, material.pbr_metallic_roughness?)))
            .find(|(_, pbr)| pbr.base_color.map(f64::from) == paint.rgba)
            .unwrap_or_else(|| panic!("missing preview-surface paint {}", paint.name));
        assert_eq!(pbr.metallic, paint.metallic, "{}", paint.name);
        assert_eq!(pbr.roughness, paint.roughness, "{}", paint.name);
        let alpha = if paint.rgba[3] == 1.0 {
            AlphaMode::Opaque
        } else {
            AlphaMode::Blend(BlendMode::Alpha)
        };
        assert_eq!(material.alpha_mode, alpha, "{}", paint.name);
    }
}

fn tuple<const N: usize>(values: [f64; N]) -> String {
    format!("({})", values.map(|value| value.to_string()).join(", "))
}

fn add(lhs: [f64; 3], rhs: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|axis| lhs[axis] + rhs[axis])
}

fn multiply(lhs: [f64; 3], rhs: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|axis| lhs[axis] * rhs[axis])
}

pub(crate) fn cohort_scene() -> Scene {
    import(&StructuredUsda::from_byte(1).source())
}
