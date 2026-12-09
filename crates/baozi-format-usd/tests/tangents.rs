use baozi_core::{AttributeDomain, TangentAttribute, TangentBasis};
use baozi_format_usd::UsdImporter;
use baozi_import::{ImportMode, Importer};

#[test]
fn reads_signed_indexed_corner_tangents_and_three_component_vertex_tangents() {
    let source = br#"#usda 1.0
def Mesh "Corners" {
    uniform token orientation = "leftHanded"
    point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
    int[] faceVertexCounts = [3]
    int[] faceVertexIndices = [2, 0, 1]
    uniform token subdivisionScheme = "none"
    float4[] primvars:tangents = [(0, 1, 0, -1), (1, 0, 0, 1)] (interpolation = "faceVarying")
    int[] primvars:tangents:indices = [1, 1, 0]
}
def Mesh "Vertices" {
    point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
    int[] faceVertexCounts = [3]
    int[] faceVertexIndices = [0, 1, 2]
    uniform token subdivisionScheme = "none"
    vector3f[] primvars:tangents = [(1, 0, 0), (0, 1, 0), (-1, 0, 0)] (interpolation = "vertex")
}
"#;
    let report = Importer::default()
        .with_format(UsdImporter)
        .with_mode(ImportMode::Strict)
        .read_bytes("tangents.usda", source)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    for (index, domain, values) in [
        (
            0,
            AttributeDomain::Corner,
            [
                [1.0, 0.0, 0.0, 1.0],
                [0.0, 1.0, 0.0, -1.0],
                [1.0, 0.0, 0.0, 1.0],
            ],
        ),
        (
            1,
            AttributeDomain::Vertex,
            [
                [1.0, 0.0, 0.0, 1.0],
                [0.0, 1.0, 0.0, 1.0],
                [-1.0, 0.0, 0.0, 1.0],
            ],
        ),
    ] {
        let part = &report.scene.meshes[index].primitives[0];
        if domain == AttributeDomain::Corner {
            assert_eq!(part.indices.as_deref(), Some([2, 1, 0].as_slice()));
        }
        assert_eq!(
            part.tangents,
            Some(TangentAttribute::new(
                domain,
                values.to_vec(),
                TangentBasis::SignInW
            ))
        );
    }
}
