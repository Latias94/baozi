use baozi_core::{LogicalMesh, Primitive, Scene, SceneSpace, TopologyKind};
use baozi_import::{FormatImporter, FormatInfo, ImportContext, ImportError};

pub(super) struct TriangleImporter {
    pub(super) path: &'static str,
}

impl FormatImporter for TriangleImporter {
    fn info(&self) -> FormatInfo {
        FormatInfo::new("test_triangle", "Test triangle", &["obj", "stl"])
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        assert_eq!(ctx.source_path().as_str(), self.path);
        assert_eq!(&*ctx.read_primary()?, b"triangle data");
        let mut scene = Scene::new();
        scene.space = SceneSpace::BLENDER;
        let positions = vec![[1.0f32, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 0.0, 0.0]];
        scene.add_mesh(LogicalMesh::new(vec![Primitive::new(
            TopologyKind::Triangles,
            positions.into(),
        )]));
        Ok(scene)
    }
}
