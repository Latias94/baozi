use std::io::Write;

use baozi_core::{Axis, MetadataMap, MetadataValue};
use baozi_format_fbx::FbxImporter;
use baozi_import::{CustomPropertiesOptions, ImportErrorKind, ImportLimits, ImportMode, Importer};
use flate2::{Compression, write::ZlibEncoder};

#[path = "../binary/ordered.rs"]
mod ordered;

const HEADER_LEN: usize = 27;
const POSITIONS: [[f64; 3]; 3] = [
    [0.0, 0.0, 0.0],
    [1.0 + f64::EPSILON, 0.0, 0.0],
    [0.0, 1.0, 0.0],
];

#[derive(Clone, Copy)]
struct Layout {
    version: u32,
    big_endian: bool,
}

impl Layout {
    fn little(version: u32) -> Self {
        Self {
            version,
            big_endian: false,
        }
    }

    fn order<const N: usize>(self, mut little_endian: [u8; N]) -> [u8; N] {
        if self.big_endian {
            little_endian.reverse();
        }
        little_endian
    }

    fn word_len(self) -> usize {
        if self.version >= 7500 { 8 } else { 4 }
    }

    fn record_len(self) -> usize {
        3 * self.word_len() + 1
    }

    fn set_word(self, bytes: &mut [u8], offset: usize, value: u64) {
        let dst = &mut bytes[offset..offset + self.word_len()];
        if self.word_len() == 8 {
            dst.copy_from_slice(&self.order(value.to_le_bytes()));
        } else {
            dst.copy_from_slice(&self.order(u32::try_from(value).unwrap().to_le_bytes()));
        }
    }

    fn file(self, records: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
        let mut bytes = b"Kaydara FBX Binary  \0\x1A".to_vec();
        bytes.push(u8::from(self.big_endian));
        bytes.extend(self.order(self.version.to_le_bytes()));
        records(&mut bytes);
        bytes.resize(bytes.len() + self.record_len(), 0);
        bytes
    }

    fn node(
        self,
        bytes: &mut Vec<u8>,
        name: &str,
        properties: &[Vec<u8>],
        children: impl FnOnce(&mut Vec<u8>),
    ) {
        let start = bytes.len();
        bytes.resize(start + self.record_len(), 0);
        bytes[start + self.record_len() - 1] = u8::try_from(name.len()).unwrap();
        bytes.extend(name.as_bytes());
        let property_start = bytes.len();
        for property in properties {
            bytes.extend(property);
        }
        let child_start = bytes.len();
        children(bytes);
        if bytes.len() != child_start {
            bytes.resize(bytes.len() + self.record_len(), 0);
        }
        let end = bytes.len() as u64;
        self.set_word(bytes, start, end);
        self.set_word(bytes, start + self.word_len(), properties.len() as u64);
        self.set_word(
            bytes,
            start + 2 * self.word_len(),
            (child_start - property_start) as u64,
        );
    }

    fn leaf(self, bytes: &mut Vec<u8>, name: &str, properties: &[Vec<u8>]) {
        self.node(bytes, name, properties, |_| {});
    }

    fn payload(self, kind: u8, value: &[u8]) -> Vec<u8> {
        let mut property = vec![kind];
        property.extend(self.order(u32::try_from(value.len()).unwrap().to_le_bytes()));
        property.extend(value);
        property
    }

    fn text(self, text: &str) -> Vec<u8> {
        self.payload(b'S', text.as_bytes())
    }

    fn scalar<const N: usize>(self, kind: u8, value: [u8; N]) -> Vec<u8> {
        let mut property = vec![kind];
        property.extend(self.order(value));
        property
    }

    fn id(self, value: i64) -> Vec<u8> {
        self.scalar(b'L', value.to_le_bytes())
    }

    fn array(self, kind: u8, count: u32, storage: u32, bytes: &[u8]) -> Vec<u8> {
        let mut property = vec![kind];
        for word in [count, storage, u32::try_from(bytes.len()).unwrap()] {
            property.extend(self.order(word.to_le_bytes()));
        }
        property.extend(bytes);
        property
    }

    fn property_file(self, property: Vec<u8>) -> Vec<u8> {
        self.file(|bytes| self.leaf(bytes, "Cache", &[property]))
    }
}

fn importer() -> Importer {
    Importer::default()
        .with_format(FbxImporter)
        .with_mode(ImportMode::Strict)
}

