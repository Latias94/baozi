#![cfg(all(feature = "export", feature = "postprocess"))]

use std::io::Write;
use std::sync::{Arc, Mutex};

use baozi::export::{ExportContext, ExportFormatInfo, FormatExporter, util::warn_flattened_scene};
use baozi::import::{DecodeBudget, FormatImporter, FormatInfo, ImportContext};
use baozi::postprocess::{
    PassContext, PassStage, PostProcessError, PostProcessPass,
    util::{
        references::has_pointer_animation,
        remap::{Rows, VertexMap},
    },
};
use baozi::scene::{LogicalMesh, Primitive, TopologyKind};
use baozi::{
    AssetDependency, DependencyKind, ExportError, ExportMode, Exporter, ImportError,
    ImportErrorKind, ImportMode, Importer, Pipeline, Scene, SourceLocation,
};

struct Points;

impl FormatImporter for Points {
    fn info(&self) -> FormatInfo {
        FormatInfo::new("points", "Packed points", &["pts"])
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        if ctx.read_primary_range(0, 2)? != b"PT" {
            return Err(ImportError::invalid_data("expected point stream"));
        }
        let source = ctx.source_path().clone();
        ctx.recover(
            "points.units",
            "authored unit is unknown",
            Some(SourceLocation::new(source)),
        )?;
        let budget = DecodeBudget::new(*ctx.limits(), ctx.budget());
        let bytes = ctx.read_primary_range(2, 3)?;
        budget.count_geometry(bytes.len(), 0)?;
        let mut positions = budget.array(bytes.len(), "point coordinates")?;
        positions.extend(bytes.into_iter().map(|x| [f32::from(x), 0.0, 0.0]));
        let primitive = Primitive::new(TopologyKind::Points, positions.into());
        let mut scene = Scene::new();
        scene.add_mesh(LogicalMesh::new(vec![primitive]));
        Ok(scene)
    }

    fn list_dependencies(
        &self,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        let reference = "preview.png";
        Ok(vec![AssetDependency::new(
            reference,
            Some(ctx.resolve_reference(ctx.source_path(), reference)?),
            DependencyKind::Image,
            false,
        )])
    }
}

struct ReversePoints;

impl PostProcessPass for ReversePoints {
    fn name(&self) -> &'static str {
        "reverse_points"
    }

    fn validate(&self, scene: &Scene) -> Result<(), PostProcessError> {
        if has_pointer_animation(scene)
            || !matches!(scene.meshes.as_slice(), [mesh] if matches!(mesh.primitives.as_slice(), [p] if p.topology == TopologyKind::Points && p.corner_count() == 3))
        {
            return Err(PostProcessError::invalid("expected one three-point mesh"));
        }
        Ok(())
    }

    fn run(&self, scene: &mut Scene, ctx: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        ctx.check_cancelled()?;
        let primitive = &mut scene.meshes[0].primitives[0];
        *primitive = VertexMap::Separate {
            vertices: &[2, 1, 0],
            corners: Rows::range(0..3),
        }
        .remap(primitive, Rows::range(0..3), None)?;
        Ok(())
    }
}

struct Summary;

impl FormatExporter for Summary {
    fn info(&self) -> ExportFormatInfo {
        ExportFormatInfo::new("point-summary", "Point summary", &["sum"])
    }

    fn export(
        &self,
        scene: &Scene,
        ctx: &mut ExportContext<'_>,
        writer: &mut dyn Write,
    ) -> Result<(), ExportError> {
        warn_flattened_scene(scene, ctx, |_, _, _| false)?;
        let p = &scene.meshes[0].primitives[0];
        let bytes = p
            .positions
            .to_f32_vec()
            .into_iter()
            .flat_map(|position| position[0].to_le_bytes())
            .collect();
        let filename = ctx.reserve_sidecar_name("positions", "bin");
        ctx.stage_sidecar(&filename, || bytes)?;
        writeln!(writer, "{} {filename}", p.positions.len())?;
        Ok(())
    }
}

