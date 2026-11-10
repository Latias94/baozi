mod common;

use baozi_core::{
    AttributeData, AttributeDomain, AttributeElement, AttributeSemanticRef, MaterialAssignment,
    PrimitiveRef, ProvenanceKindRef, SourceObjectKind, SourceObjectLocatorRef,
};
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
        let primitive = report
            .scene()
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap();
        assert_source_facets(primitive);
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
    for (mesh, ordinal) in scene.meshes().zip([1, 3]) {
        assert_eq!(mesh.name(), Some("same name"));
        assert_eq!(mesh.morph_target_count(), 0);
        assert!(mesh.default_morph_weights().is_empty());
        let primitive = mesh.primitives().next().unwrap();
        assert_eq!(primitive.morph_target_count(), 0);
        assert!(primitive.influences().is_none());
        for owner in [mesh.metadata_owner(), primitive.metadata_owner()]
            .into_iter()
            .chain(
                primitive
                    .attributes()
                    .map(|attribute| attribute.metadata_owner()),
            )
        {
            let sources = scene
                .owner_provenance(owner)
                .unwrap()
                .filter_map(|provenance| match provenance.kind() {
                    ProvenanceKindRef::Source(source) => Some(source.locator()),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(
                sources,
                [SourceObjectLocatorRef::Indexed {
                    kind: SourceObjectKind::Mesh,
                    index: ordinal
                }]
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
        let mut provenance = scene.owner_provenance(owner).unwrap();
        let ProvenanceKindRef::Source(source) = provenance.next().unwrap().kind() else {
            panic!("generated STL owners inherit the host's document source")
        };
        assert!(provenance.next().is_none());
        assert_eq!(
            source.locator(),
            SourceObjectLocatorRef::Indexed {
                kind: SourceObjectKind::Document,
                index: 0,
            }
        );
        assert!(source.content_digest().is_some());
    }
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
    let (scene, import_evidence) = report.into_parts();
    drop(import_evidence);
    let generation = scene.generation();
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    assert_source_facets(primitive);
    assert_draw_tuples(primitive, false);
    let target = primitive.id();
    let (scene, report) = generate_normals(
        scene,
        target,
        NormalOptions::default(),
        TangentPolicy::Preserve,
        PostProcessControl::default(),
    )
    .unwrap()
    .into_parts();
    assert_eq!(report.disposition(), PostProcessRunDisposition::Unchanged);
    assert_eq!(scene.generation(), generation);
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    assert_source_facets(primitive);
    let target = primitive.id();
    let scene = generate_normals(
        scene,
        target,
        NormalOptions {
            mode: NormalMode::Flat,
            existing: ExistingNormals::Replace,
        },
        TangentPolicy::Preserve,
        PostProcessControl::default(),
    )
    .unwrap()
    .into_parts()
    .0;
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
