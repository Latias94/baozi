use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use baozi::import::ImportErrorKind;
use baozi::scene::{
    AlphaMode, AttributeDomain, BlendMode, ColorInterpretation, MaterialId, MeshId, MeshInstanceId,
    NodeId, PbrMetallicRoughness, TopologyKind,
};
use baozi::{CancellationToken, ImportLimits, ImportMode, Importer, SceneSpace};

const FACET: &str = "facet normal 2 -3 4\nouter loop\nvertex -0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\n";
const VERTICES: [[f32; 3]; 3] = [[-0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
const COLOR_HEADER: &[u8] = b"COLOR=\x20\x60\xc0\x80";
const OBJECT_COLOR: [f32; 4] = [32.0 / 255.0, 96.0 / 255.0, 192.0 / 255.0, 128.0 / 255.0];
const WHITE: [f32; 4] = [1.0; 4];

fn solid(name: &str) -> String {
    format!("solid {name}\n{FACET}endsolid {name}\n")
}

fn utf16(text: &str, little_endian: bool) -> Vec<u8> {
    let encode: fn(u16) -> [u8; 2] = if little_endian {
        u16::to_le_bytes
    } else {
        u16::to_be_bytes
    };
    "\u{feff}"
        .encode_utf16()
        .chain(text.encode_utf16())
        .flat_map(encode)
        .collect()
}

fn binary(count: u32) -> Vec<u8> {
    let mut bytes = vec![b' '; 80];
    let header = b"solid plausible text\nfacet normal 2 -3 4\nouter loop\n";
    bytes[..header.len()].copy_from_slice(header);
    bytes.extend(count.to_le_bytes());
    for _ in 0..count {
        for vector in [[2.0, -3.0, 4.0], VERTICES[0], VERTICES[1], VERTICES[2]] {
            for component in vector {
                bytes.extend(component.to_le_bytes());
            }
        }
        bytes.extend([0, 0]);
    }
    bytes
}

fn binary_with_attributes(header_suffix: &[u8], attributes: &[u16]) -> Vec<u8> {
    let mut bytes = binary(attributes.len().try_into().unwrap());
    bytes[80 - header_suffix.len()..80].copy_from_slice(header_suffix);
    let (facets, _) = bytes[84..].as_chunks_mut::<50>();
    for (record, attribute) in facets.iter_mut().zip(attributes) {
        record[48..].copy_from_slice(&attribute.to_le_bytes());
    }
    bytes
}

fn assert_binary_appearance(
    header_suffix: &[u8],
    attributes: &[u16],
    base_color: [f32; 4],
    alpha_mode: AlphaMode,
    face_colors: &[[f32; 4]],
) {
    let bytes = binary_with_attributes(header_suffix, attributes);
    let report = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("colored.stl", &bytes)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let scene = report.scene;
    let primitive = &scene.meshes[0].primitives[0];
    assert_eq!(primitive.face_count(), attributes.len());
    assert_eq!(primitive.material, Some(MaterialId(0)));
    let [material] = scene.materials.as_slice() else {
        panic!("expected one STL material");
    };
    assert_eq!(material.alpha_mode, alpha_mode);
    assert_eq!(
        material.pbr_metallic_roughness,
        Some(PbrMetallicRoughness {
            base_color,
            metallic: 0.0,
            roughness: 1.0,
        })
    );
    if face_colors.is_empty() {
        assert!(primitive.colors.is_empty());
    } else {
        let [channel] = primitive.colors.as_slice() else {
            panic!("expected one STL color channel");
        };
        assert_eq!(channel.domain, AttributeDomain::Face);
        assert_eq!(channel.color_space, ColorInterpretation::LinearColor);
        assert_eq!(channel.values, face_colors);
    }
}

#[test]
fn binary_object_color_uses_a_rough_material_with_straight_alpha() {
    assert_binary_appearance(
        COLOR_HEADER,
        &[0, 0x7fff],
        OBJECT_COLOR,
        AlphaMode::Blend(BlendMode::Alpha),
        &[],
    );
}

#[test]
fn binary_facet_colors_follow_the_validity_flag_and_header_channel_order() {
    let attributes = [0, 0x801f, 0x7fff, 0xffe0];
    assert_binary_appearance(
        COLOR_HEADER,
        &attributes,
        WHITE,
        AlphaMode::Blend(BlendMode::Alpha),
        &[
            OBJECT_COLOR,
            [1.0, 0.0, 0.0, 1.0],
            OBJECT_COLOR,
            [0.0, 1.0, 1.0, 1.0],
        ],
    );
    assert_binary_appearance(
        b"",
        &attributes,
        WHITE,
        AlphaMode::Opaque,
        &[WHITE, [0.0, 0.0, 1.0, 1.0], WHITE, [1.0, 1.0, 0.0, 1.0]],
    );
}

#[test]
fn binary_facet_color_can_override_the_header_with_opaque_black() {
    assert_binary_appearance(
        COLOR_HEADER,
        &[0x8000],
        WHITE,
        AlphaMode::Opaque,
        &[[0.0, 0.0, 0.0, 1.0]],
    );
}

#[test]
fn binary_ignores_unflagged_attributes_and_a_truncated_color_header() {
    for header_suffix in [b"".as_slice(), b"COLOR=\x20\x60\xc0"] {
        let bytes = binary_with_attributes(header_suffix, &[0, 0x7fff]);
        let report = baozi::load_bytes("uncolored.stl", &bytes).unwrap();
        assert!(report.diagnostics.is_empty());
        assert!(report.scene.materials.is_empty());
        let primitive = &report.scene.meshes[0].primitives[0];
        assert!(primitive.material.is_none());
        assert!(primitive.colors.is_empty());
    }
}

#[test]
fn binary_length_wins_over_a_text_like_header() {
    let bytes = binary(2);
    let report = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("shape.data", &bytes)
        .unwrap();
    assert_eq!(report.format.id, "stl");
    assert!(report.diagnostics.is_empty());

    let scene = report.scene;
    assert_eq!(scene.space, SceneSpace::UNKNOWN);
    assert_eq!(scene.roots, [NodeId(0)]);
    assert_eq!(scene.nodes[0].mesh_instances, [MeshInstanceId(0)]);
    assert_eq!(scene.mesh_instances[0].node, NodeId(0));
    assert_eq!(scene.mesh_instances[0].mesh, MeshId(0));
    let primitive = &scene.meshes[0].primitives[0];
    assert_eq!(primitive.topology, TopologyKind::Triangles);
    assert!(primitive.indices.is_none());
    assert_eq!(primitive.face_count(), 2);
    let positions = primitive.positions.as_f32().unwrap();
    assert_eq!(positions, [VERTICES, VERTICES].concat());
    assert_eq!(positions[0][0].to_bits(), (-0.0_f32).to_bits());
    let normals = primitive.normals.as_ref().unwrap();
    assert_eq!(normals.domain, AttributeDomain::Face);
    assert_eq!(normals.values, [[2.0, -3.0, 4.0]; 2]);
}

#[test]
fn partial_binary_probe_can_recognize_a_file_without_a_hint() {
    let mut bytes = binary(100);
    bytes[..80].fill(b'X');
    let report = baozi::load_bytes("model.data", &bytes).unwrap();
    assert_eq!(report.scene.meshes[0].primitives[0].face_count(), 100);
}

#[test]
fn binary_padding_uses_the_declared_end_in_both_modes() {
    let mut bytes = binary(1);
    let start = bytes.len();
    bytes.extend([0, 0xff, b'\n']);
    let span = Some(start..bytes.len());
    let report = baozi::load_bytes("padded.data", &bytes).unwrap();
    assert_eq!(report.scene.meshes[0].primitives[0].face_count(), 1);
    let [warning] = report.diagnostics.as_slice() else {
        panic!("expected one padding warning");
    };
    assert_eq!(warning.code, "stl-padding");
    assert_eq!(warning.location.as_ref().unwrap().byte_span, span);

    let error = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("padded.data", &bytes)
        .unwrap_err();
    let ImportErrorKind::InvalidData {
        location: Some(location),
        ..
    } = error.kind()
    else {
        panic!("expected a located padding error, got {error:?}");
    };
    assert_eq!(location.byte_span, span);
}

#[test]
fn ascii_compatibility_diagnostics_are_mode_specific() {
    let canonical = solid("part");
    let strict = Importer::default().with_mode(ImportMode::Strict);
    for (document, code, name) in [
        (format!("\u{feff}{canonical}"), "stl-bom", "part"),
        (canonical.replace('\n', "\r"), "stl-bare-cr", "part"),
        (solid("零件 p"), "stl-utf8-name", "零件 p"),
        (
            canonical.replace("endsolid part", "endsolid"),
            "stl-endsolid-name",
            "part",
        ),
        (
            canonical.replace("endsolid part", "endsolid other"),
            "stl-endsolid-name",
            "part",
        ),
    ] {
        let report = baozi::load_bytes("ascii.data", document.as_bytes()).unwrap();
        assert_eq!(report.scene.meshes[0].name.as_deref(), Some(name));
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].code, code);
        let location = report.diagnostics[0].location.as_ref().unwrap();
        assert_eq!(location.path.as_ref().unwrap().as_str(), "ascii.data");
        assert!(location.byte_span.is_some());
        assert!(
            strict
                .read_bytes("ascii.data", document.as_bytes())
                .is_err(),
            "{code}"
        );
    }
}

