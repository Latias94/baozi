use baozi_core::{AttributeDomain, MeshInstanceId, MorphDelta, Scene, TexcoordValues};
use baozi_eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose};
use baozi_format_usd::UsdImporter;
use baozi_import::{ImportErrorKind, ImportLimits, ImportMode, Importer};

const NORMAL_OFFSETS: &str = "uniform vector3f[] normalOffsets = [(0, 1, 0)]";
const MATERIAL_SUBSETS: &str = r#"
        uniform token subsetFamily:materialBind:familyType = "partition"
        def GeomSubset "Front" (prepend apiSchemas = ["MaterialBindingAPI"]) {
            uniform token elementType = "face"
            uniform token familyName = "materialBind"
            int[] indices = [0, 1]
            rel material:binding = </Rig/Red>
        }
        def GeomSubset "Side" (prepend apiSchemas = ["MaterialBindingAPI"]) {
            uniform token elementType = "face"
            uniform token familyName = "materialBind"
            int[] indices = [2]
            rel material:binding = </Rig/Blue>
        }
"#;

fn layer(subsets: &str, normal_offsets: &str) -> String {
    let identity = "((1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (0, 0, 0, 1))";
    format!(
        r#"#usda 1.0
def SkelRoot "Rig" (prepend apiSchemas = ["SkelBindingAPI"]) {{
    def Skeleton "Skeleton" (prepend apiSchemas = ["SkelBindingAPI"]) {{
        uniform token[] joints = ["Root", "Root/Tip"]
        uniform matrix4d[] bindTransforms = [{identity}, {identity}]
        uniform matrix4d[] restTransforms = [{identity}, ((1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (1, 0, 0, 1))]
    }}
    def SkelAnimation "Motion" {{
        uniform token[] blendShapes = ["Lift"]
        float[] blendShapeWeights = [1]
    }}
    def Material "Red" {{
        token outputs:surface.connect = </Rig/Red/Surface.outputs:surface>
        def Shader "Surface" {{
            uniform token info:id = "UsdPreviewSurface"
            color3f inputs:diffuseColor = (1, 0, 0)
            token outputs:surface
        }}
    }}
    def Material "Blue" {{
        token outputs:surface.connect = </Rig/Blue/Surface.outputs:surface>
        def Shader "Surface" {{
            uniform token info:id = "UsdPreviewSurface"
            color3f inputs:diffuseColor = (0, 0, 1)
            token outputs:surface
        }}
    }}
    def Mesh "Panel" (prepend apiSchemas = ["SkelBindingAPI"]) {{
        uniform token subdivisionScheme = "none"
        point3f[] points = [(0, 0, 0), (1, 0, 0), (8, 8, 8), (0, 1, 0),
                            (0, 0, 1), (2, 0, 0), (2, 1, 0), (-7, -3, -2)]
        int[] faceVertexCounts = [3, 3, 3]
        int[] faceVertexIndices = [0, 1, 3, 0, 3, 4, 1, 5, 6]
        normal3f[] normals = [(0, 0, 1), (1, 0, 0), (0, 0, 1)] (interpolation = "uniform")
        texCoord2f[] primvars:st = [(0, 0), (1, 0), (2, 0), (3, 0), (4, 0), (5, 0), (6, 0), (7, 0)] (interpolation = "vertex")
        texCoord2f[] primvars:uv = [(0, 1), (1, 1), (2, 1), (3, 1), (4, 1), (5, 1), (6, 1), (7, 1), (8, 1)] (interpolation = "faceVarying")
        color3f[] primvars:displayColor = [(1, 0, 0), (0, 1, 0), (0, 0, 1)] (interpolation = "uniform")
        rel skel:skeleton = <../Skeleton>
        rel skel:animationSource = <../Motion>
        int[] primvars:skel:jointIndices = [0, 0, 1, 0, 0, 0, 0, 0] (interpolation = "vertex"; elementSize = 1)
        float[] primvars:skel:jointWeights = [1, 1, 1, 1, 1, 1, 1, 1] (interpolation = "vertex"; elementSize = 1)
        uniform token[] skel:blendShapes = ["Lift"]
        rel skel:blendShapeTargets = <Lift>
        def BlendShape "Lift" {{
            uniform int[] pointIndices = [2]
            uniform vector3f[] offsets = [(0, 2, 0)]
            {normal_offsets}
        }}
        {subsets}
    }}
}}
"#
    )
}

fn importer() -> Importer {
    Importer::default()
        .with_format(UsdImporter)
        .with_mode(ImportMode::Strict)
}

fn strict(subsets: &str, normal_offsets: &str) -> Scene {
    let report = importer()
        .read_bytes(
            "subset_points.usda",
            layer(subsets, normal_offsets).as_bytes(),
        )
        .unwrap();
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    report.scene.validate().unwrap();
    report.scene
}

#[test]
fn material_subsets_keep_unused_points_once_and_preserve_attribute_domains() {
    let scene = strict(MATERIAL_SUBSETS, "");
    let bounds = scene.compute_bounds().unwrap();
    assert_eq!(bounds.min.to_array(), [-7.0, -3.0, -2.0]);
    assert_eq!(bounds.max.to_array(), [8.0, 8.0, 8.0]);

    let [front, side] = scene.meshes[0].primitives.as_slice() else {
        panic!("expected two material primitives");
    };
    assert_eq!(scene[front.material.unwrap()].name.as_deref(), Some("Red"));
    assert_eq!(scene[side.material.unwrap()].name.as_deref(), Some("Blue"));
    assert_eq!(front.indices.as_deref(), Some(&[0, 1, 2, 0, 2, 3][..]));
    assert_eq!(side.indices.as_deref(), Some(&[0, 1, 2][..]));
    assert_eq!(
        &front.positions.as_f32().unwrap()[4..],
        &[[8.0, 8.0, 8.0], [-7.0, -3.0, -2.0]]
    );
    assert_eq!(side.positions.len(), 3);
    for (part, sources, corners, colors) in [
        (
            front,
            &[0, 1, 3, 4, 2, 7][..],
            0..6,
            &[[1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 1.0]][..],
        ),
        (side, &[1, 5, 6][..], 6..9, &[[0.0, 0.0, 1.0, 1.0]][..]),
    ] {
        assert_eq!(part.texcoords[0].domain, AttributeDomain::Vertex);
        assert_eq!(
            part.texcoords[0].values,
            TexcoordValues::Vec2(sources.iter().map(|&point| [point as f32, 0.0]).collect())
        );
        assert_eq!(part.texcoords[1].domain, AttributeDomain::Corner);
        assert_eq!(
            part.texcoords[1].values,
            TexcoordValues::Vec2(corners.map(|corner| [corner as f32, 1.0]).collect())
        );
        assert_eq!(part.colors[0].domain, AttributeDomain::Face);
        assert_eq!(part.colors[0].values, colors);
    }
}

#[test]
fn normal_seams_keep_unused_points_with_their_skin_and_morph_rows() {
    for (subsets, vertex) in [(MATERIAL_SUBSETS, 6), ("", 8)] {
        let scene = strict(subsets, NORMAL_OFFSETS);
        let primitive = &scene.meshes[0].primitives[0];
        assert_eq!(primitive.positions.len(), vertex + 2);
        assert_eq!(
            primitive.influences.as_ref().unwrap().row(vertex),
            Some((&[1][..], &[1.0][..]))
        );

        let normals = primitive.normals.as_ref().unwrap();
        assert_eq!(normals.domain, AttributeDomain::Vertex);
        assert_eq!(normals.values[0], [0.0, 0.0, 1.0]);
        assert_eq!(normals.values[3], [1.0, 0.0, 0.0]);
        assert_eq!(&normals.values[vertex..], &[[0.0; 3]; 2]);
        assert_eq!(
            primitive.morph_deltas[0].positions,
            Some(MorphDelta::Sparse {
                indices: vec![vertex as u32],
                values: vec![[0.0, 2.0, 0.0]],
            })
        );

        let evaluator = SceneEvaluator::new();
        let pose = ScenePose::from_rest(&scene).unwrap();
        let mut evaluated = EvaluatedPrimitive::default();
        evaluator
            .deform_primitive_at(&scene, &pose, MeshInstanceId(0), 0, 0, &mut evaluated)
            .unwrap();
        assert_eq!(evaluated.positions[vertex], [9.0, 10.0, 8.0]);
        assert_eq!(evaluated.normals().unwrap()[vertex], [0.0, 1.0, 0.0]);
        let bounds = evaluator
            .compute_animated_bounds(&scene, &pose)
            .unwrap()
            .unwrap();
        assert_eq!(bounds.max.to_array(), [9.0, 10.0, 8.0]);
    }
}

#[test]
fn subset_points_and_seam_duplicates_share_the_vertex_quota() {
    for (normal_offsets, projected_vertices) in [("", 9), (NORMAL_OFFSETS, 11)] {
        let source = layer(MATERIAL_SUBSETS, normal_offsets);
        let read = |max_vertices| {
            importer()
                .with_limits(
                    ImportLimits::default()
                        .with_max_vertices(max_vertices)
                        .with_max_indices(9),
                )
                .read_bytes("subset_points.usda", source.as_bytes())
        };
        let Err(error) = read(projected_vertices - 1) else {
            panic!("vertex quota accepted a mesh with {projected_vertices} projected vertices");
        };
        assert!(
            matches!(
                error.kind(),
                ImportErrorKind::LimitExceeded {
                    resource: "vertices",
                    ..
                }
            ),
            "{error}"
        );
        read(projected_vertices).unwrap();
    }
}
