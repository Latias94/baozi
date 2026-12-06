use std::sync::{Arc, Mutex};

use baozi::eval::preview::{PreviewImage, PreviewMode};
use baozi::eval::{ContactMatingExemption, audit::ImageAuditInput};
use baozi::model::{
    ExternalCleanupControl, ExternalCleanupReport, ExternalCleanupStep, ModelError, ModelLedger,
};
use baozi::session::{
    BaoziSessionHost, DeliverySpec, ExportSpec, HostDiagnostics, HostExport, HostImport,
    HostPreviewTextures, SessionControl, SessionError, SessionHost,
};
use baozi::{AssetIo, AssetPath, ImportError, ImportOptions, Scene};

/// Extend the facade host with CLI output paths and optional scene observation.
#[derive(Default)]
pub(crate) struct CliHost {
    pub(super) observed_scene: Option<Arc<Mutex<Option<Scene>>>>,
}

impl SessionHost for CliHost {
    fn capabilities_tag(&self) -> String {
        BaoziSessionHost.capabilities_tag()
    }

    fn supports_import_format(&self, id: &str) -> bool {
        BaoziSessionHost.supports_import_format(id)
    }

    fn import_asset(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
        options: &ImportOptions,
    ) -> Result<HostImport, ImportError> {
        BaoziSessionHost.import_asset(io, path, options)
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
        BaoziSessionHost.condition_external(scene, steps, def_name, logical_ref, ledger, control)
    }

    fn condition_scene(
        &self,
        scene: &mut Scene,
        delivery: &DeliverySpec,
        relations: &mut Vec<ContactMatingExemption>,
        control: &SessionControl,
    ) -> Result<HostDiagnostics, SessionError> {
        let diagnostics = BaoziSessionHost.condition_scene(scene, delivery, relations, control)?;
        if let Some(observed_scene) = &self.observed_scene {
            *observed_scene
                .lock()
                .expect("scene observer never panics while locked") = Some(scene.clone());
        }
        Ok(diagnostics)
    }

    fn export_scene(
        &self,
        scene: &Scene,
        spec: &ExportSpec,
        delivery: &DeliverySpec,
        strict: bool,
        control: &SessionControl,
    ) -> Result<HostExport, SessionError> {
        let Some((parent, name)) = spec.filename.rsplit_once('/') else {
            return BaoziSessionHost.export_scene(scene, spec, delivery, strict, control);
        };
        // Preserve the exporter's sibling references, and move its entire bundle together.
        let sibling = ExportSpec {
            filename: name.into(),
            ..spec.clone()
        };
        let mut output =
            BaoziSessionHost.export_scene(scene, &sibling, delivery, strict, control)?;
        output.assets.primary_name = format!("{parent}/{}", output.assets.primary_name);
        for (name, _) in &mut output.assets.sidecars {
            *name = format!("{parent}/{name}");
        }
        Ok(output)
    }

    fn preview_textures(
        &self,
        scene: &Scene,
        pose: Option<&baozi::eval::ScenePose>,
        mode: PreviewMode,
        max_bytes: usize,
        control: &SessionControl,
    ) -> Result<HostPreviewTextures, SessionError> {
        BaoziSessionHost.preview_textures(scene, pose, mode, max_bytes, control)
    }

    fn encode_png(&self, image: &PreviewImage) -> Result<Vec<u8>, SessionError> {
        BaoziSessionHost.encode_png(image)
    }

    fn image_metadata(&self, scene: &Scene) -> Vec<ImageAuditInput> {
        BaoziSessionHost.image_metadata(scene)
    }
}
