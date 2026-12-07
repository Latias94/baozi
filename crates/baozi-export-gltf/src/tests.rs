use std::io::{self, Write};
use std::sync::Mutex;

use baozi_core::Primitive;
use baozi_export::{ExportRegistry, Exporter};

use super::*;

pub(crate) fn with_context(
    run: impl FnOnce(&mut ExportContext<'_>) -> Result<(), ExportError> + Send + 'static,
) -> Result<(), ExportError> {
    Exporter::new(ExportRegistry::new())
        .with_format(ContextProbe(Mutex::new(Some(run))))
        .export_to_writer("asset.glb", &Scene::default(), io::sink())
        .map(|_| ())
}

struct ContextProbe<F>(Mutex<Option<F>>);

impl<F> FormatExporter for ContextProbe<F>
where
    F: FnOnce(&mut ExportContext<'_>) -> Result<(), ExportError> + Send + 'static,
{
    fn info(&self) -> ExportFormatInfo {
        ExportFormatInfo::new("probe", "Test probe", &["glb"])
    }

    fn export(
        &self,
        _scene: &Scene,
        ctx: &mut ExportContext<'_>,
        _writer: &mut dyn Write,
    ) -> Result<(), ExportError> {
        let run = self.0.lock().unwrap().take().expect("one export per probe");
        run(ctx)
    }
}

#[test]
fn adaptation_borrows_geometry_when_only_unused_uv_conventions_differ() {
    with_context(|ctx| {
        let mut scene = Scene {
            space: SceneSpace {
                uv_origin: Some(baozi_core::UvOrigin::BottomLeft),
                ..SceneSpace::GLTF
            },
            meshes: vec![baozi_core::LogicalMesh::new(vec![Primitive::new(
                TopologyKind::Points,
                vec![[0.0_f32; 3]].into(),
            )])],
            ..Scene::default()
        };
        let usage = geometry::mesh_usage(&scene, ctx)?;
        let resources = ResourceIndices::select(&scene, &usage, ctx)?;
        let Cow::Borrowed(adapted) = adapt_scene(&scene, &usage, &resources, ctx).unwrap().scene
        else {
            panic!("expected borrowed geometry for untextured scene");
        };
        assert!(std::ptr::eq(adapted, &scene));
        scene.meshes[0].primitives[0]
            .texcoords
            .push(baozi_core::TexcoordChannel::new(
                baozi_core::AttributeDomain::Vertex,
                baozi_core::TexcoordValues::Vec2(vec![[0.25, 0.0]]),
            ));
        assert!(matches!(
            adapt_scene(&scene, &usage, &resources, ctx).unwrap().scene,
            Cow::Owned(_)
        ));
        Ok(())
    })
    .unwrap();
}

#[test]
fn preprocessing_scan_stops_before_next_chunk() {
    let error = with_context(|ctx| {
        let rows = [(); CHECK_ROWS + 1];
        let error = any_in_chunks(ctx, &rows, CHECK_ROWS, |chunk| {
            assert_eq!(chunk.len(), CHECK_ROWS);
            ctx.cancellation().cancel();
            false
        })
        .unwrap_err();
        Err(error)
    })
    .unwrap_err();
    assert!(matches!(error.kind(), ExportErrorKind::Cancelled));
}
