use std::sync::Arc;

use baozi::{
    AssetPath, AttributeData, AttributeDomain, AttributeElement, AttributeRef,
    AttributeSemanticRef, Importer, MaterialAssignment, MemoryAssetIo, PrimitiveRef,
    SceneLookupError, TextureRole, TopologyKind,
    postprocess::{
        ExistingNormals, GeometryFieldEffects, NormalMode, NormalOptions, NormalOrientation,
        PostProcessControl, PostProcessOutcome, PostProcessRunDisposition, TangentPolicy,
        TrianglePreparationOptions, prepare_triangles,
    },
};
use baozi_asset_consumer::{ApplicationAsset, DrawBuffer, Result};

const OBJ: &[u8] = b"mtllib materials/palette.mtl
v 0 -0 0
v 2 0 0
v 2 2 0
v 0 2 0
v 3 0 0
v 4 0 0
v 3 1 0
v 0 0 2
v 1 0 2
v 0 1 2
vt -0 0.125
vt 0.875 -0
vt 1 0.875
vt 0.125 1
vt 0.25 0.375
vt 0.75 0.625
vt -0 0.5
vn -0 0 2
vn 0.25 -0 0.5
vn 0 1 0
vn -0.5 0 1
o selected
usemtl paint
f 1/1/1 2/2/2 3/3/3 4/4/4
usemtl accent
f 5/5 6/6 7/7
usemtl paint
l 1/7 2/6
l 4/2 3/5
o sibling
usemtl accent
f 8/4 9/5 10/6
";
const MTL: &[u8] = b"newmtl paint
Kd 1 0.125 0
map_Kd ../textures/paint.png
newmtl accent
Kd 0 0.25 1
map_Kd ../textures/accent.png
";
const PAINT: &[u8] = b"opaque encoded paint image";
const ACCENT: &[u8] = b"opaque encoded accent image";
const QUAD_POSITIONS: [[f32; 3]; 4] = [
    [0.0, -0.0, 0.0],
    [2.0, 0.0, 0.0],
    [2.0, 2.0, 0.0],
    [0.0, 2.0, 0.0],
];
const QUAD_UVS: [[f32; 2]; 4] = [[-0.0, 0.125], [0.875, -0.0], [1.0, 0.875], [0.125, 1.0]];
// Deliberately nonunit and unrelated to the geometric face normal.
const QUAD_NORMALS: [[f32; 3]; 4] = [
    [-0.0, 0.0, 2.0],
    [0.25, -0.0, 0.5],
    [0.0, 1.0, 0.0],
    [-0.5, 0.0, 1.0],
];
const TRIANGLE_POSITIONS: [[f32; 3]; 3] = [[3.0, 0.0, 0.0], [4.0, 0.0, 0.0], [3.0, 1.0, 0.0]];
const TRIANGLE_UVS: [[f32; 2]; 3] = [[0.25, 0.375], [0.75, 0.625], [-0.0, 0.5]];
const LINE_CORNERS: [([f32; 3], [f32; 2]); 4] = [
    (QUAD_POSITIONS[0], [-0.0, 0.5]),
    (QUAD_POSITIONS[1], [0.75, 0.625]),
    (QUAD_POSITIONS[3], [0.875, -0.0]),
    (QUAD_POSITIONS[2], [0.25, 0.375]),
];