#[test]
fn legacy_solid_names_are_decoded_as_text_not_truncated_binary() {
    let name = b"caf\xe9";
    let bytes = [
        b"solid ",
        name.as_slice(),
        b"\n",
        FACET.as_bytes(),
        b"endsolid ",
        name,
        b"\n",
    ]
    .concat();
    assert!(bytes.len() > 84);
    let report = baozi::load_bytes("legacy.data", &bytes).unwrap();
    assert_eq!(report.scene.meshes[0].name.as_deref(), Some("café"));
    assert_eq!(report.scene.meshes[0].primitives[0].face_count(), 1);
    let [warning] = report.diagnostics.as_slice() else {
        panic!("expected a single encoding warning");
    };
    assert_eq!(warning.code, "stl-encoding");
    assert_eq!(warning.location.as_ref().unwrap().byte_span, Some(9..10));

    let error = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("legacy.data", &bytes)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::InvalidData { message, location: Some(location) }
            if message.contains("invalid UTF-8") && location.byte_span == Some(9..10)
    ));
}

#[test]
fn lenient_recovers_utf16_solids_that_reach_the_binary_preamble() {
    let document = format!("\n  SoLiD café 🧩\n{FACET}endsolid café 🧩\n");
    for little_endian in [true, false] {
        let bytes = utf16(&document, little_endian);
        assert!(bytes.len() > 84);
        for path in ["utf16.stl", "utf16.data"] {
            let report = baozi::load_bytes(path, &bytes).unwrap();
            assert_eq!(report.scene.meshes[0].name.as_deref(), Some("café 🧩"));
            assert_eq!(report.scene.meshes[0].primitives[0].face_count(), 1);
            let [warning] = report.diagnostics.as_slice() else {
                panic!("expected one encoding warning");
            };
            assert_eq!(warning.code, "stl-encoding");
            assert_eq!(warning.location.as_ref().unwrap().byte_span, Some(0..1));
        }
        let error = Importer::default()
            .with_mode(ImportMode::Strict)
            .read_bytes("utf16.stl", &bytes)
            .unwrap_err();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::InvalidData { message, location: Some(location) }
                if message.contains("truncated") && location.byte_span == Some(80..84)
        ));
    }
}

