#![cfg(all(
    feature = "format-usd",
    feature = "format-gltf",
    feature = "export-usd",
    feature = "export-gltf"
))]

use baozi::{
    ImportMode, Importer, Scene,
    export::{ExportMode, Exporter},
};

const SOURCE: &[u8] = br#"#usda 1.0
(metersPerUnit = 1)
def Mesh "Prototype" {
    uniform token subdivisionScheme = "none"
    point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
    int[] faceVertexCounts = [3]
    int[] faceVertexIndices = [0, 1, 2]
}
def Xform "Red" {
    color3f[] primvars:displayColor = [(1, 0, 0)]
    def PointInstancer "InheritedRed" {
        color3f[] primvars:displayColor = None
        float[] primvars:displayOpacity = [0.2]
        rel prototypes = </Prototype>
        int[] protoIndices = [0, 0]
        point3f[] positions = [(1, 0, 0), (2, 0, 0)]
    }
}
def Xform "OtherOpacity" {
    float[] primvars:displayOpacity = [0.8]
    def PointInstancer "Green" {
        color3f[] primvars:displayColor = [(1, 0, 0), (0, 1, 0)]
        int[] primvars:displayColor:indices = [1]
        rel prototypes = </Prototype>
        int[] protoIndices = [0]
        point3f[] positions = [(3, 0, 0)]
    }
    def PointInstancer "RedWithOtherOpacity" {
        color3f[] primvars:displayColor = [(1, 0, 0)]
        rel prototypes = </Prototype>
        int[] protoIndices = [0]
        point3f[] positions = [(4, 0, 0)]
    }
}
def PointInstancer "RepeatedRed" {
    color3f[] primvars:displayColor = [(1, 0, 0)]
    float[] primvars:displayOpacity = [0.2]
    rel prototypes = </Prototype>
    int[] protoIndices = [0]
    point3f[] positions = [(5, 0, 0)]
}
"#;

fn assert_display_by_placement(scene: &Scene) {
    scene.validate().unwrap();
    let worlds = scene.compute_world_transforms();
    let mut placements: Vec<_> = scene
        .placements(&worlds)
        .map(|placement| {
            let [position_x, _, _] = placement.transform.transform_point3_f64([0.0; 3]);
            let color = match scene[placement.mesh].primitives[0].colors.as_slice() {
                [] => None,
                [channel] => {
                    let [rgba, ..] = channel.values.as_slice() else {
                        panic!("empty color channel at {position_x}");
                    };
                    assert!(channel.values.iter().all(|value| value == rgba));
                    Some(*rgba)
                }
                _ => panic!("expected at most one color channel at {position_x}"),
            };
            (position_x, color)
        })
        .collect();
    placements.sort_by(|left, right| left.0.total_cmp(&right.0));
    assert_eq!(
        placements,
        [
            (0.0, None),
            (1.0, Some([1.0, 0.0, 0.0, 0.2])),
            (2.0, Some([1.0, 0.0, 0.0, 0.2])),
            (3.0, Some([0.0, 1.0, 0.0, 0.8])),
            (4.0, Some([1.0, 0.0, 0.0, 0.8])),
            (5.0, Some([1.0, 0.0, 0.0, 0.2])),
        ]
    );
}

#[test]
fn shared_external_prototype_keeps_per_instancer_display_through_glb_and_usd() {
    let importer = Importer::default().with_mode(ImportMode::Strict);
    let original = importer.read_bytes("painted.usda", SOURCE).unwrap();
    assert!(
        original.diagnostics.is_empty(),
        "{:?}",
        original.diagnostics
    );
    #[cfg(feature = "parallel")]
    {
        let pool = std::sync::Arc::new(
            rayon::ThreadPoolBuilder::new()
                .num_threads(2)
                .build()
                .unwrap(),
        );
        let options = baozi::ImportOptions::new()
            .with_mode(ImportMode::Strict)
            .with_thread_pool(pool);
        let parallel = importer
            .read_bytes_with("painted.usda", SOURCE, &options)
            .unwrap();
        assert_eq!(parallel.scene, original.scene);
        assert_eq!(parallel.diagnostics, original.diagnostics);
    }
    let scene = original.scene;
    assert_display_by_placement(&scene);
    assert_eq!(scene.meshes.len(), 4);
    assert_eq!(scene.mesh_instances[1].mesh, scene.mesh_instances[4].mesh);

    for (name, mode, expected_loss) in [
        ("painted.glb", ExportMode::Strict, None),
        ("painted.usda", ExportMode::Lenient, Some("usd.instancing")),
        ("painted.usdc", ExportMode::Lenient, Some("usd.instancing")),
    ] {
        let (bytes, report) = Exporter::default()
            .with_mode(mode)
            .export_to_bytes(name, &scene)
            .unwrap();
        assert_eq!(
            report
                .diagnostics
                .iter()
                .map(|item| item.code)
                .collect::<Vec<_>>(),
            expected_loss.into_iter().collect::<Vec<_>>(),
            "{name}"
        );
        let reimported = importer.read_bytes(name, &bytes).unwrap();
        assert!(
            reimported.diagnostics.is_empty(),
            "{name}: {:?}",
            reimported.diagnostics
        );
        assert_display_by_placement(&reimported.scene);
    }
}
