//! Bounded OBJ solids with independent corner index streams and MTL bindings.

use std::fmt::Write;

use arbitrary::{Arbitrary, Unstructured};
use baozi::formats::obj::ObjOptions;
use baozi::scene::{AttributeDomain, UvOrigin};
use baozi::{ImportError, ImportErrorKind, ImportMode, ImportReport, Importer, Scene, SceneSpace};

use crate::{
    CornerTruth, Coverage, InstanceGroundTruth, OrientedFaceTruth, SemanticGroundTruth,
    StructuredCase, read_asset, verify_glb_roundtrip,
};

const RING: [[f64; 2]; 5] = [[0.0, 0.0], [3.0, 0.0], [4.0, 2.0], [2.0, 4.0], [0.0, 2.0]];
const FACES: [(&[usize], usize); 8] = [
    (&[4, 3, 2, 1, 0], 0),
    (&[5, 6, 7, 8, 9], 1),
    (&[0, 1, 6], 2),
    (&[0, 6, 5], 2),
    (&[1, 2, 7, 6], 3),
    (&[2, 3, 8, 7], 4),
    (&[3, 4, 9, 8], 5),
    (&[4, 0, 5, 9], 6),
];
const NORMALS: [[f64; 3]; 7] = [
    [0.0, 0.0, -1.0],
    [0.0, 0.0, 1.0],
    [0.0, -1.0, 0.0],
    [2.0, -1.0, 0.0],
    [2.0, 2.0, 0.0],
    [-2.0, 2.0, 0.0],
    [-2.0, 0.0, 0.0],
];
const MATERIALS: [(&str, [f64; 4]); 2] = [
    ("amber", [0.75, 0.375, 0.1875, 0.875]),
    ("teal", [0.125, 0.625, 0.5, 0.625]),
];
const UV_COUNT: usize = 12;
const PARTIAL_UV: &str = "obj.partial_texcoord_channel";

/// A pentagonal prism with triangles, quads, pentagons, and per-corner UV seams.
#[derive(Clone, Copy, Debug)]
pub struct StructuredObj {
    selector: u8,
}

impl<'a> Arbitrary<'a> for StructuredObj {
    fn arbitrary(input: &mut Unstructured<'a>) -> arbitrary::Result<Self> {
        Ok(Self {
            selector: input.bytes(1)?[0],
        })
    }

    fn size_hint(_depth: usize) -> (usize, Option<usize>) {
        (1, Some(1))
    }
}

impl StructuredCase for StructuredObj {
    fn verify(&self) -> Coverage {
        let asset = ObjAsset::new(self.selector);
        let strict = asset.import(ImportMode::Strict);
        let report = if let Some(line) = asset.partial_uv_line {
            let error = strict.expect_err("Strict OBJ import must reject a partial UV stream");
            assert!(matches!(
                error.kind(),
                ImportErrorKind::InvalidData { message, location: Some(location) }
                    if message.contains("partial texture coordinate channel")
                        && location.line == Some(line)
            ));
            let recovered = asset
                .import(ImportMode::Lenient)
                .expect("Lenient OBJ import fills the missing corner UV");
            let [diagnostic] = recovered.diagnostics.as_slice() else {
                panic!("expected only {PARTIAL_UV}: {:?}", recovered.diagnostics);
            };
            assert_eq!(diagnostic.code, PARTIAL_UV);
            assert_eq!(diagnostic.location.as_ref().unwrap().line, Some(line));
            recovered
        } else {
            let report = strict.expect("structured OBJ with MTL");
            assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
            report
        };
        let scene = asset.verify_import(report);
        verify_glb_roundtrip(&scene, &asset.truth);
        Coverage::default()
    }
}

pub(crate) fn cohort_scene() -> Scene {
    let asset = ObjAsset::new(0);
    let report = asset
        .import(ImportMode::Strict)
        .expect("downstream OBJ with MTL");
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    asset.verify_import(report)
}

struct ObjAsset {
    geometry: String,
    materials: String,
    source_space: SceneSpace,
    partial_uv_line: Option<usize>,
    truth: SemanticGroundTruth,
}

