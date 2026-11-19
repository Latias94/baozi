mod common;

use baozi_core::{AlphaMode, AttributeData, AttributeDomain, AttributeSemanticRef};
use baozi_import::ImportReport;
use common::{BinaryFacet, binary_stl, import_bytes};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error + Send + Sync>>;

fn facet(attribute: u16) -> BinaryFacet {
    BinaryFacet {
        attribute,
        ..BinaryFacet::unit_triangle()
    }
}

fn assert_rgba(actual: [f32; 4], expected: [f32; 4]) {
    for (lane, (actual, expected)) in actual.into_iter().zip(expected).enumerate() {
        assert!(
            (actual - expected).abs() <= 1e-6,
            "RGBA lane {lane}: expected {expected}, got {actual}"
        );
    }
}

fn assert_composition(
    report: &ImportReport,
    expected_material: [f32; 4],
    expected_facets: &[[f32; 4]],
    has_face_colors: bool,
    expected_alpha: AlphaMode,
) {
    // The common import helper uses strict conformance and preserve-or-fail loss policy.
    assert!(report.diagnostics().is_empty());
    assert!(report.loss_evidence().is_empty());
    let scene = report.scene();
    assert_eq!(scene.material_count(), 1);
    assert_eq!(scene.mesh_count(), 1);
    assert_eq!(scene.primitive_count(), 1);
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    assert_eq!(primitive.vertex_count() as usize, 3 * expected_facets.len());
    let material = primitive
        .effective_material()
        .expect("STL material binding");
    assert_eq!(material.alpha_mode(), expected_alpha);
    let factors = material.factors();
    assert!(factors.legacy().is_none());
    let (base_rgb, base_alpha) = factors
        .pbr_metallic_roughness()
        .expect("STL base-color factors")
        .base_color();
    for (actual, expected) in base_rgb.into_iter().zip(expected_material) {
        assert!((actual - expected).abs() <= 1e-6);
    }
    assert_eq!(base_alpha, f64::from(expected_material[3]));

    let colors = primitive.attribute(AttributeSemanticRef::Color(0), AttributeDomain::Face);
    assert_eq!(colors.is_some(), has_face_colors);
    let colors = colors.map(|attribute| {
        assert_eq!(attribute.domain(), AttributeDomain::Face);
        assert_eq!(attribute.len(), expected_facets.len());
        match attribute.data() {
            AttributeData::DenseF32 { lanes: 4, values } => {
                assert_eq!(values.len(), 4 * expected_facets.len());
                values
            }
            payload => panic!("expected dense RGBA face colors, got {payload:?}"),
        }
    });

    // Evaluate the retained material factor and each retained face color together.
    for (face_index, expected) in expected_facets.iter().copied().enumerate() {
        let face_color: [f32; 4] = colors.map_or([1.0; 4], |values| {
            values[face_index * 4..face_index * 4 + 4]
                .try_into()
                .unwrap()
        });
        if has_face_colors {
            assert_rgba(face_color, expected);
        }
        for lane in 0..3 {
            let combined = base_rgb[lane] * face_color[lane];
            assert!((combined - expected[lane]).abs() <= 1e-6, "RGB lane {lane}");
        }
        let combined_alpha = base_alpha * f64::from(face_color[3]);
        assert!((combined_alpha - f64::from(expected[3])).abs() <= 1e-6);
    }
}

#[test]
fn uncolored_stl_uses_neutral_material_without_face_colors() -> TestResult {
    let bytes = binary_stl(b"binary", &[facet(0), facet(0x7fff)]);
    let report = import_bytes("uncolored.stl", &bytes)?;

    assert_composition(&report, [1.0; 4], &[[1.0; 4]; 2], false, AlphaMode::Opaque);
    Ok(())
}

#[test]
fn object_color_without_facet_colors_is_applied_once() -> TestResult {
    for alpha in [0, 97, 255] {
        let bytes = binary_stl(
            &[b'C', b'O', b'L', b'O', b'R', b'=', 64, 128, 192, alpha],
            &[facet(0), facet(0x7fff)],
        );
        let report = import_bytes("object-color.stl", &bytes)?;
        let source = [
            64.0 / 255.0,
            128.0 / 255.0,
            192.0 / 255.0,
            f32::from(alpha) / 255.0,
        ];
        let alpha_mode = if alpha == 255 {
            AlphaMode::Opaque
        } else {
            AlphaMode::Blend
        };

        assert_composition(&report, source, &[source; 2], false, alpha_mode);
    }
    Ok(())
}