#[test]
fn complete_binary_stl_takes_precedence_over_a_utf16_solid_prefix() {
    for little_endian in [true, false] {
        let mut bytes = binary(1);
        let header = utf16("solid part\n", little_endian);
        bytes[..header.len()].copy_from_slice(&header);
        for mode in [ImportMode::Lenient, ImportMode::Strict] {
            let report = Importer::default()
                .with_mode(mode)
                .read_bytes("binary.data", &bytes)
                .unwrap();
            assert_eq!(report.scene.meshes[0].name.as_deref(), Some("<STL_BINARY>"));
            assert_eq!(report.scene.meshes[0].primitives[0].face_count(), 1);
            assert!(report.diagnostics.is_empty());
        }
    }
}

#[test]
fn empty_stl_requires_an_explicit_empty_solid_or_binary_count() {
    let strict = Importer::default().with_mode(ImportMode::Strict);
    for bytes in [b"solid empty\nendsolid empty\n".as_slice(), &binary(0)] {
        let report = baozi::load_bytes("empty.stl", bytes).unwrap();
        assert!(report.scene.meshes.is_empty());
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].code, "stl-empty-solid");
        assert!(strict.read_bytes("empty.stl", bytes).is_err());
    }
    assert!(baozi::load_bytes("incomplete.stl", b"solid empty\n").is_err());
}

