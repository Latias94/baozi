mod common;

use baozi_core::{
    AttributeData, AttributeDomain, AttributeElement, AttributeSemanticRef, MaterialAssignment,
    PrimitiveRef, SourceObjectKind, SourceObjectLocatorRef,
};
use baozi_import::ResourceKind;
use baozi_postprocess::{
    ExistingNormals, NormalMode, NormalOptions, PostProcessControl, PostProcessRunDisposition,
    TangentPolicy, generate_normals, list_vertices, triangle_vertices,
};
use common::{BinaryFacet, ascii_triangle, binary_stl, import_bytes};

const POSITIONS: [f32; 18] = [
    -0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, -0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0,
];
const NORMALS: [f32; 6] = [2.0, -3.0, 4.0, -0.0, 0.0, -2.0];
const ASCII: &[u8] = b"solid coincident\n\
    facet normal 2 -3 4\nouter loop\n\
    vertex -0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\n\
    facet normal -0 0 -2\nouter loop\n\
    vertex -0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\n\
    endsolid coincident\n";

fn binary_facets() -> [BinaryFacet; 2] {
    [
        BinaryFacet {
            normal: [2.0, -3.0, 4.0],
            vertices: [[-0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            attribute: 0,
        },
        BinaryFacet {
            normal: [-0.0, 0.0, -2.0],
            vertices: [[-0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            attribute: 0,
        },
    ]
}

fn assert_source_facets(primitive: PrimitiveRef<'_>) {
    assert_eq!(primitive.vertex_count(), 6);
    assert_eq!(primitive.corner_count(), 6);
    assert_eq!(primitive.face_count(), 2);
    assert!(primitive.indices().is_none());
    assert!(primitive.authored_material().is_none());
    assert!(matches!(
        primitive.material_assignment(),
        MaterialAssignment::ImplicitDefault(_)
    ));
    assert!(primitive.effective_material().is_some());
    assert!(primitive.normals(AttributeDomain::Vertex).is_none());
    assert!(primitive.normals(AttributeDomain::Corner).is_none());
    let positions = primitive.positions().unwrap();
    let AttributeData::DenseF32 { lanes: 3, values } = positions.data() else {
        panic!("source positions remain dense F32 XYZ")
    };
    assert_eq!(
        values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
        POSITIONS.map(f32::to_bits)
    );
    let normals = primitive.normals(AttributeDomain::Face).unwrap();
    assert_eq!(normals.len(), 2);
    let AttributeData::DenseF32 { lanes: 3, values } = normals.data() else {
        panic!("each source facet owns one F32 XYZ normal")
    };
    assert_eq!(
        values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
        NORMALS.map(f32::to_bits)
    );
}

#[test]
fn coincident_ascii_and_binary_facets_retain_source_domains_and_exact_scalar_bits() {
    let binary = binary_stl(b"facet domains", &binary_facets());
    for (source, bytes) in [
        ("facets-ascii.stl", ASCII),
        ("facets-binary.stl", binary.as_slice()),
    ] {
        let report = import_bytes(source, bytes).unwrap();
        assert!(report.diagnostics().is_empty());
        assert!(report.loss_evidence().is_empty());
        let scene = report.scene();
        let mesh = scene.meshes().next().unwrap();
        let primitive = mesh.primitives().next().unwrap();
        assert_source_facets(primitive);
        let origin = scene
            .source_origin(mesh.metadata_owner())
            .unwrap()
            .expect("ASCII and binary meshes retain their actual source object");
        assert_eq!(
            scene.source_origin(primitive.metadata_owner()).unwrap(),
            Some(origin)
        );
        assert_eq!(origin.resource().identity(), source);
        assert_eq!(
            origin.locator(),
            SourceObjectLocatorRef::Indexed {
                kind: SourceObjectKind::Mesh,
                index: 0,
            }
        );
    }
}

#[test]
fn omitted_empty_solids_do_not_renumber_later_source_solids() {
    let source = format!(
        "solid empty\nendsolid empty\n{}solid empty\nendsolid empty\n{}",
        ascii_triangle("same name"),
        ascii_triangle("same name"),
    );
    let report = import_bytes("solid-ordinals.stl", source.as_bytes()).unwrap();
    assert_eq!(report.diagnostics().len(), 2);
    let scene = report.scene();
    assert_eq!(scene.mesh_count(), 2);
    assert_eq!(scene.source_identity_count(), 2);
    assert_eq!(scene.profile_resource_count(), 1);
    for (mesh, ordinal) in scene.meshes().zip([1, 3]) {
        assert_eq!(mesh.name(), Some("same name"));
        assert_eq!(mesh.morph_target_count(), 0);
        assert!(mesh.default_morph_weights().is_empty());
        let primitive = mesh.primitives().next().unwrap();
        assert_eq!(primitive.morph_target_count(), 0);
        assert!(primitive.influences().is_none());
        for owner in [mesh.metadata_owner(), primitive.metadata_owner()] {
            let source = scene
                .source_origin(owner)
                .unwrap()
                .expect("a retained solid keeps its direct source declaration");
            assert_eq!(source.resource().identity(), "solid-ordinals.stl");
            assert_eq!(source.format(), baozi_format_stl::FORMAT_ID);
            assert_eq!(
                source.locator(),
                SourceObjectLocatorRef::Indexed {
                    kind: SourceObjectKind::Mesh,
                    index: ordinal
                }
            );
        }
        for attribute in primitive.attributes() {
            assert!(
                scene
                    .source_origin(attribute.metadata_owner())
                    .unwrap()
                    .is_none()
            );
        }
    }
    for instance in scene.mesh_instances() {
        assert!(instance.skin().is_none());
        assert!(instance.morph_weights().is_none());
    }
    for owner in [
        scene.metadata_owner(),
        scene.materials().next().unwrap().metadata_owner(),
    ]
    .into_iter()
    .chain(scene.nodes().map(|node| node.metadata_owner()))
    .chain(
        scene
            .mesh_instances()
            .map(|instance| instance.metadata_owner()),
    ) {
        assert!(scene.source_origin(owner).unwrap().is_none());
    }
    for (source, ordinal) in scene.source_identities().zip([1, 3]) {
        assert_eq!(source.resource().identity(), "solid-ordinals.stl");
        assert_eq!(source.format(), baozi_format_stl::FORMAT_ID);
        assert_eq!(
            source.locator(),
            SourceObjectLocatorRef::Indexed {
                kind: SourceObjectKind::Mesh,
                index: ordinal,
            }
        );
    }
    let observations = report.resources();
    assert_eq!(observations.acquired().len(), 1);
    let primary = observations
        .resource(observations.primary())
        .expect("the complete STL input remains an acquired primary resource");
    assert_eq!(primary.kind(), ResourceKind::Primary);
    assert_eq!(primary.identity().value().as_str(), "solid-ordinals.stl");
    assert_eq!(primary.byte_length(), source.len() as u64);
    // SHA-256 includes the omitted empty solids as well as both retained declarations.
    assert_eq!(
        primary.content_digest().as_bytes(),
        [
            0x75, 0x03, 0x33, 0xfe, 0x35, 0x50, 0x7c, 0x71, 0x17, 0x3b, 0xd2, 0x53, 0xa6, 0x9c,
            0x92, 0x46, 0x65, 0xb0, 0x57, 0x49, 0x7a, 0x20, 0xb6, 0xe6, 0xb4, 0xac, 0xcd, 0x31,
            0x4f, 0x0c, 0x6c, 0xa4,
        ]
    );
}

fn assert_draw_tuples(primitive: PrimitiveRef<'_>, generated: bool) {
    let normal_domain = if generated {
        AttributeDomain::Corner
    } else {
        AttributeDomain::Face
    };
    for layout in [
        triangle_vertices(primitive).unwrap(),
        list_vertices(primitive).unwrap(),
    ] {
        assert_eq!(layout.len(), 6);
        for (corner, tuple) in layout.vertices().enumerate() {
            let face = corner / 3;
            assert_eq!(tuple.source_vertex().index, corner as u32);
            assert_eq!(tuple.source_corner().index, corner as u32);
            assert_eq!(tuple.source_face().index, face as u32);
            for (semantic, domain, expected) in [
                (
                    AttributeSemanticRef::Position,
                    AttributeDomain::Vertex,
                    &POSITIONS[3 * corner..3 * corner + 3],
                ),
                (
                    AttributeSemanticRef::Normal,
                    normal_domain,
                    if generated {
                        &[0.0, 0.0, 1.0]
                    } else {
                        &NORMALS[3 * face..3 * face + 3]
                    },
                ),
                (
                    AttributeSemanticRef::Color(0),
                    AttributeDomain::Face,
                    if face == 0 {
                        &[1.0, 0.0, 0.0, 1.0]
                    } else {
                        &[0.0, 1.0, 0.0, 1.0]
                    },
                ),
            ] {
                let AttributeElement::F32(actual) =
                    tuple.attribute(semantic, domain).unwrap().element()
                else {
                    panic!("STL tuples preserve F32 fields")
                };
                assert_eq!(
                    actual.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
                    expected.iter().map(|v| v.to_bits()).collect::<Vec<_>>()
                );
            }
        }
    }
}

#[test]
fn face_fields_follow_draw_tuples_and_explicit_normal_policies() {
    let mut facets = binary_facets();
    facets[0].attribute = 0xfc00;
    facets[1].attribute = 0x83e0;
    let report = import_bytes("facet-operations.stl", &binary_stl(b"colors", &facets)).unwrap();
    let (mut scene, import_evidence) = report.into_parts();
    drop(import_evidence);
    let generation = scene.generation();
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    assert_source_facets(primitive);
    assert_draw_tuples(primitive, false);
    let origin = scene
        .source_origin(primitive.metadata_owner())
        .unwrap()
        .expect("direct source facts outlive the import evidence");
    assert_eq!(origin.resource().identity(), "facet-operations.stl");
    let target = primitive.id();
    let report = generate_normals(
        &mut scene,
        target,
        NormalOptions::default(),
        TangentPolicy::Preserve,
        PostProcessControl::default(),
    )
    .unwrap();
    assert_eq!(report.disposition(), PostProcessRunDisposition::Unchanged);
    assert_eq!(scene.generation(), generation);
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    assert_source_facets(primitive);
    let target = primitive.id();
    generate_normals(
        &mut scene,
        target,
        NormalOptions {
            mode: NormalMode::Flat,
            existing: ExistingNormals::Replace,
        },
        TangentPolicy::Preserve,
        PostProcessControl::default(),
    )
    .unwrap();
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    assert_eq!(primitive.vertex_count(), 6);
    assert!(primitive.indices().is_none());
    assert!(primitive.normals(AttributeDomain::Face).is_none());
    assert_eq!(primitive.normals(AttributeDomain::Corner).unwrap().len(), 6);
    assert!(matches!(
        primitive.material_assignment(),
        MaterialAssignment::ImplicitDefault(_)
    ));
    assert_eq!(
        primitive
            .attribute(AttributeSemanticRef::Color(0), AttributeDomain::Face)
            .unwrap()
            .len(),
        2
    );
    assert_draw_tuples(primitive, true);
}