fn zlib(bytes: &[u8], compression: Compression) -> Vec<u8> {
    let mut encoder = ZlibEncoder::new(Vec::new(), compression);
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

#[test]
fn reports_progress_inside_a_large_compressed_array() {
    let layout = Layout::little(7500);
    let expanded = vec![0; 1024 * 1024];
    let compressed = zlib(&expanded, Compression::none());
    let bytes = layout.property_file(layout.array(b'c', expanded.len() as u32, 1, &compressed));
    let fractions = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let observed = fractions.clone();
    importer()
        .with_progress(move |event| {
            if event.stage == "fbx-parse" {
                observed.lock().unwrap().push(event.fraction.unwrap());
            }
        })
        .read_bytes("cache.fbx", &bytes)
        .unwrap();
    let fractions = fractions.lock().unwrap();
    assert_eq!(fractions.first(), Some(&0.0));
    assert_eq!(fractions.last(), Some(&1.0));
    assert!(fractions.len() >= 4 && fractions.len() <= 21);
    assert!(fractions.windows(2).all(|pair| pair[0] < pair[1]));
}

fn triangle(layout: Layout) -> Vec<u8> {
    let positions: Vec<_> = POSITIONS
        .into_iter()
        .flatten()
        .flat_map(|value| layout.order(value.to_le_bytes()))
        .collect();
    let polygon: Vec<_> = [0i32, 1, !2]
        .into_iter()
        .flat_map(|value| layout.order(value.to_le_bytes()))
        .collect();
    layout.file(|bytes| {
        layout.node(bytes, "GlobalSettings", &[], |bytes| {
            layout.leaf(
                bytes,
                "UnitScaleFactor",
                &[layout.scalar(b'F', 100.0f32.to_le_bytes())],
            );
            layout.leaf(bytes, "UpAxis", &[layout.scalar(b'Y', 2i16.to_le_bytes())]);
            layout.leaf(bytes, "UpAxisSign", &[vec![b'C', 1]]);
            layout.leaf(
                bytes,
                "FrontAxis",
                &[layout.scalar(b'I', 1i32.to_le_bytes())],
            );
            layout.leaf(
                bytes,
                "FrontAxisSign",
                &[layout.scalar(b'Y', (-1i16).to_le_bytes())],
            );
        });
        layout.node(bytes, "Objects", &[], |bytes| {
            layout.node(
                bytes,
                "Geometry",
                &[
                    layout.id(1),
                    layout.text("Triangle\0\x01Geometry"),
                    layout.text("Mesh"),
                ],
                |bytes| {
                    let compressed = zlib(&positions, Compression::fast());
                    layout.leaf(bytes, "Vertices", &[layout.array(b'd', 9, 1, &compressed)]);
                    layout.leaf(
                        bytes,
                        "PolygonVertexIndex",
                        &[layout.array(b'i', 3, 0, &polygon)],
                    );
                },
            );
            layout.leaf(
                bytes,
                "Model",
                &[
                    layout.id(2),
                    layout.text("Triangle\0\x01Model"),
                    layout.text("Mesh"),
                ],
            );
        });
        layout.node(bytes, "Connections", &[], |bytes| {
            layout.leaf(bytes, "C", &[layout.text("OO"), layout.id(1), layout.id(2)]);
            layout.leaf(bytes, "C", &[layout.text("OO"), layout.id(2), layout.id(0)]);
        });
    })
}

#[test]
fn reads_mesh_at_each_supported_version_and_byte_order() {
    let importer = importer();
    for version in (7100..=7700).step_by(100) {
        for big_endian in [false, true] {
            let mut bytes = triangle(Layout {
                version,
                big_endian,
            });
            bytes.extend(b"footer");
            let report = importer
                .read_bytes("triangle.data", &bytes)
                .unwrap_or_else(|error| {
                    panic!("version {version}, big-endian {big_endian}: {error}")
                });
            report.scene.validate().unwrap();
            assert_eq!(report.scene.space.unit_scale_to_meters, Some(1.0));
            assert_eq!(report.scene.space.up_axis, Some(Axis::PosZ));
            assert_eq!(report.scene.space.front_axis, Some(Axis::NegY));
            assert_eq!(report.scene.meshes.len(), 1);
            assert_eq!(report.scene.nodes[0].name.as_deref(), Some("Triangle"));
            let primitive = &report.scene.meshes[0].primitives[0];
            assert_eq!(primitive.positions.as_f64(), Some(POSITIONS.as_slice()));
            assert_eq!(primitive.corner_count(), 3);
            assert_eq!(primitive.try_vertex_index(2), Some(2));
        }
    }
}

#[test]
fn captures_finite_typed_binary_user_properties() {
    let layout = Layout::little(7700);
    let bytes = layout.file(|bytes| {
        layout.node(bytes, "Objects", &[], |bytes| {
            layout.node(
                bytes,
                "Model",
                &[
                    layout.id(1),
                    layout.text("Model::Node"),
                    layout.text("Null"),
                ],
                |bytes| {
                    layout.node(bytes, "Properties70", &[], |bytes| {
                        let mut property = |name, kind, values: Vec<Vec<u8>>| {
                            let mut row = vec![
                                layout.text(name),
                                layout.text(kind),
                                layout.text(""),
                                layout.text("U"),
                            ];
                            row.extend(values);
                            layout.leaf(bytes, "P", &row);
                        };
                        property("flag", "Bool", vec![vec![b'C', 1]]);
                        property("signed", "LongLong", vec![layout.id(i64::MAX)]);
                        property(
                            "decimal",
                            "double",
                            vec![layout.scalar(b'D', (1.0 + f64::EPSILON).to_le_bytes())],
                        );
                        property(
                            "vector",
                            "Vector3D",
                            vec![
                                layout.scalar(b'F', 0.5_f32.to_le_bytes()),
                                layout.scalar(b'F', (-0.0_f32).to_le_bytes()),
                                layout.scalar(b'F', 0.25_f32.to_le_bytes()),
                            ],
                        );
                        property(
                            "nonfinite",
                            "Number",
                            vec![layout.scalar(b'D', f64::INFINITY.to_le_bytes())],
                        );
                        property("unknown", "Reference", vec![layout.id(4)]);
                    });
                },
            );
        });
    });
    let scene = importer()
        .with_option(CustomPropertiesOptions::CaptureAll)
        .read_bytes("user-props.fbx", &bytes)
        .unwrap()
        .scene;
    let MetadataValue::Map(properties) = &scene.nodes[0].metadata["fbx.user_properties"] else {
        panic!("missing binary FBX user properties");
    };
    assert_eq!(
        properties,
        &MetadataMap::from([
            ("flag".into(), MetadataValue::Bool(true)),
            ("signed".into(), MetadataValue::Int(i64::MAX)),
            ("decimal".into(), MetadataValue::Float(1.0 + f64::EPSILON)),
            ("vector".into(), MetadataValue::Vec3([0.5, -0.0, 0.25])),
        ])
    );
    let MetadataValue::Vec3(vector) = properties["vector"] else {
        panic!("expected a vector");
    };
    assert!(vector[1].is_sign_negative());
}

fn assert_invalid(importer: &Importer, bytes: &[u8], case: &str) {
    let error = importer.read_bytes("test.fbx", bytes).expect_err(case);
    assert!(
        matches!(error.kind(), ImportErrorKind::InvalidData { .. }),
        "{case}: {error}"
    );
}

#[test]
fn rejects_invalid_versions_offsets_and_null_records() {
    let importer = importer();
    let truncated_header = Layout::little(7500).file(|_| {});
    assert_invalid(
        &importer,
        &truncated_header[..HEADER_LEN - 1],
        "truncated version word",
    );
    for version in [7000, 7800] {
        assert_invalid(&importer, &Layout::little(version).file(|_| {}), "version");
    }
    for version in [7400, 7500] {
        let layout = Layout::little(version);
        let bytes = layout.file(|bytes| {
            layout.node(bytes, "Definitions", &[], |bytes| {
                layout.leaf(bytes, "Child", &[])
            });
        });
        let child = HEADER_LEN + layout.record_len() + "Definitions".len();
        let root_null = bytes.len() - layout.record_len();
        let child_null = root_null - layout.record_len();

        assert_invalid(
            &importer,
            &bytes[..bytes.len() - 1],
            "truncated root terminator",
        );
        let cases = [
            (HEADER_LEN, (HEADER_LEN - 1) as u64, "backwards node end"),
            (child, bytes.len() as u64, "child end outside its parent"),
            (HEADER_LEN, child_null as u64, "missing child terminator"),
            (root_null + layout.word_len(), 1, "nonzero root null record"),
            (
                child_null + layout.word_len(),
                1,
                "nonzero child null record",
            ),
        ];
        for (offset, value, case) in cases {
            let mut malformed = bytes.clone();
            layout.set_word(&mut malformed, offset, value);
            assert_invalid(&importer, &malformed, case);
        }
        let mut premature = bytes;
        premature[child..child + layout.record_len()].fill(0);
        assert_invalid(&importer, &premature, "premature child terminator");
    }

    let wide = Layout::little(7500);
    let mut bytes = wide.property_file(wide.text("value"));
    wide.set_word(&mut bytes, HEADER_LEN, u64::MAX);
    assert_invalid(&importer, &bytes, "maximum 64-bit node end");
}

#[test]
fn rejects_inexact_property_spans_and_invalid_array_headers() {
    let importer = importer();
    let layout = Layout::little(7500);
    let bytes = layout.property_file(layout.payload(b'R', b"a\xff"));
    importer.read_bytes("test.fbx", &bytes).unwrap();
    let fields = [
        (1, u64::MAX, "maximum 64-bit property count"),
        (1, 0, "unconsumed property bytes"),
        (2, u64::MAX, "maximum 64-bit property span"),
        (2, 5, "raw payload crosses its property span"),
    ];
    for (field, value, case) in fields {
        let mut malformed = bytes.clone();
        layout.set_word(
            &mut malformed,
            HEADER_LEN + field * layout.word_len(),
            value,
        );
        assert_invalid(&importer, &malformed, case);
    }
    for (property, case) in [
        (vec![b'?', 0], "unknown property"),
        (layout.payload(b'S', b"\xff"), "invalid UTF-8 property"),
        (layout.array(b'i', 1, 0, &[0; 3]), "short stored array"),
        (layout.array(b'i', 1, 2, &[0; 4]), "unknown array encoding"),
    ] {
        assert_invalid(&importer, &layout.property_file(property), case);
    }
}

#[test]
fn verifies_complete_zlib_streams_and_exact_output_lengths() {
    let importer = importer();
    let layout = Layout::little(7500);
    let complete = zlib(b"abcd", Compression::fast());
    let mut trailing = complete.clone();
    trailing.extend(&complete);
    let mut bad_checksum = complete.clone();
    *bad_checksum.last_mut().unwrap() ^= 0x80;
    for (count, encoded, case) in [
        (3, complete.as_slice(), "extra decoded byte"),
        (5, &complete, "short output"),
        (4, &complete[..complete.len() - 1], "truncated checksum"),
        (4, &bad_checksum, "bad checksum"),
        (4, &trailing, "concatenated streams"),
    ] {
        let bytes = layout.property_file(layout.array(b'c', count, 1, encoded));
        assert_invalid(&importer, &bytes, case);
    }

    for payload in [vec![], vec![0xA5; 24 * 1024]] {
        let compressed = zlib(&payload, Compression::none());
        let bytes = layout.property_file(layout.array(b'c', payload.len() as u32, 1, &compressed));
        importer.read_bytes("test.fbx", &bytes).unwrap();
    }
}

#[test]
fn checks_depth_and_inflate_budget_and_keeps_discovery_lazy() {
    let shallow = importer().with_limits(ImportLimits::default().with_max_depth(1));
    let layout = Layout::little(7500);
    let tree = layout.file(|bytes| {
        layout.node(bytes, "Definitions", &[], |bytes| {
            layout.leaf(bytes, "Child", &[])
        });
    });
    let error = shallow.read_bytes("test.fbx", &tree).unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            actual: 2,
            maximum: 1,
            ..
        }
    ));

    let importer = importer().with_limits(ImportLimits::default().with_max_total_bytes(8192));
    let compressed = zlib(&[], Compression::fast());
    let oversized = layout.property_file(layout.array(b'd', u32::MAX, 1, &compressed));
    let error = importer.read_bytes("test.fbx", &oversized).unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "FBX inflated array bytes",
            ..
        }
    ));
    assert_eq!(
        importer
            .list_scenes_bytes("test.fbx", &oversized)
            .unwrap()
            .len(),
        1
    );
    assert!(
        importer
            .list_dependencies_bytes("test.fbx", &oversized)
            .unwrap()
            .is_empty()
    );

    let mut malformed = oversized;
    let encoded_length = HEADER_LEN + layout.record_len() + "Cache".len() + 9;
    malformed[encoded_length..encoded_length + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    let error = importer
        .list_scenes_bytes("test.fbx", &malformed)
        .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
}