fn f32_rows<const N: usize>(attribute: AttributeRef<'_>) -> Vec<[u32; N]> {
    assert_eq!(usize::from(attribute.lanes()), N);
    (0..attribute.len())
        .map(|index| {
            let AttributeElement::F32(values) = attribute.element(index).unwrap() else {
                panic!("authored OBJ scalar width must remain F32");
            };
            std::array::from_fn(|lane| values[lane].to_bits())
        })
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
struct UnselectedPrimitive {
    topology: TopologyKind,
    indices: Vec<u32>,
    attribute_count: usize,
    positions: Vec<[u32; 3]>,
    uvs: Vec<[u32; 2]>,
    smoothing: Option<Vec<u32>>,
    material: String,
}

fn unselected(primitive: PrimitiveRef<'_>) -> UnselectedPrimitive {
    assert!(
        primitive
            .attributes()
            .all(|field| field.semantic() != AttributeSemanticRef::Normal)
    );
    UnselectedPrimitive {
        topology: primitive.topology(),
        indices: primitive.indices().unwrap().to_vec(),
        attribute_count: primitive.attributes().len(),
        positions: f32_rows(primitive.positions().unwrap()),
        uvs: f32_rows(primitive.texcoords(0, AttributeDomain::Corner).unwrap()),
        smoothing: primitive
            .attribute(AttributeSemanticRef::SmoothingGroup, AttributeDomain::Face)
            .map(|field| {
                let AttributeData::DenseU32 { values, .. } = field.data() else {
                    panic!("OBJ smoothing groups retain their integer payload");
                };
                values.to_vec()
            }),
        material: primitive
            .authored_material()
            .unwrap()
            .name()
            .unwrap()
            .to_owned(),
    }
}

fn assert_draw(
    draw: &DrawBuffer,
    positions: &[[f32; 3]],
    uvs: &[[f32; 2]],
    normals: Option<&[[f32; 3]]>,
) -> Result<()> {
    assert_eq!(draw.indices.len(), positions.len());
    assert_eq!(uvs.len(), positions.len());
    assert_eq!(draw.uv_streams.len(), 1);
    let stream = draw.uv_stream(0).ok_or("missing copied UV0")?;
    assert_eq!(stream.domain, AttributeDomain::Corner);
    assert_eq!(stream.values.len(), draw.vertices.len());
    for (corner, &index) in draw.indices.iter().enumerate() {
        let index = usize::try_from(index)?;
        let vertex = draw
            .vertices
            .get(index)
            .ok_or("copied index is out of range")?;
        assert_eq!(
            vertex.position.map(f64::to_bits),
            positions[corner].map(|v| f64::from(v).to_bits())
        );
        assert_eq!(
            stream.values[index].map(f64::to_bits),
            uvs[corner].map(|v| f64::from(v).to_bits())
        );
        assert_eq!(
            vertex.normal.map(|row| row.map(f64::to_bits)),
            normals.map(|rows| rows[corner].map(|v| f64::from(v).to_bits())),
        );
        assert!(vertex.tangent.is_none());
    }
    Ok(())
}

#[test]
fn reverse_surface_selection_preserves_obj_partitions_corner_truth_and_owned_output() -> Result<()>
{
    let (asset, quad_origins) = {
        let io = MemoryAssetIo::new();
        for (path, bytes) in [
            ("selected-obj/model.obj", OBJ),
            ("selected-obj/materials/palette.mtl", MTL),
            ("selected-obj/textures/paint.png", PAINT),
            ("selected-obj/textures/accent.png", ACCENT),
        ] {
            io.try_insert(AssetPath::new(path)?, Arc::from(bytes))?;
        }
        let importer = Importer::new()?;
        let imported = importer.read_asset(&io, AssetPath::new("selected-obj/model.obj")?)?;
        assert!(imported.diagnostics().is_empty());
        assert!(imported.loss_evidence().is_empty());
        let source = imported.scene();
        assert_eq!(source.mesh_count(), 2);
        assert_eq!(source.mesh_instance_count(), 2);
        assert_eq!(source.primitive_count(), 4);
        let meshes = source.meshes().collect::<Vec<_>>();
        assert_eq!(meshes[0].index_in_scene(), 0);
        assert_eq!(meshes[1].index_in_scene(), 1);
        assert_eq!(meshes[0].primitive_range_in_scene(), 0..3);
        assert_eq!(meshes[1].primitive_range_in_scene(), 3..4);
        assert_eq!(
            meshes.iter().map(|mesh| mesh.name()).collect::<Vec<_>>(),
            [Some("selected"), Some("sibling")]
        );
        let selected = meshes[0].primitives().collect::<Vec<_>>();
        assert_eq!(selected.len(), 3);
        assert_eq!(
            selected.iter().map(|p| p.topology()).collect::<Vec<_>>(),
            [
                TopologyKind::Polygons,
                TopologyKind::TriangleList,
                TopologyKind::LineList
            ]
        );
        assert_eq!(
            selected
                .iter()
                .map(|p| p.authored_material().unwrap().name())
                .collect::<Vec<_>>(),
            [Some("paint"), Some("accent"), Some("paint")]
        );
        assert_eq!(selected[0].polygon_face_sizes(), Some(&[4][..]));
        assert_eq!(
            f32_rows(selected[0].positions().unwrap()),
            QUAD_POSITIONS.map(|row| row.map(f32::to_bits))
        );
        assert_eq!(
            f32_rows(selected[0].texcoords(0, AttributeDomain::Corner).unwrap()),
            QUAD_UVS.map(|row| row.map(f32::to_bits))
        );
        assert_eq!(
            f32_rows(selected[0].normals(AttributeDomain::Corner).unwrap()),
            QUAD_NORMALS.map(|row| row.map(f32::to_bits))
        );
        assert!(
            selected[1]
                .attributes()
                .all(|field| field.semantic() != AttributeSemanticRef::Normal)
        );
        let before_line = unselected(selected[2]);
        assert_eq!(selected[2].face_count(), 2);
        assert_eq!(
            selected[2].authored_material().unwrap().id(),
            selected[0].authored_material().unwrap().id()
        );
        assert_eq!(before_line.indices.len(), LINE_CORNERS.len());
        assert_eq!(before_line.uvs.len(), LINE_CORNERS.len());
        for (corner, (position, uv)) in LINE_CORNERS.into_iter().enumerate() {
            let index = before_line.indices[corner] as usize;
            assert_eq!(
                (before_line.positions[index], before_line.uvs[corner]),
                (position.map(f32::to_bits), uv.map(f32::to_bits)),
                "line corner {corner}"
            );
        }
        let before_sibling = unselected(meshes[1].primitives().next().unwrap());
        let input_targets = [selected[0].id(), selected[1].id()];
        let input_ids = source
            .meshes()
            .flat_map(|mesh| mesh.primitives().map(|p| p.id()))
            .collect::<Vec<_>>();
        let factors = source
            .materials()
            .map(|material| material.factors())
            .collect::<Vec<_>>();
        let input_generation = source.generation();
        let (mut scene, evidence) = imported.into_parts();
        let report = prepare_triangles(
            &mut scene,
            &[input_targets[1], input_targets[0]],
            TrianglePreparationOptions {
                normals: Some(NormalOptions {
                    mode: NormalMode::Flat,
                    existing: ExistingNormals::Preserve,
                }),
                tangents: TangentPolicy::Preserve,
                orientation: NormalOrientation::StoredOrder,
                ..TrianglePreparationOptions::default()
            },
            PostProcessControl::default(),
        )?;
        assert_ne!(scene.generation(), input_generation);
        assert_eq!(report.input_generation(), input_generation);
        assert_eq!(report.output_generation(), scene.generation());
        assert_eq!(report.disposition(), PostProcessRunDisposition::Changed);
        assert!(report.matches_scene(&scene));
        assert!(!evidence.matches_scene(&scene));
        let effects = match report.outcome() {
            PostProcessOutcome::Geometry(effects) => effects,
            _ => return Err("missing selected preparation report".into()),
        };
        assert_eq!(effects.selected_target_count(), 2);
        assert_eq!(effects.reconstructed_primitive_count(), 2);
        assert_eq!(
            effects.field_effects(),
            GeometryFieldEffects {
                normal_writes: 1,
                ..GeometryFieldEffects::default()
            }
        );
        assert_eq!(effects.remaps().len(), 1);
        let quad_remap = effects.remaps().next().ok_or("missing quad remap")?;
        assert_eq!(quad_remap.input_target(), input_targets[0]);
        let quad = effects.resolve_primitive(&scene, input_targets[0])?;
        let triangle = effects.resolve_primitive(&scene, input_targets[1])?;
        assert_eq!(quad.id(), quad_remap.output_target());
        for primitive in [quad, triangle] {
            assert_eq!(primitive.id().generation(), scene.generation());
            assert_eq!(primitive.topology(), TopologyKind::TriangleList);
        }
        assert!(matches!(
            effects.resolve_primitive(&scene, quad.id()),
            Err(SceneLookupError::GenerationMismatch { expected, actual, .. })
                if expected == input_generation && actual == scene.generation()
        ));
        for id in input_ids {
            assert!(matches!(
                scene.primitive(id),
                Err(SceneLookupError::GenerationMismatch { .. })
            ));
        }
        let quad_origins = quad_remap.source_corner_origins().to_vec();
        assert_eq!(quad_origins.len(), 6);
        assert_eq!(quad_remap.source_face_triangle_offsets(), &[0, 2]);
        assert!(quad_remap.preserves_source_fields());
        assert_eq!(quad.face_count(), 2);
        assert_eq!(quad.vertex_count(), 4);
        assert_eq!(quad.indices().unwrap(), quad_origins);
        assert_eq!(
            f32_rows(quad.positions().unwrap()),
            QUAD_POSITIONS.map(|row| row.map(f32::to_bits))
        );
        assert_eq!(
            f32_rows(quad.texcoords(0, AttributeDomain::Corner).unwrap()),
            quad_origins
                .iter()
                .map(|&origin| QUAD_UVS[origin as usize].map(f32::to_bits))
                .collect::<Vec<_>>()
        );
        assert_eq!(
            f32_rows(quad.normals(AttributeDomain::Corner).unwrap()),
            quad_origins
                .iter()
                .map(|&origin| QUAD_NORMALS[origin as usize].map(f32::to_bits))
                .collect::<Vec<_>>()
        );
        let normal = triangle
            .normals(AttributeDomain::Face)
            .ok_or("missing generated Face normal")?;
        assert_eq!(normal.len(), 1);
        let normal = normal.id();
        assert_eq!(normal.primitive(), triangle.id());
        assert_eq!(
            scene.attribute(normal)?.semantic(),
            AttributeSemanticRef::Normal
        );
        assert_eq!(triangle.indices(), Some(&[0, 1, 2][..]));
        assert_eq!(
            f32_rows(triangle.positions().unwrap()),
            TRIANGLE_POSITIONS.map(|row| row.map(f32::to_bits))
        );
        assert_eq!(
            f32_rows(triangle.texcoords(0, AttributeDomain::Corner).unwrap()),
            TRIANGLE_UVS.map(|row| row.map(f32::to_bits))
        );
        let final_meshes = scene.meshes().collect::<Vec<_>>();
        assert_eq!(final_meshes[0].primitive_range_in_scene(), 0..3);
        assert_eq!(final_meshes[1].primitive_range_in_scene(), 3..4);
        let final_selected = final_meshes[0].primitives().collect::<Vec<_>>();
        assert_eq!(final_selected.len(), 3);
        assert_eq!(
            [quad.id(), triangle.id()],
            [final_selected[0].id(), final_selected[1].id()]
        );
        assert_eq!(unselected(final_selected[2]), before_line);
        assert_eq!(
            final_selected[2].authored_material().unwrap().id(),
            quad.authored_material().unwrap().id()
        );
        assert_eq!(
            unselected(final_meshes[1].primitives().next().unwrap()),
            before_sibling
        );
        for mesh in scene.meshes() {
            assert_eq!(mesh.id().generation(), scene.generation());
            for primitive in mesh.primitives() {
                assert_eq!(primitive.id().generation(), scene.generation());
                assert_eq!(primitive.mesh().id(), mesh.id());
                let material = primitive
                    .authored_material()
                    .ok_or("lost authored material")?;
                assert_eq!(material.id().generation(), scene.generation());
                assert_eq!(scene.material(material.id())?.id(), material.id());
            }
        }
        for instance in scene.mesh_instances() {
            assert_eq!(instance.id().generation(), scene.generation());
            assert_eq!(instance.node().id().generation(), scene.generation());
            assert_eq!(scene.mesh(instance.mesh().id())?.id(), instance.mesh().id());
        }
        assert_eq!(
            scene
                .materials()
                .map(|material| material.factors())
                .collect::<Vec<_>>(),
            factors
        );
        for material in scene.materials() {
            assert_eq!(material.binding_count(), 1);
            let binding = material.bindings().next().unwrap();
            assert_eq!(binding.role(), TextureRole::Diffuse);
            assert_eq!(binding.uv_set(), 0);
            assert_eq!(binding.texture().id().generation(), scene.generation());
            let image = binding.texture().image();
            assert_eq!(image.id().generation(), scene.generation());
            assert_eq!(
                scene.image(image.id())?.encoded_bytes(),
                if material.name() == Some("paint") {
                    PAINT
                } else {
                    ACCENT
                }
            );
        }
        let asset = ApplicationAsset::from_scene(&scene)?;
        let final_generation = scene.generation();
        drop(scene);
        // Detached remap evidence is readable after its Scene has been destroyed.
        assert_eq!(quad_remap.source_corner_origins(), quad_origins);
        assert_eq!(quad_remap.output_target().generation(), final_generation);
        drop(report);
        drop(evidence);
        drop(importer);
        drop(io);
        (asset, quad_origins)
    };

    // Only application buffers survive; no Scene, importer, IO, or report backs these reads.
    assert_eq!(asset.mesh_count(), 2);
    assert_eq!(asset.draws().len(), 4);
    assert_eq!(asset.instances.len(), 2);
    assert_eq!(asset.instances[0].mesh, 0);
    assert_eq!(asset.instances[1].mesh, 1);
    assert_eq!(
        asset
            .draws()
            .iter()
            .map(|draw| (draw.mesh, draw.primitive, draw.topology))
            .collect::<Vec<_>>(),
        [
            (0, 0, TopologyKind::TriangleList),
            (0, 1, TopologyKind::TriangleList),
            (0, 2, TopologyKind::LineList),
            (1, 0, TopologyKind::TriangleList)
        ]
    );
    assert_eq!(
        asset
            .draws()
            .iter()
            .map(|draw| {
                let MaterialAssignment::Authored(material) = draw.material else {
                    panic!("authored OBJ material assignment must survive copying")
                };
                asset.materials[material].name.as_deref()
            })
            .collect::<Vec<_>>(),
        [Some("paint"), Some("accent"), Some("paint"), Some("accent")]
    );
    let quad_positions = quad_origins
        .iter()
        .map(|&origin| QUAD_POSITIONS[origin as usize])
        .collect::<Vec<_>>();
    let quad_uvs = quad_origins
        .iter()
        .map(|&origin| QUAD_UVS[origin as usize])
        .collect::<Vec<_>>();
    let quad_normals = quad_origins
        .iter()
        .map(|&origin| QUAD_NORMALS[origin as usize])
        .collect::<Vec<_>>();
    assert_draw(
        &asset.draws()[0],
        &quad_positions,
        &quad_uvs,
        Some(&quad_normals),
    )?;
    assert_eq!(asset.draws()[0].vertices.len(), 4);
    assert_draw(
        &asset.draws()[1],
        &TRIANGLE_POSITIONS,
        &TRIANGLE_UVS,
        Some(&[[0.0, 0.0, 1.0]; 3]),
    )?;
    let line = &asset.draws()[2];
    assert_eq!(line.vertices.len(), LINE_CORNERS.len());
    assert_eq!(line.material, asset.draws()[0].material);
    assert_draw(
        line,
        &LINE_CORNERS.map(|(position, _)| position),
        &LINE_CORNERS.map(|(_, uv)| uv),
        None,
    )?;
    assert_draw(
        &asset.draws()[3],
        &[[0.0, 0.0, 2.0], [1.0, 0.0, 2.0], [0.0, 1.0, 2.0]],
        &[[0.125, 1.0], [0.25, 0.375], [0.75, 0.625]],
        None,
    )?;
    for material in &asset.materials {
        assert_eq!(material.bindings.len(), 1);
        let binding = &material.bindings[0];
        assert_eq!(binding.role, TextureRole::Diffuse);
        let image = &asset.images[asset.textures[binding.texture].image];
        assert_eq!(
            image.encoded_bytes.as_slice(),
            if material.name.as_deref() == Some("paint") {
                PAINT
            } else {
                ACCENT
            }
        );
    }
    Ok(())
}