#[test]
fn public_plugins_share_the_import_edit_export_workflow() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let importer = Importer::default()
        .with_format(Points)
        .with_postprocess(Pipeline::new().with_stage(PassStage::Topology, ReversePoints));
    let options = importer.options().clone().with_progress({
        let events = events.clone();
        move |event| {
            events
                .lock()
                .unwrap()
                .push((event.stage.to_owned(), event.fraction))
        }
    });
    let name = "bundles/sample.pts";
    let bytes = b"PT\x01\x02\x03";
    let dependencies = importer.list_dependencies_bytes(name, bytes).unwrap();
    assert_eq!(
        dependencies[0].resolved.as_ref().unwrap().as_str(),
        "bundles/preview.png"
    );
    let strict = options.clone().with_mode(ImportMode::Strict);
    let rejected = importer.read_bytes_with(name, bytes, &strict).unwrap_err();
    assert!(matches!(
        rejected.kind(),
        ImportErrorKind::InvalidData { .. }
    ));
    assert!(
        !events
            .lock()
            .unwrap()
            .iter()
            .any(|(stage, _)| stage == "complete")
    );
    events.lock().unwrap().clear();
    let report = importer.read_bytes_with(name, bytes, &options).unwrap();
    assert_eq!(report.diagnostics[0].code, "points.units");
    let events = events.lock().unwrap();
    assert!(
        events
            .iter()
            .any(|(stage, fraction)| stage == "reverse_points" && *fraction == Some(0.5))
    );
    assert_eq!(
        events
            .last()
            .map(|(stage, fraction)| (stage.as_str(), *fraction)),
        Some(("complete", Some(1.0)))
    );
    assert_eq!(
        events
            .iter()
            .filter(|(_, fraction)| *fraction == Some(1.0))
            .count(),
        1
    );

    let mut exporter = Exporter::default().with_mode(ExportMode::Strict);
    exporter.register(Summary).unwrap();
    let (assets, report) = exporter
        .export_to_memory("mesh.sum", &report.scene)
        .unwrap();
    assert_eq!(assets.primary, b"3 positions.bin\n");
    assert_eq!(report.written_sidecars, ["positions.bin"]);
    assert_eq!(
        assets.sidecars[0].1,
        [3.0_f32, 2.0, 1.0]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect::<Vec<_>>()
    );
}

#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
mod parallel {
    use super::*;
    use baozi::postprocess::{ArenaEdit, PostProcessErrorKind};
    use baozi::scene::{Material, MaterialId};
    use baozi::{CancellationToken, ImportOptions};

    struct CompactMaterials;

    impl PostProcessPass for CompactMaterials {
        fn name(&self) -> &'static str {
            "compact_materials"
        }

