use baozi_eval::ContactMatingExemption;
use baozi_model::{
    ExternalCleanupControl, ExternalCleanupReport, ExternalCleanupStep, ModelError, ModelLedger,
};
use baozi_session::{
    DefaultSessionHost, DeliverySpec, HostDiagnostics, HostImport, SessionControl, SessionError,
    SessionHost,
};

use crate::{AssetIo, AssetPath, ImportError, ImportOptions, Importer, Scene};

/// A session host backed by the format and codec features enabled on the Baozi facade.
#[derive(Debug, Clone, Copy, Default)]
pub struct BaoziSessionHost;

impl SessionHost for BaoziSessionHost {
    fn capabilities_tag(&self) -> String {
        let features = [
            ("draco", cfg!(feature = "draco")),
            ("export-3mf", cfg!(feature = "export-3mf")),
            ("export-gltf", cfg!(feature = "export-gltf")),
            ("export-mjcf", cfg!(feature = "export-mjcf")),
            ("export-obj", cfg!(feature = "export-obj")),
            ("export-ply", cfg!(feature = "export-ply")),
            ("export-stl", cfg!(feature = "export-stl")),
            ("export-urdf", cfg!(feature = "export-urdf")),
            ("export-usd", cfg!(feature = "export-usd")),
            ("format-3mf", cfg!(feature = "format-3mf")),
            ("format-bvh", cfg!(feature = "format-bvh")),
            ("format-collada", cfg!(feature = "format-collada")),
            ("format-fbx", cfg!(feature = "format-fbx")),
            ("format-gltf", cfg!(feature = "format-gltf")),
            ("format-mjcf", cfg!(feature = "format-mjcf")),
            ("format-obj", cfg!(feature = "format-obj")),
            ("format-ply", cfg!(feature = "format-ply")),
            ("format-stl", cfg!(feature = "format-stl")),
            ("format-urdf", cfg!(feature = "format-urdf")),
            ("format-usd", cfg!(feature = "format-usd")),
            ("format-vrm", cfg!(feature = "format-vrm")),
            ("fs", cfg!(all(feature = "fs", not(target_family = "wasm")))),
            ("image-codec", cfg!(feature = "image-codec")),
            ("model-csg", cfg!(feature = "model-csg")),
            (
                "model-cleanup",
                cfg!(all(feature = "model", feature = "postprocess")),
            ),
            (
                "parallel",
                cfg!(all(feature = "parallel", not(target_family = "wasm"))),
            ),
        ];
        let mut tag = String::from(concat!("baozi/session/", env!("CARGO_PKG_VERSION")));
        for (name, enabled) in features {
            if enabled {
                tag.push('/');
                tag.push_str(name);
            }
        }
        tag
    }

    fn supports_import_format(&self, id: &str) -> bool {
        Importer::default().registry().get(id).is_some()
    }

    fn import_asset(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
        options: &ImportOptions,
    ) -> Result<HostImport, ImportError> {
        let importer = Importer::default();
        let registry = importer.registry();
        let available = match options.format_id() {
            Some(id) => registry.get(id).is_some(),
            None => registry.formats().next().is_some(),
        };
        if !available {
            return DefaultSessionHost.import_asset(io, path, options);
        }
        let report = importer.read_asset_with(io, path, options)?;
        let diagnostics_truncated = report.diagnostics_truncated();
        let max_dropped_diagnostic_severity = report.max_dropped_diagnostic_severity();
        Ok(HostImport {
            scene: report.scene,
            format_id: report.format.id.into(),
            nested_format_ids: report.nested_format_ids,
            observed_assets: report.observed_assets,
            diagnostics: report.diagnostics,
            diagnostics_truncated,
            max_dropped_diagnostic_severity,
        })
    }

    fn condition_external(
        &self,
        scene: &mut Scene,
        steps: &[ExternalCleanupStep],
        def_name: &str,
        logical_ref: &str,
        ledger: &mut ModelLedger,
        control: &ExternalCleanupControl<'_>,
    ) -> Result<ExternalCleanupReport, ModelError> {
        crate::model_cleanup::condition_external_scene(
            scene,
            steps,
            def_name,
            logical_ref,
            ledger,
            control,
        )
    }

    fn condition_scene(
        &self,
        scene: &mut Scene,
        delivery: &DeliverySpec,
        relations: &mut Vec<ContactMatingExemption>,
        control: &SessionControl,
    ) -> Result<HostDiagnostics, SessionError> {
        super::delivery::condition_scene(scene, delivery, relations, control)
    }

    #[cfg(any(
        feature = "export-gltf",
        feature = "export-stl",
        feature = "export-obj",
        feature = "export-ply",
        feature = "export-3mf",
        feature = "export-usd",
        feature = "export-urdf",
        feature = "export-mjcf",
    ))]
    fn export_scene(
        &self,
        scene: &Scene,
        spec: &baozi_session::ExportSpec,
        delivery: &DeliverySpec,
        strict: bool,
        control: &SessionControl,
    ) -> Result<baozi_session::HostExport, SessionError> {
        super::export::export_scene(scene, spec, delivery, strict, control)
    }

    #[cfg(feature = "image-codec")]
    fn preview_textures(
        &self,
        scene: &Scene,
        pose: Option<&baozi_eval::ScenePose>,
        mode: baozi_eval::preview::PreviewMode,
        max_bytes: usize,
        control: &SessionControl,
    ) -> Result<baozi_session::HostPreviewTextures, SessionError> {
        super::images::preview_textures(scene, pose, mode, max_bytes, control)
    }

    #[cfg(feature = "image-codec")]
    fn encode_png(
        &self,
        image: &baozi_eval::preview::PreviewImage,
    ) -> Result<Vec<u8>, SessionError> {
        crate::image_codec::encode_rgba8_png(image.width, image.height, &image.rgba).map_err(
            |error| SessionError::new(baozi_session::SessionErrorKind::ExportFailed, error),
        )
    }

    #[cfg(feature = "image-codec")]
    fn image_metadata(&self, scene: &Scene) -> Vec<baozi_eval::audit::ImageAuditInput> {
        super::images::image_metadata(scene)
    }
}