impl ObjAsset {
    fn new(selector: u8) -> Self {
        let size = f64::from(1 + ((selector >> 2) & 3));
        let height = f64::from(2 + ((selector >> 4) & 3));
        let shift = f64::from(selector >> 6);
        let scale = if selector & 2 == 0 { 1.0_f64 } else { 0.01 };
        let source_space = SceneSpace {
            unit_scale_to_meters: Some(scale),
            uv_origin: Some(UvOrigin::BottomLeft),
            ..SceneSpace::GLTF
        };
        let points: [[f64; 3]; 10] = std::array::from_fn(|index| {
            let [x, y] = RING[index % RING.len()];
            let z = if index < RING.len() { 0.0 } else { height };
            [x * size + shift, y * size - 2.0, z + 1.0]
        });
        let uvs: [[f64; 2]; UV_COUNT] = std::array::from_fn(|index| {
            let phase = usize::from(selector >> 4);
            [
                (1 + (5 * index + phase) % 13) as f64 / 16.0,
                (1 + (7 * index + phase) % 15) as f64 / 16.0,
            ]
        });
        let mut geometry = String::from("mtllib oracle.mtl\no prism\n");
        for [x, y, z] in points {
            writeln!(geometry, "v {x} {y} {z}").unwrap();
        }
        for [u, v] in uvs {
            writeln!(geometry, "vt {u} {v}").unwrap();
        }
        for value in NORMALS {
            let [x, y, z] = unit(value);
            writeln!(geometry, "vn {x} {y} {z}").unwrap();
        }
        let mut materials = String::from("newmtl unused\nKd 0 0 1\nd 1\n");
        for (name, [red, green, blue, alpha]) in MATERIALS {
            writeln!(
                materials,
                "newmtl {name}\nKd {red} {green} {blue}\nd {alpha}"
            )
            .unwrap();
        }

        let mut faces = Vec::with_capacity(FACES.len());
        for (face, (vertices, normal)) in FACES.into_iter().enumerate() {
            let (name, rgba) = MATERIALS[(face + usize::from(selector >> 7)) % MATERIALS.len()];
            write!(geometry, "usemtl {name}\nf").unwrap();
            let mut corners = Vec::with_capacity(vertices.len());
            for (corner, &vertex) in vertices.iter().enumerate() {
                let uv_index = match (face, corner) {
                    (2, 0) => 10,
                    (3, 1) => 11,
                    _ => vertex,
                };
                let relative = (face + corner + usize::from(selector >> 6)).is_multiple_of(2);
                let v = obj_index(vertex, points.len(), relative);
                let vn = obj_index(normal, NORMALS.len(), relative);
                let [u, v_raw] = if selector & 1 != 0 && (face, corner) == (2, 1) {
                    write!(geometry, " {v}//{vn}").unwrap();
                    [0.0, 0.0]
                } else {
                    let vt = obj_index(uv_index, uvs.len(), relative);
                    write!(geometry, " {v}/{vt}/{vn}").unwrap();
                    uvs[uv_index]
                };
                corners.push(CornerTruth {
                    position_m: points[vertex].map(|value| value * scale),
                    uv0: Some([u, 1.0 - v_raw]),
                    ..Default::default()
                });
            }
            geometry.push('\n');
            faces.push(OrientedFaceTruth {
                corners,
                material_rgba: rgba,
            });
        }
        let partial_uv_line = geometry
            .lines()
            .position(|line| line.contains("//"))
            .map(|index| index + 1);
        let mut instance = InstanceGroundTruth::from_faces(faces);
        instance.signed_volume_m3 = Some(11.0 * size.powi(2) * height * scale.powi(3));
        let mut truth = SemanticGroundTruth::new(vec![instance]);
        truth.expected_loss_codes = vec![
            "gltf.polygon_triangulation",
            "gltf.shading_model",
            "gltf.shading_model",
        ];
        if scale != 1.0 {
            truth.expected_loss_codes.push("gltf.unit_scale");
        }
        Self {
            geometry,
            materials,
            source_space,
            partial_uv_line,
            truth,
        }
    }

    fn import(&self, mode: ImportMode) -> Result<ImportReport, ImportError> {
        let importer = Importer::default()
            .with_mode(mode)
            .with_option(ObjOptions::default().with_source_space(self.source_space));
        read_asset(
            &importer,
            "obj/prism.obj",
            self.geometry.as_bytes(),
            &[("oracle.mtl", self.materials.as_bytes())],
        )
    }

    fn verify_import(&self, report: ImportReport) -> Scene {
        assert_eq!(report.format.id, "obj");
        assert_eq!(report.loaded_assets().count(), 2);
        assert!(report.missing_assets().next().is_none());
        let scene = report.scene;
        assert_eq!(scene.space, self.source_space);
        assert_eq!(
            scene.materials.len(),
            2,
            "the unused MTL entry is not bound"
        );
        self.truth
            .verify(&scene)
            .expect("analytical OBJ import semantics");
        verify_normals(&scene);
        scene
    }
}

fn obj_index(index: usize, count: usize, relative: bool) -> isize {
    if relative {
        index as isize - count as isize
    } else {
        (index + 1) as isize
    }
}

fn verify_normals(scene: &Scene) {
    for primitive in scene.meshes.iter().flat_map(|mesh| &mesh.primitives) {
        let normals = primitive.normals.as_ref().expect("OBJ corner normals");
        assert_eq!(normals.domain, AttributeDomain::Corner);
        let mut start = 0;
        for face in 0..primitive.face_count() {
            let len = primitive
                .polygon_face_sizes
                .as_ref()
                .map_or(3, |sizes| sizes[face] as usize);
            let [first, second, third] = [start, start + 1, start + 2]
                .map(|corner| primitive.positions.get_f64(primitive.vertex_index(corner)));
            let [ax, ay, az] = std::array::from_fn(|axis| second[axis] - first[axis]);
            let [bx, by, bz] = std::array::from_fn(|axis| third[axis] - first[axis]);
            let expected = unit([ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx]);
            for normal in &normals.values[start..start + len] {
                assert!(
                    normal
                        .iter()
                        .zip(expected)
                        .all(|(&value, target)| (f64::from(value) - target).abs() < 1e-6),
                    "OBJ normal index resolved to {normal:?}, expected {expected:?}"
                );
            }
            start += len;
        }
    }
}

fn unit(value: [f64; 3]) -> [f64; 3] {
    let magnitude = value.iter().map(|lane| lane * lane).sum::<f64>().sqrt();
    value.map(|lane| lane / magnitude)
}
