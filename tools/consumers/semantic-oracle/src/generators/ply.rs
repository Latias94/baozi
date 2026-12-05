//! Bounded PLY data with endian-sensitive scalars, sRGB colors, and precision probes.

use std::io::Write;

use arbitrary::{Arbitrary, Unstructured};
use baozi::export::PlyEncoding;
use baozi::scene::{
    AttributeDomain, ColorInterpretation, CustomAttributeData, Positions, Primitive, TexcoordValues,
};
use baozi::{ExportMode, Exporter, ImportMode, Importer, Scene, SceneSpace};

use crate::{
    CornerTruth, Coverage, InstanceGroundTruth, OrientedFaceTruth, SemanticGroundTruth,
    StructuredCase, assert_export_losses, verify_glb_roundtrip,
};

const F32_PRECISION_CLIFF: f64 = 16_777_216.0;
const POINTS: [[f64; 3]; 5] = [
    [0.0, 0.0, 0.0],
    [1.0, 0.0, 0.0],
    [1.0, 2.0, 0.0],
    [0.0, 2.0, 0.0],
    [0.25, 1.0, 2.0],
];
const FACES: [&[usize]; 5] = [
    &[3, 2, 1, 0],
    &[0, 1, 4],
    &[1, 2, 4],
    &[2, 3, 4],
    &[3, 0, 4],
];

/// A colored pyramid encoded as ASCII, little-endian binary, or big-endian binary PLY.
#[derive(Clone, Copy, Debug)]
pub struct StructuredPly {
    encoding: Encoding,
    double: bool,
    precision_probe: bool,
    alpha: bool,
    variant: u8,
}

#[derive(Clone, Copy, Debug)]
enum Encoding {
    Ascii,
    Binary(Endian),
}

#[derive(Clone, Copy, Debug)]
enum Endian {
    Little,
    Big,
}

impl Endian {
    fn bytes<const N: usize>(self, mut little_endian: [u8; N]) -> [u8; N] {
        if matches!(self, Self::Big) {
            little_endian.reverse();
        }
        little_endian
    }
}

impl<'a> Arbitrary<'a> for StructuredPly {
    fn arbitrary(input: &mut Unstructured<'a>) -> arbitrary::Result<Self> {
        let selector = input.bytes(1)?[0];
        let double = selector & 4 != 0;
        Ok(Self {
            encoding: match selector & 3 {
                1 => Encoding::Binary(Endian::Little),
                2 => Encoding::Binary(Endian::Big),
                _ => Encoding::Ascii,
            },
            double,
            precision_probe: double && selector & 8 != 0,
            alpha: selector & 16 != 0,
            variant: selector >> 5,
        })
    }

    fn size_hint(_depth: usize) -> (usize, Option<usize>) {
        (1, Some(1))
    }
}

impl StructuredCase for StructuredPly {
    fn verify(&self) -> Coverage {
        let vertices = self.vertices();
        let bytes = self.encode(&vertices);
        let importer = Importer::default().with_mode(ImportMode::Strict);
        let mut source = import_ply(&importer, &bytes);
        self.verify_payload(&source, &vertices);
        if self.precision_probe {
            let primitive = surface(&source);
            verify_exact_precision(primitive);
            for encoding in [PlyEncoding::Ascii, PlyEncoding::BinaryLittleEndian] {
                let (bytes, report) = Exporter::default()
                    .with_mode(ExportMode::Strict)
                    .with_option(encoding)
                    .export_to_bytes("precision.ply", &source)
                    .expect("lossless double-precision PLY export");
                assert_export_losses(&report, &[]);
                let reimported = import_ply(&importer, &bytes);
                self.verify_payload(&reimported, &vertices);
                verify_exact_precision(surface(&reimported));
                assert_eq!(surface(&reimported).indices, primitive.indices);
                assert_eq!(
                    surface(&reimported).polygon_face_sizes,
                    primitive.polygon_face_sizes
                );
            }
        }

        source.space = SceneSpace::GLTF;
        let mut truth = truth(&vertices);
        truth.expected_loss_codes.push("gltf.polygon_triangulation");
        if self.double {
            truth.expected_loss_codes.push("gltf.position_precision");
        }
        truth
            .verify(&source)
            .expect("analytical PLY import semantics");
        if self.precision_probe {
            truth = quantized_glb_truth(&vertices, truth.expected_loss_codes);
        }
        let glb = verify_glb_roundtrip(&source, &truth);
        if self.precision_probe {
            let primitive = surface(&glb);
            let Positions::F32(points) = &primitive.positions else {
                panic!("GLB positions must be stored as f32");
            };
            assert!(points.iter().all(|point| {
                vertices
                    .iter()
                    .any(|vertex| *point == vertex.position.map(|value| value as f32))
            }));
        }
        Coverage {
            binary_big_endian: u32::from(matches!(self.encoding, Encoding::Binary(Endian::Big))),
            ..Default::default()
        }
    }
}

