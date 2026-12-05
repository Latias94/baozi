//! Bounded closed STL solids with independently checked metric orientation.

use std::collections::BTreeMap;
use std::fmt::Write;

use arbitrary::{Arbitrary, Unstructured};
use baozi::export::StlEncoding;
use baozi::scene::{AttributeDomain, Primitive, TopologyKind};
use baozi::{ExportMode, Exporter, ImportMode, Importer, Scene, SceneSpace};

use crate::{
    CornerTruth, Coverage, InstanceGroundTruth, OrientedFaceTruth, SemanticGroundTruth,
    StructuredCase, assert_export_losses, verify_glb_roundtrip,
};

const FACES: [[usize; 3]; 4] = [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]];
const PREAMBLE_BYTES: usize = 84;
const FACET_BYTES: usize = 50;
const VECTOR_BYTES: usize = 12;

/// A closed, translated tetrahedron serialized in both STL encodings.
#[derive(Clone, Copy, Debug)]
pub struct StructuredStl {
    selector: u8,
}

impl<'a> Arbitrary<'a> for StructuredStl {
    fn arbitrary(input: &mut Unstructured<'a>) -> arbitrary::Result<Self> {
        Ok(Self {
            selector: input.bytes(1)?[0],
        })
    }

    fn size_hint(_depth: usize) -> (usize, Option<usize>) {
        (1, Some(1))
    }
}

impl StructuredCase for StructuredStl {
    fn verify(&self) -> Coverage {
        let solid = Solid::new(self.selector);
        let truth = solid.truth();
        let importer = Importer::default().with_mode(ImportMode::Strict);
        let ascii = solid.ascii();
        let binary = solid.binary();
        assert!(binary.starts_with(b"solid "));
        assert_eq!(binary.len(), PREAMBLE_BYTES + FACET_BYTES * FACES.len());

        for (bytes, name, output_encoding, losses) in [
            (
                ascii.as_bytes(),
                "oracle",
                StlEncoding::Binary,
                &["stl.space", "stl.names"][..],
            ),
            (
                binary.as_slice(),
                "<STL_BINARY>",
                StlEncoding::Ascii,
                &["stl.space"][..],
            ),
        ] {
            let scene = solid.import(&importer, bytes);
            assert_eq!(scene.meshes[0].name.as_deref(), Some(name));
            verify_normals(&scene, &solid.normals);
            verify_solid(&scene, &truth);

            let (stl, report) = Exporter::default()
                .with_mode(ExportMode::Lenient)
                .with_option(output_encoding)
                .export_to_bytes("oracle.stl", &scene)
                .expect("structured STL cross-encoding export");
            assert_export_losses(&report, losses);
            let reimported = solid.import(&importer, &stl);
            verify_normals(&reimported, &solid.normals);
            verify_solid(&reimported, &truth);
            let glb = verify_glb_roundtrip(&reimported, &truth);
            assert!(welded_closed(surface(&glb)));
        }

        let mut corrupted = binary;
        let face = usize::from(self.selector >> 6);
        let offset = PREAMBLE_BYTES + face * FACET_BYTES;
        let (second, third) = corrupted[offset + 2 * VECTOR_BYTES..offset + 4 * VECTOR_BYTES]
            .split_at_mut(VECTOR_BYTES);
        second.swap_with_slice(third);
        let corrupted = solid.import(&importer, &corrupted);
        verify_normals(&corrupted, &solid.normals);
        assert!(!welded_closed(surface(&corrupted)));
        assert!(
            truth.verify(&corrupted).is_err(),
            "reversed STL facet with an unchanged normal passed the semantic oracle"
        );

        Coverage::default()
    }
}

struct Solid {
    points: [[f32; 3]; 4],
    normals: [[f32; 3]; FACES.len()],
    extent: [f32; 3],
    meters_per_unit: f64,
}

impl Solid {
    fn new(selector: u8) -> Self {
        let extent = [
            2.0 + f32::from((selector >> 1) & 3),
            3.0 + f32::from((selector >> 3) & 3),
            4.0 + f32::from((selector >> 5) & 3),
        ];
        let origin = [3.0 + f32::from(selector >> 6), -4.0, 1.0];
        let points = std::array::from_fn(|index| {
            std::array::from_fn(|axis| {
                origin[axis] + if index == axis + 1 { extent[axis] } else { 0.0 }
            })
        });
        let normals = [[0.0, 0.0, -1.0], [0.0, -1.0, 0.0], [-1.0, 0.0, 0.0], {
            let inverse = extent.map(|lane| 1.0 / f64::from(lane));
            let norm = inverse.iter().map(|lane| lane * lane).sum::<f64>().sqrt();
            inverse.map(|lane| (lane / norm) as f32)
        }];
        Self {
            points,
            normals,
            extent,
            meters_per_unit: if selector & 1 == 0 { 1.0 } else { 0.001 },
        }
    }