        fn run(
            &self,
            scene: &mut Scene,
            ctx: &mut PassContext<'_>,
        ) -> Result<(), PostProcessError> {
            ctx.check_cancelled()?;
            scene.materials.remove(0);
            scene.meshes[0].primitives[0].material = Some(MaterialId::new(0));
            ctx.record_arena_edit(ArenaEdit::Materials(vec![None, Some(MaterialId::new(0))]));
            ctx.warn_with_code(self.name(), "test.compacted", "unused material removed");
            Ok(())
        }
    }

    struct Audit(Arc<rayon::ThreadPool>, Option<CancellationToken>);

    impl PostProcessPass for Audit {
        fn name(&self) -> &'static str {
            "audit_materials"
        }

        fn run(
            &self,
            scene: &mut Scene,
            ctx: &mut PassContext<'_>,
        ) -> Result<(), PostProcessError> {
            ctx.check_cancelled()?;
            let remap = ctx.arena_remap().unwrap();
            assert_eq!(remap.material(MaterialId::new(0)), Some(None));
            let kept = remap.material(MaterialId::new(1)).flatten().unwrap();
            assert_eq!(scene.meshes[0].primitives[0].material, Some(kept));
            let pool = ctx.thread_pool().unwrap();
            assert!(std::ptr::eq(pool, self.0.as_ref()));
            assert!(pool.install(rayon::current_thread_index).is_some());
            if let Some(cancel) = &self.1 {
                cancel.cancel();
            }
            ctx.check_cancelled()?;
            ctx.warn_with_code(self.name(), "test.audited", "material mapping verified");
            Ok(())
        }
    }

    struct MaterialPoints;

    impl FormatImporter for MaterialPoints {
        fn info(&self) -> FormatInfo {
            Points.info()
        }

        fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
            assert!(ctx.thread_pool().is_some());
            let mut scene = Points.import(ctx)?;
            scene.add_material(Material::default());
            let kept = scene.add_material(Material::default());
            scene.meshes[0].primitives[0].material = Some(kept);
            Ok(scene)
        }
    }

    #[test]
    fn an_unrelated_rayon_worker_uses_serial_import_and_pass_work() {
        struct SerialProbe;

        impl FormatImporter for SerialProbe {
            fn info(&self) -> FormatInfo {
                Points.info()
            }

            fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
                assert!(ctx.thread_pool().is_none());
                Points.import(ctx)
            }
        }

        impl PostProcessPass for SerialProbe {
            fn name(&self) -> &'static str {
                "serial_probe"
            }

            fn run(
                &self,
                _: &mut Scene,
                ctx: &mut PassContext<'_>,
            ) -> Result<(), PostProcessError> {
                assert!(ctx.thread_pool().is_none());
                Ok(())
            }
        }

        let foreign = rayon::ThreadPoolBuilder::new()
            .num_threads(1)
            .build()
            .unwrap();
        let host = Arc::new(
            rayon::ThreadPoolBuilder::new()
                .num_threads(2)
                .build()
                .unwrap(),
        );
        let options = ImportOptions::default().with_thread_pool(host);
        assert!(options.thread_pool().is_some());
        let importer = Importer::default()
            .with_format(SerialProbe)
            .with_postprocess(Pipeline::new().with(SerialProbe));
        foreign
            .install(|| importer.read_bytes_with("foreign.pts", b"PT\x01\x02\x03", &options))
            .unwrap();
    }

    #[test]
    fn custom_passes_share_the_host_pool_and_compose_remaps_in_stage_order() {
        let pool = Arc::new(
            rayon::ThreadPoolBuilder::new()
                .num_threads(2)
                .build()
                .unwrap(),
        );
        let importer = Importer::default()
            .with_format(MaterialPoints)
            .with_postprocess(
                Pipeline::new()
                    .with(Audit(pool.clone(), None))
                    .with_stage(PassStage::Topology, CompactMaterials),
            );
        let options = ImportOptions::default().with_thread_pool(pool.clone());
        let report = importer
            .read_bytes_with("points.pts", b"PT\x01\x02\x03", &options)
            .unwrap();
        assert_eq!(report.scene.materials.len(), 1);
        let remap = report.postprocess_remap.as_ref().unwrap();
        assert_eq!(remap.material(MaterialId::new(0)), Some(None));
        assert_eq!(
            remap.material(MaterialId::new(1)),
            Some(Some(MaterialId::new(0)))
        );
        assert_eq!(
            report
                .diagnostics
                .iter()
                .map(|item| item.code)
                .collect::<Vec<_>>(),
            ["points.units", "test.compacted", "test.audited"]
        );

        let cancel = CancellationToken::new();
        let mut scene = report.scene;
        scene.add_material(Material::default());
        scene.meshes[0].primitives[0].material = Some(MaterialId::new(1));
        let mut context = PassContext::default()
            .with_thread_pool(&pool)
            .with_cancellation(cancel.clone())
            .with_arena_remap(&scene);
        let error = Pipeline::new()
            .with(Audit(pool.clone(), Some(cancel)))
            .with_stage(PassStage::Topology, CompactMaterials)
            .run_with(&mut scene, &mut context)
            .unwrap_err();
        assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
        assert_eq!(context.diagnostics().len(), 1);
        assert_eq!(context.diagnostics()[0].code, "test.compacted");
    }
}