#[test]
fn mixed_magics_colors_override_object_fallback_without_multiplying_rgba() -> TestResult {
    for alpha in [0, 128, 255] {
        let bytes = binary_stl(
            &[b'C', b'O', b'L', b'O', b'R', b'=', 0, 96, 192, alpha],
            &[
                facet(0),
                facet(0x8000 | 19 | (7 << 5) | (3 << 10)),
                facet(0x7fff),
                facet(0x8000),
            ],
        );
        let report = import_bytes("mixed-magics.stl", &bytes)?;
        let fallback = [0.0, 96.0 / 255.0, 192.0 / 255.0, f32::from(alpha) / 255.0];
        let source = [
            fallback,
            [19.0 / 31.0, 7.0 / 31.0, 3.0 / 31.0, 1.0],
            fallback,
            [0.0, 0.0, 0.0, 1.0],
        ];
        let alpha_mode = if alpha == 255 {
            AlphaMode::Opaque
        } else {
            AlphaMode::Blend
        };

        assert_composition(&report, [1.0; 4], &source, true, alpha_mode);
    }
    Ok(())
}

#[test]
fn binary_fields_preserve_bits_and_color_fallback_across_source_reads() -> TestResult {
    let facets: Vec<_> = (0..12)
        .map(|index| BinaryFacet {
            normal: [-0.0, index as f32, f32::from_bits(index + 1)],
            vertices: [
                [-0.0, f32::from_bits(index + 1), index as f32],
                [index as f32 + 1.0, 0.0, 0.0],
                [index as f32, 1.0, 0.0],
            ],
            attribute: if index % 2 == 0 { 0x801f } else { 0 },
        })
        .collect();
    let bytes = binary_stl(b"COLOR=\x40\x80\xc0\x61", &facets);
    let report = import_bytes("cross-field-reads.stl", &bytes)?;
    let expected_colors: Vec<_> = (0..12)
        .map(|index| {
            if index % 2 == 0 {
                [1.0, 0.0, 0.0, 1.0]
            } else {
                [64.0 / 255.0, 128.0 / 255.0, 192.0 / 255.0, 97.0 / 255.0]
            }
        })
        .collect();
    assert_composition(&report, [1.0; 4], &expected_colors, true, AlphaMode::Blend);
    let primitive = report
        .scene()
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap();
    assert_eq!(primitive.face_count(), 12);
    for (field, expected) in [
        (
            primitive.positions().unwrap(),
            facets
                .iter()
                .flat_map(|facet| facet.vertices.as_flattened().iter().copied())
                .collect::<Vec<_>>(),
        ),
        (
            primitive.normals(AttributeDomain::Face).unwrap(),
            facets
                .iter()
                .flat_map(|facet| facet.normal)
                .collect::<Vec<_>>(),
        ),
    ] {
        let AttributeData::DenseF32 { lanes: 3, values } = field.data() else {
            panic!("binary fields must retain source F32 triples");
        };
        assert_eq!(field.len() * 3, expected.len());
        assert_eq!(
            values
                .iter()
                .map(|value| value.to_bits())
                .collect::<Vec<_>>(),
            expected
                .iter()
                .map(|value| value.to_bits())
                .collect::<Vec<_>>()
        );
    }
    Ok(())
}

#[test]
fn mixed_viscam_colors_use_white_fallback() -> TestResult {
    let bytes = binary_stl(
        b"binary",
        &[
            facet(0),
            facet(0x8000 | (19 << 10) | (7 << 5) | 3),
            facet(0x7fff),
            facet(0x8000),
        ],
    );
    let report = import_bytes("mixed-viscam.stl", &bytes)?;
    let source = [
        [1.0; 4],
        [19.0 / 31.0, 7.0 / 31.0, 3.0 / 31.0, 1.0],
        [1.0; 4],
        [0.0, 0.0, 0.0, 1.0],
    ];

    assert_composition(&report, [1.0; 4], &source, true, AlphaMode::Opaque);
    Ok(())
}

#[test]
fn all_magics_facet_colors_ignore_object_tint_and_transparency() -> TestResult {
    for alpha in [0, 113, 255] {
        let bytes = binary_stl(
            &[b'C', b'O', b'L', b'O', b'R', b'=', 32, 64, 128, alpha],
            &[
                facet(0x8000 | 19 | (7 << 5) | (3 << 10)),
                facet(0x8000 | 2 | (15 << 5) | (29 << 10)),
            ],
        );
        let report = import_bytes("all-magics.stl", &bytes)?;
        let source = [
            [19.0 / 31.0, 7.0 / 31.0, 3.0 / 31.0, 1.0],
            [2.0 / 31.0, 15.0 / 31.0, 29.0 / 31.0, 1.0],
        ];

        assert_composition(&report, [1.0; 4], &source, true, AlphaMode::Opaque);
    }
    Ok(())
}

#[test]
fn all_viscam_facet_colors_preserve_nonwhite_components() -> TestResult {
    let bytes = binary_stl(
        b"binary",
        &[
            facet(0x8000 | (19 << 10) | (7 << 5) | 3),
            facet(0x8000 | (2 << 10) | (15 << 5) | 29),
        ],
    );
    let report = import_bytes("all-viscam.stl", &bytes)?;
    let source = [
        [19.0 / 31.0, 7.0 / 31.0, 3.0 / 31.0, 1.0],
        [2.0 / 31.0, 15.0 / 31.0, 29.0 / 31.0, 1.0],
    ];

    assert_composition(&report, [1.0; 4], &source, true, AlphaMode::Opaque);
    Ok(())
}