#[derive(Clone, Copy)]
struct Vertex {
    position: [f64; 3],
    uv: [f32; 2],
    rgba: [u8; 4],
    region: u16,
    label: i16,
}

impl StructuredPly {
    fn vertices(self) -> [Vertex; POINTS.len()] {
        std::array::from_fn(|index| {
            let [x, y, z] = POINTS[index];
            let origin = if self.precision_probe {
                F32_PRECISION_CLIFF
            } else {
                -2.0
            };
            let index = index as u8;
            Vertex {
                position: [
                    x + origin,
                    y * f64::from(1 + self.variant) - 1.0,
                    z * f64::from(1 + self.variant % 3),
                ],
                uv: [
                    f32::from(1 + 3 * index) / 16.0,
                    f32::from(2 + 2 * index) / 16.0,
                ],
                rgba: [
                    32 + 19 * index + self.variant,
                    141 - 13 * index,
                    71 + 31 * index,
                    if self.alpha { 41 + 27 * index } else { 255 },
                ],
                region: 0x0123 + 0x0305 * u16::from(index),
                label: -0x0234 + 0x0011 * i16::from(index),
            }
        })
    }

    fn encode(self, vertices: &[Vertex; POINTS.len()]) -> Vec<u8> {
        let encoding = match self.encoding {
            Encoding::Ascii => "ascii",
            Encoding::Binary(Endian::Little) => "binary_little_endian",
            Encoding::Binary(Endian::Big) => "binary_big_endian",
        };
        let coord = if self.double { "double" } else { "float" };
        let mut bytes = Vec::new();
        write!(
            bytes,
            "ply\nformat {encoding} 1.0\nelement vertex {}\n\
             property {coord} x\nproperty {coord} y\nproperty {coord} z\n\
             property float s\nproperty float t\n\
             property uchar red\nproperty uchar green\nproperty uchar blue\n",
            vertices.len()
        )
        .unwrap();
        if self.alpha {
            bytes.extend(b"property uchar alpha\n");
        }
        write!(
            bytes,
            "property ushort region_tag\nproperty short label\n\
             element face {}\nproperty list uchar int vertex_indices\nend_header\n",
            FACES.len()
        )
        .unwrap();

        match self.encoding {
            Encoding::Ascii => self.write_ascii(&mut bytes, vertices),
            Encoding::Binary(endian) => self.write_binary(&mut bytes, vertices, endian),
        }
        bytes
    }

    fn write_ascii(self, bytes: &mut Vec<u8>, vertices: &[Vertex]) {
        for &Vertex {
            position: [x, y, z],
            uv: [u, v],
            rgba: [red, green, blue, alpha],
            region,
            label,
        } in vertices
        {
            write!(bytes, "{x} {y} {z} {u} {v} {red} {green} {blue}").unwrap();
            if self.alpha {
                write!(bytes, " {alpha}").unwrap();
            }
            writeln!(bytes, " {region} {label}").unwrap();
        }
        for face in FACES {
            write!(bytes, "{}", face.len()).unwrap();
            for vertex in face {
                write!(bytes, " {vertex}").unwrap();
            }
            bytes.push(b'\n');
        }
    }

    fn write_binary(self, bytes: &mut Vec<u8>, vertices: &[Vertex], endian: Endian) {
        for vertex in vertices {
            for value in vertex.position {
                if self.double {
                    bytes.extend(endian.bytes(value.to_le_bytes()));
                } else {
                    bytes.extend(endian.bytes((value as f32).to_le_bytes()));
                }
            }
            for value in vertex.uv {
                bytes.extend(endian.bytes(value.to_le_bytes()));
            }
            bytes.extend_from_slice(&vertex.rgba[..if self.alpha { 4 } else { 3 }]);
            bytes.extend(endian.bytes(vertex.region.to_le_bytes()));
            bytes.extend(endian.bytes(vertex.label.to_le_bytes()));
        }
        for face in FACES {
            bytes.push(face.len() as u8);
            for &vertex in face {
                bytes.extend(endian.bytes((vertex as i32).to_le_bytes()));
            }
        }
    }

