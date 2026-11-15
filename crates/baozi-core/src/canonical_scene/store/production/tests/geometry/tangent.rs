use super::*;
use crate::ExtensionSchemaId;
use crate::attribute::{
    TangentBasisConvention, TangentConventions, TangentConventionsValidationError,
    TangentHandednessEncoding,
};

#[test]
fn checked_writer_rejects_incompatible_mikk_encoding_and_non_tangent_declarations() {
    let positions = [0.0_f32; 9];
    let tangents = [1.0_f32; 12];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::TriangleList,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 2),
    )];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    for encoding in [
        TangentHandednessEncoding::Unknown,
        TangentHandednessEncoding::Namespaced {
            schema_id: ExtensionSchemaId::new("test:sign", 1).unwrap(),
        },
    ] {
        let attributes = [
            GeometryAttributeAuthoring::f32(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                &positions,
                Presence::Absent,
            ),
            GeometryAttributeAuthoring::f32(
                AttributeSemantic::Tangent,
                AttributeDomain::Vertex,
                4,
                &tangents,
                Presence::Absent,
            )
            .with_tangent_conventions(TangentConventions {
                basis: TangentBasisConvention::MikkTspace,
                encoding,
            }),
        ];
        assert!(matches!(
            reject_geometry(
                GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &[]),
                0
            ),
            GeometryAuthoringSemanticError::TangentConventions {
                attribute: 1,
                source: TangentConventionsValidationError::MikkTspaceRequiresSignInW,
            }
        ));
    }
    let attributes = [GeometryAttributeAuthoring::f32(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        &positions,
        Presence::Absent,
    )
    .with_tangent_conventions(TangentConventions::UNKNOWN)];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::TriangleList,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    )];
    assert!(matches!(
        reject_geometry(
            GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &[]),
            0
        ),
        GeometryAuthoringSemanticError::TangentConventions {
            attribute: 0,
            source: TangentConventionsValidationError::UnexpectedConventions,
        }
    ));
}

#[test]
fn vertex_and_corner_tangents_retain_independent_inline_declarations() {
    use crate::canonical_scene::store::typed_storage::{
        StoredTangentBasis, StoredTangentConventions, StoredTangentEncoding,
    };
    let positions = [0.0_f32; 9];
    let tangents = [1.0_f32; 12];
    let attributes = [
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &positions,
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Tangent,
            AttributeDomain::Vertex,
            4,
            &tangents,
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Tangent,
            AttributeDomain::Corner,
            4,
            &tangents,
            Presence::Absent,
        )
        .with_tangent_conventions(TangentConventions {
            basis: TangentBasisConvention::TriangleUvDerivative,
            encoding: TangentHandednessEncoding::SignInW,
        }),
    ];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::TriangleList,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 3),
    )];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let retained = build_geometry(
        GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &[]),
        &[],
    );
    let storage = &retained;
    assert_eq!(
        storage.primitives()[0].attributes()[0].tangent_conventions,
        None
    );
    assert_eq!(
        storage.primitives()[0].attributes()[1].tangent_conventions,
        Some(StoredTangentConventions::UNKNOWN)
    );
    assert_eq!(
        storage.primitives()[0].attributes()[2].tangent_conventions,
        Some(StoredTangentConventions {
            basis: StoredTangentBasis::TriangleUvDerivative,
            encoding: StoredTangentEncoding::SignInW,
        })
    );
    assert!(storage.names().is_empty());
}

#[test]
fn tangent_schema_names_versions_and_mesh_name_presence_are_retained_exactly() {
    use crate::canonical_scene::store::typed_storage::{StoredTangentBasis, StoredTangentEncoding};
    let positions = [0.0_f64; 9];
    let tangents = [-0.0_f64; 12];
    let basis = "test:triangle-basis";
    let encoding = "test:bitangent-sign";
    let attributes = [
        GeometryAttributeAuthoring::f64(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &positions,
        ),
        GeometryAttributeAuthoring::f64(
            AttributeSemantic::Tangent,
            AttributeDomain::Corner,
            4,
            &tangents,
        )
        .with_tangent_conventions(TangentConventions {
            basis: TangentBasisConvention::Namespaced {
                schema_id: ExtensionSchemaId::new(basis, 2).unwrap(),
            },
            encoding: TangentHandednessEncoding::Namespaced {
                schema_id: ExtensionSchemaId::new(encoding, 3).unwrap(),
            },
        }),
    ];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::TriangleList,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 2),
    )];
    for name in [
        Presence::Absent,
        Presence::Present(""),
        Presence::Present("模型 mesh"),
    ] {
        let mesh = GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1));
        let meshes = [match name {
            Presence::Absent => mesh,
            Presence::Present(name) => mesh.with_name(name),
        }];
        let input = GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &[]);
        let construction = measure(input);
        let name_len = match name {
            Presence::Absent => 0,
            Presence::Present(name) => name.len(),
        };
        let bytes = basis.len() + encoding.len() + name_len;
        assert_eq!(construction.name_bytes(), bytes);
        assert_eq!(
            construction.canonical_bytes(),
            expected_geometry_bytes([1, 1, 2, 0], [0, 21, 0, 0], bytes, 0, 1)
        );
        let mut operation = fixture_operation();
        let retained = operation
            .with_output_execution(|execution| construction.retain(execution, &[]))
            .unwrap();
        let retained = finish_output(operation, retained);
        let storage = &retained;
        let conventions = storage.primitives()[0].attributes()[1]
            .tangent_conventions
            .unwrap();
        let StoredTangentBasis::Namespaced {
            name: basis_name,
            version,
        } = conventions.basis
        else {
            panic!("basis schema")
        };
        assert_eq!(version.get(), 2);
        assert_eq!(basis_name.get(storage.primitives()[0].names()), Some(basis));
        let StoredTangentEncoding::Namespaced {
            name: encoding_name,
            version,
        } = conventions.encoding
        else {
            panic!("encoding schema")
        };
        assert_eq!(version.get(), 3);
        assert_eq!(
            encoding_name.get(storage.primitives()[0].names()),
            Some(encoding)
        );
        assert_eq!(
            storage.logical_meshes()[0]
                .name
                .map(|range| range.get(storage.names()).unwrap()),
            match name {
                Presence::Absent => None,
                Presence::Present(name) => Some(name),
            }
        );
        let StoredAttributePayload::DenseF64(values) =
            storage.primitives()[0].attributes()[1].payload.as_ref()
        else {
            panic!("F64 tangent")
        };
        assert!(
            values
                .iter()
                .all(|value| value.to_bits() == (-0.0_f64).to_bits())
        );
    }
}
