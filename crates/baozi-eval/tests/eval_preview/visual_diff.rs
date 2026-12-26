use baozi_core::{CancellationToken, LogicalMesh, Primitive, Scene, TopologyKind};
use baozi_eval::preview::{
    ComparisonPanelCapture, PreviewLayout, PreviewView, VisualDiffConfig, VisualDiffOutput,
    capture_scene_comparison, compare_scene_visuals,
};

#[path = "../visual_diff/appearance.rs"]
mod appearance;
#[path = "../visual_diff/geometry.rs"]
mod geometry;
#[path = "../visual_diff/metrics.rs"]
mod metrics;

fn config(view: PreviewView, size: u32) -> VisualDiffConfig {
    let mut config = VisualDiffConfig::default();
    config.layout = PreviewLayout::Single(view);
    config.width = size;
    config.height = size;
    config
}

fn unplaced(primitives: Vec<Primitive>) -> Scene {
    let mut scene = Scene::new();
    scene.add_mesh(LogicalMesh::new(primitives));
    scene
}

fn quad(z: f64) -> Primitive {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [-1.0, -1.0, z],
            [1.0, -1.0, z],
            [1.0, 1.0, z],
            [-1.0, 1.0, z],
        ]
        .into(),
    );
    primitive.indices = Some(vec![0, 1, 2, 0, 2, 3]);
    primitive
}

fn capture(scene: &Scene, config: &VisualDiffConfig) -> ComparisonPanelCapture {
    let mut panels = capture_scene_comparison(scene, config, &CancellationToken::new()).unwrap();
    assert_eq!(panels.len(), 1);
    panels.remove(0)
}

fn compare(left: &Scene, right: &Scene, config: &VisualDiffConfig) -> VisualDiffOutput {
    compare_scene_visuals(left, right, config, &CancellationToken::new()).unwrap()
}