    fn ascii(&self) -> String {
        let mut text = String::from("solid oracle\n");
        for (vertices, [x, y, z]) in FACES.into_iter().zip(self.normals) {
            writeln!(text, "facet normal {x} {y} {z}\nouter loop").unwrap();
            for index in vertices {
                let [x, y, z] = self.points[index];
                writeln!(text, "vertex {x} {y} {z}").unwrap();
            }
            text.push_str("endloop\nendfacet\n");
        }
        text.push_str("endsolid oracle\n");
        text
    }

    fn binary(&self) -> Vec<u8> {
        let mut bytes = vec![b' '; 80];
        let prefix = b"solid oracle (binary)";
        bytes[..prefix.len()].copy_from_slice(prefix);
        bytes.extend((FACES.len() as u32).to_le_bytes());
        for (vertices, normal) in FACES.into_iter().zip(self.normals) {
            for value in normal
                .into_iter()
                .chain(vertices.map(|i| self.points[i]).into_iter().flatten())
            {
                bytes.extend(value.to_le_bytes());
            }
            bytes.extend(0_u16.to_le_bytes());
        }
        bytes
    }

    fn truth(&self) -> SemanticGroundTruth {
        let faces = FACES
            .into_iter()
            .zip(self.normals)
            .map(|(face, normal)| OrientedFaceTruth {
                corners: face
                    .map(|vertex| CornerTruth {
                        position_m: self.points[vertex]
                            .map(|value| f64::from(value) * self.meters_per_unit),
                        normal: Some(normal.map(f64::from)),
                        ..Default::default()
                    })
                    .into(),
                material: None,
            })
            .collect();
        let mut instance = InstanceGroundTruth::from_faces(faces);
        instance.signed_volume_m3 = Some(
            self.extent.into_iter().map(f64::from).product::<f64>() * self.meters_per_unit.powi(3)
                / 6.0,
        );
        let mut truth = SemanticGroundTruth::new(vec![instance]);
        if self.meters_per_unit != 1.0 {
            truth.expected_loss_codes.push("gltf.unit_scale");
        }
        truth
    }

    fn import(&self, importer: &Importer, bytes: &[u8]) -> Scene {
        let report = importer
            .read_bytes("oracle.data", bytes)
            .expect("structured STL");
        assert_eq!(report.format.id, "stl");
        assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
        let mut scene = report.scene;
        assert_eq!(scene.space, SceneSpace::UNKNOWN);
        scene.space = SceneSpace {
            unit_scale_to_meters: Some(self.meters_per_unit),
            ..SceneSpace::GLTF
        };
        scene
    }
}

fn surface(scene: &Scene) -> &Primitive {
    let [mesh] = scene.meshes.as_slice() else {
        panic!("expected one structured STL mesh");
    };
    let [primitive] = mesh.primitives.as_slice() else {
        panic!("expected one structured STL primitive");
    };
    assert_eq!(primitive.topology, TopologyKind::Triangles);
    primitive
}

fn verify_normals(scene: &Scene, expected: &[[f32; 3]]) {
    let normals = surface(scene).normals.as_ref().expect("STL facet normals");
    assert_eq!(normals.domain, AttributeDomain::Face);
    assert_eq!(normals.values, expected);
}

fn verify_solid(scene: &Scene, truth: &SemanticGroundTruth) {
    assert!(welded_closed(surface(scene)), "STL oriented edge mismatch");
    truth.verify(scene).expect("analytical STL solid semantics");
}

fn welded_closed(primitive: &Primitive) -> bool {
    let mut edges = BTreeMap::<_, [usize; 2]>::new();
    for face in 0..primitive.face_count() {
        let vertices = primitive.triangle_corners(face).unwrap().map(|corner| {
            primitive
                .positions
                .get_f64(primitive.vertex_index(corner))
                .map(|value| if value == 0.0 { 0 } else { value.to_bits() })
        });
        for (tail, head) in vertices
            .into_iter()
            .zip(vertices.into_iter().cycle().skip(1))
        {
            if tail == head {
                return false;
            }
            let (edge, orientation) = if tail < head {
                ((tail, head), 0)
            } else {
                ((head, tail), 1)
            };
            edges.entry(edge).or_default()[orientation] += 1;
        }
    }
    !edges.is_empty() && edges.into_values().all(|uses| uses == [1, 1])
}
