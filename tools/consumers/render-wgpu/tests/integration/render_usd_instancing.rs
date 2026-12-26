#[allow(dead_code)]
use crate::common;

use baozi::{ExportMode, Exporter, ImportMode, Importer};
use baozi_asset_consumer::prepare_for_render;
use baozi_render_wgpu::{CameraInput, RenderSettings};

const STAGE: &[u8] = br#"#usda 1.0
(
    defaultPrim = "Scatter"
    metersPerUnit = 1
    upAxis = "Y"
)
def PointInstancer "Scatter" {
    rel prototypes = <Tile>
    int[] protoIndices = [0, 0, 0]
    point3f[] positions = [(-0.75, 0, 0), (0.75, 0, 0), (0, 1, 0)]
    quatf[] orientationsf = [(1, 0, 0, 0), (0, 0, 0, 1), (1, 0, 0, 0)]
    float3[] scales = [(1, 1, 1), (0.75, 1.25, 1), (1, 1, 1)]
    int64[] ids = [14, -2, 63]
    int64[] invisibleIds = [63]

    def Mesh "Tile" {
        uniform token subdivisionScheme = "none"
        point3f[] points = [(-0.25, -0.25, 0), (0.5, -0.25, 0), (-0.25, 0.4, 0)]
        int[] faceVertexCounts = [3]
        int[] faceVertexIndices = [0, 1, 2]
        normal3f[] normals = [(0, 0, 1), (0, 0, 1), (0, 0, 1)] (interpolation = "vertex")
    }
}
"#;

#[test]
fn point_instancer_roundtrips_as_a_glb_gpu_instance_batch() {
    let importer = Importer::default().with_mode(ImportMode::Strict);
    let report = importer.read_bytes("scatter.usda", STAGE).unwrap();
    assert!(report.diagnostics.is_empty());
    let mut source = report.scene;
    assert_eq!(source.meshes.len(), 1);
    assert_eq!(source.mesh_instances.len(), 1);
    assert_eq!(
        source.mesh_instances[0]
            .instance_transforms
            .as_ref()
            .unwrap()
            .len(),
        2
    );

    let (glb, export) = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_bytes("scatter.glb", &source)
        .unwrap();
    assert!(export.diagnostics.is_empty());
    let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    let json: serde_json::Value = serde_json::from_slice(&glb[20..20 + json_len]).unwrap();
    let batches = json["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|node| node["extensions"]["EXT_mesh_gpu_instancing"]["attributes"].is_object());
    assert_eq!(batches.count(), 1);
    let report = importer.read_bytes("scatter.glb", &glb).unwrap();
    assert!(report.diagnostics.is_empty());
    let mut restored = report.scene;
    assert_eq!(
        restored.mesh_instances[0]
            .instance_transforms
            .as_ref()
            .unwrap()
            .len(),
        2
    );

    let settings = RenderSettings {
        width: 128,
        height: 80,
        camera: CameraInput::Fit,
    };
    prepare_for_render(&mut source).unwrap();
    prepare_for_render(&mut restored).unwrap();
    let renderer = common::renderer();
    let expected = renderer.render(&source, None, 0.0, settings).unwrap();
    let actual = renderer.render(&restored, None, 0.0, settings).unwrap();
    assert_eq!(expected.draws.len(), 2);
    assert!(
        expected.draws.iter().all(|draw| draw.visible_pixels > 20),
        "{:?}",
        expected.draws
    );
    assert_eq!(actual.draw_ids, expected.draw_ids);
    for (&actual, &expected) in actual.linear_rgba.iter().zip(&expected.linear_rgba) {
        common::near(actual, expected, 0.0005);
    }
}