    fn verify_payload(self, scene: &Scene, vertices: &[Vertex]) {
        let primitive = surface(scene);
        let expected_positions = if self.double {
            Positions::F64(vertices.iter().map(|vertex| vertex.position).collect())
        } else {
            Positions::F32(
                vertices
                    .iter()
                    .map(|vertex| vertex.position.map(|value| value as f32))
                    .collect(),
            )
        };
        assert_eq!(primitive.positions, expected_positions);
        let [uv] = primitive.texcoords.as_slice() else {
            panic!("expected one PLY s/t UV channel");
        };
        assert_eq!(uv.domain, AttributeDomain::Vertex);
        assert_eq!(
            uv.values,
            TexcoordValues::Vec2(vertices.iter().map(|vertex| vertex.uv).collect())
        );
        let [color] = primitive.colors.as_slice() else {
            panic!("expected one PLY RGB(A) color channel");
        };
        assert_eq!(color.domain, AttributeDomain::Vertex);
        assert_eq!(color.color_space, ColorInterpretation::SrgbColor);
        assert_eq!(
            color.values,
            vertices
                .iter()
                .map(|vertex| vertex.rgba.map(|byte| (f64::from(byte) / 255.0) as f32))
                .collect::<Vec<_>>()
        );
        assert_eq!(primitive.custom_attributes.len(), 2);
        for (name, expected) in [
            (
                "region_tag",
                CustomAttributeData::U32(
                    vertices
                        .iter()
                        .map(|vertex| u32::from(vertex.region))
                        .collect(),
                ),
            ),
            (
                "label",
                CustomAttributeData::I32(
                    vertices
                        .iter()
                        .map(|vertex| i32::from(vertex.label))
                        .collect(),
                ),
            ),
        ] {
            let attribute = primitive
                .custom_attributes
                .iter()
                .find(|attribute| attribute.name == name)
                .expect("structured PLY custom vertex attribute");
            assert_eq!(attribute.domain, AttributeDomain::Vertex);
            assert_eq!(attribute.lanes, 1);
            assert_eq!(attribute.data, expected);
        }
    }
}

fn import_ply(importer: &Importer, bytes: &[u8]) -> Scene {
    let result = importer
        .read_bytes("oracle.ply", bytes)
        .expect("structured PLY");
    assert_eq!(result.format.id, "ply");
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(result.scene.space, SceneSpace::UNKNOWN);
    result.scene
}

fn surface(scene: &Scene) -> &Primitive {
    let [mesh] = scene.meshes.as_slice() else {
        panic!("expected one structured PLY mesh");
    };
    let [primitive] = mesh.primitives.as_slice() else {
        panic!("expected one structured PLY polygon surface");
    };
    primitive
}

fn verify_exact_precision(primitive: &Primitive) {
    let Positions::F64(points) = &primitive.positions else {
        panic!("PLY position precision narrowed");
    };
    assert_eq!(points[0][0], F32_PRECISION_CLIFF);
    assert_eq!(points[1][0] - points[0][0], 1.0);
    assert_eq!(points[0][0] as f32, points[1][0] as f32);
}

fn truth(vertices: &[Vertex]) -> SemanticGroundTruth {
    let faces = FACES
        .into_iter()
        .map(|face| OrientedFaceTruth {
            corners: face
                .iter()
                .map(|&index| {
                    let vertex = vertices[index];
                    let [red, green, blue, alpha] = vertex.rgba.map(|byte| f64::from(byte) / 255.0);
                    CornerTruth {
                        position_m: vertex.position,
                        uv0: Some(vertex.uv.map(f64::from)),
                        color_rgba: Some([
                            linear_rgb(red),
                            linear_rgb(green),
                            linear_rgb(blue),
                            alpha,
                        ]),
                        ..Default::default()
                    }
                })
                .collect(),
            material: None,
        })
        .collect();
    SemanticGroundTruth::new(vec![InstanceGroundTruth::from_faces(faces)])
}

fn quantized_glb_truth(
    vertices: &[Vertex; POINTS.len()],
    expected_loss_codes: Vec<&'static str>,
) -> SemanticGroundTruth {
    let quantized = vertices.map(|mut vertex| {
        vertex.position = vertex.position.map(|value| f64::from(value as f32));
        vertex
    });
    let mut truth = truth(&quantized);
    truth.expected_loss_codes = expected_loss_codes;
    truth
}

fn linear_rgb(sample: f64) -> f64 {
    if sample <= 0.04045 {
        sample / 12.92
    } else {
        ((sample + 0.055) / 1.055).powf(2.4)
    }
}