#[test]
fn ascii_and_binary_stl_do_not_consume_the_explicit_index_budget() {
    let ascii = solid("part");
    let binary = binary(1);
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let importer = Importer::default()
            .with_mode(mode)
            .with_limits(ImportLimits {
                max_vertices: 100,
                max_indices: 0,
                ..Default::default()
            });
        for bytes in [ascii.as_bytes(), binary.as_slice()] {
            let report = importer.read_bytes("part.stl", bytes).unwrap();
            let primitive = &report.scene.meshes[0].primitives[0];
            assert_eq!(primitive.face_count(), 1);
            assert!(primitive.indices.is_none());
        }
    }
}

#[test]
fn strict_crlf_solids_keep_independent_meshes_and_share_limits() {
    let document =
        format!("{}{}", solid("first part"), solid("second\tpart")).replace('\n', "\r\n");
    let importer = || Importer::default().with_mode(ImportMode::Strict);
    let report = importer()
        .read_bytes("multi.stl", document.as_bytes())
        .unwrap();
    assert!(report.diagnostics.is_empty());
    assert_eq!(report.scene.roots, [NodeId(0), NodeId(1)]);
    assert_eq!(report.scene.meshes[1].name.as_deref(), Some("second\tpart"));
    assert_eq!(report.scene.mesh_instances[1].mesh, MeshId(1));
    assert_eq!(report.scene.meshes[1].primitives[0].face_count(), 1);

    for (limits, resource) in [
        (
            ImportLimits {
                max_vertices: 5,
                ..Default::default()
            },
            "vertices",
        ),
        (
            ImportLimits {
                max_meshes: 1,
                ..Default::default()
            },
            "meshes",
        ),
        (
            ImportLimits {
                max_nodes: 1,
                ..Default::default()
            },
            "nodes",
        ),
    ] {
        let error = importer()
            .with_limits(limits)
            .read_bytes("multi.stl", document.as_bytes())
            .unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::LimitExceeded { resource: actual, .. } if *actual == resource)
        );
    }
}

#[test]
fn malformed_counts_and_components_fail_in_either_mode() {
    let valid = binary(1);
    let mut excessive = valid.clone();
    excessive[80..84].copy_from_slice(&u32::MAX.to_le_bytes());
    let mut non_finite = valid.clone();
    non_finite[96..100].copy_from_slice(&f32::INFINITY.to_le_bytes());
    let ascii_non_finite = solid("part").replace("normal 2", "normal NaN");
    let ascii_incomplete_facet = solid("part").replace("vertex 0 1 0\n", "");
    for mode in [ImportMode::Lenient, ImportMode::Strict] {
        for (bytes, span) in [
            (&valid[..valid.len() - 1], 80..84),
            (excessive.as_slice(), 80..84),
            (non_finite.as_slice(), 96..100),
        ] {
            let error = Importer::default()
                .with_mode(mode)
                .read_bytes("broken.stl", bytes)
                .unwrap_err();
            let ImportErrorKind::InvalidData {
                location: Some(location),
                ..
            } = error.kind()
            else {
                panic!("expected a located binary record error, got {error:?}");
            };
            assert_eq!(location.byte_span, Some(span));
        }
        for document in [&ascii_non_finite, &ascii_incomplete_facet] {
            assert!(
                Importer::default()
                    .with_mode(mode)
                    .read_bytes("broken.stl", document.as_bytes())
                    .is_err()
            );
        }
    }

    let error = Importer::default()
        .with_limits(ImportLimits {
            max_vertices: 2,
            ..Default::default()
        })
        .read_bytes("limited.stl", &non_finite)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "vertices",
            ..
        }
    ));
}

#[test]
fn binary_decode_polls_cancellation_between_batches() {
    let token = CancellationToken::new();
    let observed = Arc::new(AtomicUsize::new(0));
    let observed_in_callback = observed.clone();
    let token_in_callback = token.clone();
    let error = Importer::default()
        .with_cancellation(token)
        .with_progress(move |event| {
            if event.stage == "stl-binary"
                && observed_in_callback.fetch_add(1, Ordering::Relaxed) == 1
            {
                token_in_callback.cancel();
            }
        })
        .read_bytes("large.stl", &binary(1_400))
        .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
    assert_eq!(observed.load(Ordering::Relaxed), 2);
}
