use std::borrow::Cow;

use crate::export::{ExportError, ExportErrorKind, ExportMode, Exporter};
use crate::{Diagnostic, Scene, Severity};

use super::{
    DeliveryCompression, DeliverySpec, DeliveryTarget, ExportSpec, HostDiagnostics, HostExport,
    SessionControl, SessionError, SessionErrorKind, UsdPhysicsDialect, mating,
};

#[cfg(feature = "export-gltf")]
mod gltf_mating;

pub(super) fn export_scene(
    scene: &Scene,
    spec: &ExportSpec,
    delivery: &DeliverySpec,
    strict: bool,
    control: &SessionControl,
) -> Result<HostExport, SessionError> {
    control.check()?;
    let name = &spec.filename;
    if matches!(name.as_str(), "" | "." | "..") || name.contains(['/', '\\', '\0', ':']) {
        return Err(SessionError::new(
            SessionErrorKind::InvalidRequest,
            "export requires a sibling output filename",
        ));
    }
    let hint = spec
        .format_hint()
        .filter(|hint| !hint.is_empty())
        .ok_or_else(|| {
            SessionError::new(
                SessionErrorKind::InvalidRequest,
                "export requires a format or filename extension",
            )
        })?;
    let exporter = Exporter::default();
    let format = exporter
        .registry()
        .formats()
        .find(|format| {
            format.id.eq_ignore_ascii_case(hint)
                || format
                    .extensions
                    .iter()
                    .any(|extension| extension.eq_ignore_ascii_case(hint))
        })
        .ok_or_else(|| {
            SessionError::new(
                SessionErrorKind::UnsupportedFeature,
                format!("export format {hint:?} is unavailable in this session host"),
            )
        })?;
    if spec.format.is_some()
        && !format.id.eq_ignore_ascii_case(hint)
        && !name
            .rsplit_once('.')
            .is_some_and(|(_, suffix)| suffix.eq_ignore_ascii_case(hint))
    {
        return Err(SessionError::new(
            SessionErrorKind::InvalidRequest,
            format!("export format {hint:?} requires a .{hint} filename extension"),
        ));
    }
    let gltf = format.id == "gltf";
    if format.id != "usd" && spec.usd_physics_dialect != UsdPhysicsDialect::Core {
        return Err(SessionError::new(
            SessionErrorKind::InvalidRequest,
            "usd_physics_dialect requires OpenUSD output",
        ));
    }
    let default_compression = if gltf && delivery.target == DeliveryTarget::Web {
        DeliveryCompression::Meshopt
    } else {
        DeliveryCompression::None
    };
    let compression = spec
        .compress
        .or(delivery.compress)
        .unwrap_or(default_compression);
    if !gltf && compression != DeliveryCompression::None {
        return Err(SessionError::new(
            SessionErrorKind::InvalidRequest,
            "geometry compression requires glTF or GLB output",
        ));
    }

    let exporter = exporter
        .with_format_id(format.id)
        .with_cancellation(control.cancellation.clone())
        .with_mode(if strict {
            ExportMode::Strict
        } else {
            ExportMode::Lenient
        });
    #[cfg(feature = "export-gltf")]
    let exporter = if gltf {
        use crate::export::formats::{GltfBufferLayout, GltfCompression};

        let compression = match compression {
            DeliveryCompression::None => GltfCompression::None,
            DeliveryCompression::Quantize => GltfCompression::Quantized,
            DeliveryCompression::Meshopt => GltfCompression::Meshopt,
            _ => {
                return Err(SessionError::new(
                    SessionErrorKind::UnsupportedFeature,
                    "unsupported geometry compression",
                ));
            }
        };
        exporter
            .with_option(compression)
            .with_option(GltfBufferLayout::Embedded)
    } else {
        exporter
    };
    #[cfg(feature = "export-usd")]
    let exporter = if format.id == "usd" {
        use crate::export::UsdExportOptions;

        exporter
            .with_option(UsdExportOptions::default().with_physics_dialect(spec.usd_physics_dialect))
    } else {
        exporter
    };

    let mut scene = Cow::Borrowed(scene);
    let mut diagnostics = Vec::new();
    if mating::has_metadata(&scene) {
        match (spec.bake_at.is_some(), gltf) {
            (true, _) => {
                mating::update_metadata(scene.to_mut(), &[]);
                diagnostics.push(Diagnostic::warning(
                    mating::UNMAPPED_CODE,
                    "Pose baking rebuilt placements, so the previous mating declarations were removed",
                ));
            }
            #[cfg(feature = "export-gltf")]
            (false, true) => {
                let dropped = gltf_mating::prepare(&mut scene, control)?;
                if dropped > 0 {
                    diagnostics.push(Diagnostic::warning(
                        mating::UNMAPPED_CODE,
                        format!("glTF export removed {dropped} unmapped mating declarations"),
                    ));
                }
            }
            _ => {}
        }
    }
    let (assets, report) = exporter
        .export_to_memory(name, &scene)
        .map_err(export_error)?;
    control.check()?;
    let loss_occurred = report.loss_occurred();
    let diagnostics_truncated = report.diagnostics_truncated();
    diagnostics.extend(
        report
            .diagnostics
            .into_iter()
            .map(|diagnostic| Diagnostic::warning(diagnostic.code, diagnostic.message)),
    );
    Ok(HostExport {
        assets,
        loss_occurred,
        diagnostics: HostDiagnostics {
            diagnostics,
            diagnostics_truncated,
            max_dropped_diagnostic_severity: diagnostics_truncated.then_some(Severity::Warning),
        },
    })
}

fn export_error(error: ExportError) -> SessionError {
    let kind = match error.kind() {
        ExportErrorKind::Cancelled => SessionErrorKind::Cancelled,
        ExportErrorKind::UnknownFormat(_) => SessionErrorKind::UnsupportedFeature,
        ExportErrorKind::Validation(_) => SessionErrorKind::ValidationFailed,
        _ => SessionErrorKind::ExportFailed,
    };
    SessionError::new(kind, error)
}
