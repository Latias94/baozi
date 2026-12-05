//! Python delivery audits with cancellable sampling and immutable reports.

mod contact;
mod report;

use baozi::eval::audit::{
    AuditConfig, AuditTarget, ImageAuditInput, audit_scene, audit_scene_at_pose,
};
use baozi::eval::{
    ClipSelector, ContactMatingExemption as CoreExemption, PoseRequest, SceneEvaluator, ScenePose,
    evaluate_pose_request,
};
use baozi::image_codec::inspect_image_data;
use baozi::{CancellationToken as CoreToken, EvalError, Scene};
use pyo3::exceptions::{PyOverflowError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyString};

use crate::{control::CancellationToken, error};

pub(crate) use contact::ContactMatingExemption;
pub(crate) use report::AuditReport;

pub(crate) struct AuditOptions<'a, 'py> {
    pub target: Option<&'a str>,
    pub pose_at: Option<f64>,
    pub clip: Option<&'a Bound<'py, PyAny>>,
    pub check_contacts: bool,
    pub contact_tolerance: Option<f64>,
    pub near_gap: Option<f64>,
    pub warn_on_near_gap: bool,
    pub mating_exemptions: Option<Vec<CoreExemption>>,
    pub cancellation: Option<&'a Bound<'py, CancellationToken>>,
}

pub(crate) fn run(
    py: Python<'_>,
    scene: &Scene,
    options: AuditOptions<'_, '_>,
) -> PyResult<AuditReport> {
    let cancellation = options.cancellation.map(|token| &token.get().0);
    check_cancelled(cancellation).map_err(|err| error::eval(py, err))?;
    let request = pose_request(options.pose_at, options.clip)?;
    let mut config = AuditConfig::for_target(audit_target(options.target)?);
    let contacts = &mut config.contacts;
    contacts.enabled = options.check_contacts;
    if contacts.enabled {
        if let Some(tolerance) = options.contact_tolerance {
            contacts.contact_tolerance_meters = tolerance;
        }
        if let Some(threshold) = options.near_gap {
            contacts.near_gap_threshold_meters = threshold;
        }
        contacts.warn_on_near_gap = options.warn_on_near_gap;
        if let Some(exemptions) = options.mating_exemptions {
            contacts.read_scene_metadata_exemptions = false;
            contacts.mating_exemptions = exemptions;
        }
    }
    let (report, resolved_clip) = py
        .detach(|| {
            let mut inputs = Vec::new();
            inputs.try_reserve_exact(scene.images.len())?;
            for image in &scene.images {
                check_cancelled(cancellation)?;
                let metadata = inspect_image_data(&image.data);
                let mut input = ImageAuditInput::new(metadata.encoded_bytes)
                    .with_format(metadata.format.as_str())
                    .with_external_uri(metadata.is_external_uri)
                    .with_ktx2(metadata.is_ktx2);
                if let Some((width, height)) = metadata.width.zip(metadata.height) {
                    input = input.with_dimensions(width, height);
                }
                inputs.push(input);
            }
            if matches!(request, PoseRequest::Rest) {
                let report = audit_scene(scene, &config, Some(&inputs), cancellation)?;
                return Ok((report, None));
            }
            check_cancelled(cancellation)?;
            let evaluator = SceneEvaluator::with_vrm_constraints(scene)?;
            let mut pose = ScenePose::default();
            let clip = evaluate_pose_request(&evaluator, scene, &request, &mut pose, cancellation)?;
            let report = audit_scene_at_pose(scene, &pose, &config, Some(&inputs), cancellation)?;
            Ok((report, clip))
        })
        .map_err(|err| error::eval(py, err))?;
    let clip_name = resolved_clip
        .and_then(|clip| scene.animation(clip))
        .and_then(|clip| clip.name.clone());
    AuditReport::new(
        py,
        report,
        options.pose_at,
        resolved_clip.map(|clip| clip.0),
        clip_name,
    )
}

fn check_cancelled(token: Option<&CoreToken>) -> Result<(), EvalError> {
    if token.is_some_and(CoreToken::is_cancelled) {
        return Err(EvalError::Cancelled);
    }
    Ok(())
}

fn audit_target(target: Option<&str>) -> PyResult<AuditTarget> {
    match target {
        None | Some("none") => Ok(AuditTarget::None),
        Some("unity") => Ok(AuditTarget::Unity),
        Some("unreal") => Ok(AuditTarget::Unreal),
        Some("godot") => Ok(AuditTarget::Godot),
        Some("bevy") => Ok(AuditTarget::Bevy),
        Some("web") => Ok(AuditTarget::Web),
        Some(_) => Err(PyValueError::new_err(
            "target must be 'none', 'unity', 'unreal', 'godot', 'bevy', or 'web'",
        )),
    }
}

fn pose_request(time: Option<f64>, clip: Option<&Bound<'_, PyAny>>) -> PyResult<PoseRequest> {
    let Some(time_seconds) = time else {
        if clip.is_some() {
            return Err(PyValueError::new_err("clip requires pose_at"));
        }
        return Ok(PoseRequest::Rest);
    };
    let clip = match clip {
        None => ClipSelector::DefaultFirst,
        Some(value) if value.is_instance_of::<PyString>() => ClipSelector::Name(value.extract()?),
        Some(value) if value.is_instance_of::<PyBool>() => {
            return Err(PyTypeError::new_err("clip must be a name or integer index"));
        }
        Some(value) => match value.extract::<usize>() {
            Ok(index) => ClipSelector::Index(index),
            Err(err) if err.is_instance_of::<PyOverflowError>(value.py()) => {
                return Err(error::eval(
                    value.py(),
                    EvalError::InvalidData("animation clip index is out of range"),
                ));
            }
            Err(err) => return Err(err),
        },
    };
    Ok(PoseRequest::AtTime { clip, time_seconds })
}

pub(crate) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
    contact::register(module)?;
    report::register(module)
}
