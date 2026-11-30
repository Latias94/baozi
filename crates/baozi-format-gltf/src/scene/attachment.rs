use std::collections::HashMap;
use std::f32::consts::FRAC_PI_4;

use baozi_core::{
    Axis, Camera, CameraId, CameraProjection, Light, LightId, LightKind, LocalAxes, Node, Scene,
};
use baozi_import::ImportError;
use serde::Deserialize;
use serde_json::value::RawValue;

use super::{RawNode, read_once};
use crate::integer;
use crate::schema::{Document, Extensions, extension, item};

const PUNCTUAL_LIGHTS: &str = "KHR_lights_punctual";

#[derive(Deserialize)]
#[serde(transparent)]
pub(crate) struct RawCamera(Box<RawValue>);

#[derive(Deserialize)]
struct CameraDefinition {
    name: Option<String>,
    #[serde(rename = "type")]
    kind: String,
    perspective: Option<Perspective>,
    orthographic: Option<Orthographic>,
    extensions: Option<Extensions>,
    extras: Option<Box<RawValue>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Perspective {
    yfov: f32,
    aspect_ratio: Option<f32>,
    znear: f32,
    zfar: Option<f32>,
}

#[derive(Deserialize)]
struct Orthographic {
    xmag: f32,
    ymag: f32,
    znear: f32,
    zfar: f32,
}

#[derive(Deserialize)]
struct LightDefinitions {
    lights: Vec<Box<RawValue>>,
}

#[derive(Deserialize)]
struct LightReference {
    #[serde(deserialize_with = "integer::deserialize")]
    light: usize,
}

#[derive(Deserialize)]
struct LightDefinition {
    name: Option<String>,
    #[serde(rename = "type")]
    kind: String,
    color: Option<[f32; 3]>,
    intensity: Option<f32>,
    range: Option<f32>,
    spot: Option<Spot>,
    extensions: Option<Extensions>,
    extras: Option<Box<RawValue>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Spot {
    inner_cone_angle: Option<f32>,
    outer_cone_angle: Option<f32>,
}

#[derive(Default)]
pub(super) struct Attachments {
    pub(super) cameras: HashMap<usize, CameraId>,
    pub(super) lights: HashMap<usize, LightId>,
    light_definitions: Option<LightDefinitions>,
}

impl Attachments {
    pub(super) fn read(
        &mut self,
        doc: &Document,
        raw: &RawNode,
        node: &mut Node,
        scene: &mut Scene,
    ) -> Result<(), ImportError> {
        if let Some(source) = raw.camera {
            let camera = read_once(
                source,
                &mut self.cameras,
                &mut scene.cameras,
                CameraId,
                || read_camera(doc, source),
            )?;
            node.cameras.push(camera);
        }
        let reference =
            extension::<Option<LightReference>>(raw.extensions.as_ref(), PUNCTUAL_LIGHTS)?;
        if let Some(reference) = reference.flatten() {
            if self.light_definitions.is_none() {
                self.light_definitions = extension(doc.extensions.as_ref(), PUNCTUAL_LIGHTS)?;
            }
            let definitions = self.light_definitions.as_ref().ok_or_else(|| {
                ImportError::invalid_data(
                    "glTF light reference has no KHR_lights_punctual definitions",
                )
            })?;
            let source = reference.light;
            let light = read_once(source, &mut self.lights, &mut scene.lights, LightId, || {
                read_light(doc, definitions, source)
            })?;
            node.lights.push(light);
        }
        Ok(())
    }
}

fn read_camera(doc: &Document, index: usize) -> Result<Camera, ImportError> {
    let raw = item(&doc.cameras, index, "camera")?;
    let raw: CameraDefinition = serde_json::from_str(raw.0.get())
        .map_err(|error| ImportError::invalid_data(format!("camera {index}: {error}")))?;
    let mut local_axes = LocalAxes::default();
    let projection = match (raw.kind.as_str(), raw.perspective, raw.orthographic) {
        ("perspective", Some(p), None) => CameraProjection::Perspective {
            yfov: p.yfov,
            aspect_ratio: p.aspect_ratio,
            znear: p.znear,
            zfar: p.zfar,
        },
        ("orthographic", None, Some(p)) => {
            if p.xmag < 0.0 {
                local_axes.right = Axis::NegX;
            }
            if p.ymag < 0.0 {
                local_axes.up = Axis::NegY;
            }
            CameraProjection::Orthographic {
                xmag: p.xmag.abs(),
                ymag: p.ymag.abs(),
                znear: 0.0 + p.znear,
                zfar: p.zfar,
            }
        }
        _ => {
            return Err(ImportError::invalid_data(format!(
                "camera {index} has an invalid projection type or payload"
            )));
        }
    };
    let mut camera = Camera::new(projection);
    camera.name = raw.name;
    camera.local_axes = local_axes;
    camera.source_index = crate::provenance::index(index)?;
    camera.metadata = doc.metadata(raw.extras.as_deref(), raw.extensions.as_ref())?;
    if !camera.is_valid() {
        return Err(ImportError::invalid_data(format!(
            "camera {index} has invalid projection parameters"
        )));
    }
    Ok(camera)
}

fn read_light(
    doc: &Document,
    definitions: &LightDefinitions,
    index: usize,
) -> Result<Light, ImportError> {
    let raw = item(&definitions.lights, index, "light")?;
    let raw: LightDefinition = serde_json::from_str(raw.get())
        .map_err(|error| ImportError::invalid_data(format!("light {index}: {error}")))?;
    let kind = match (raw.kind.as_str(), raw.spot) {
        ("directional", None) if raw.range.is_none() => LightKind::Directional,
        ("point", None) => LightKind::Point { range: raw.range },
        ("spot", Some(spot)) => {
            let inner_cone_angle = spot.inner_cone_angle.unwrap_or(0.0);
            let outer_cone_angle = spot.outer_cone_angle.unwrap_or(FRAC_PI_4);
            if inner_cone_angle >= outer_cone_angle {
                return Err(ImportError::invalid_data(format!(
                    "light {index} has unordered spot cone angles"
                )));
            }
            LightKind::Spot {
                range: raw.range,
                inner_cone_angle,
                outer_cone_angle,
            }
        }
        _ => {
            return Err(ImportError::invalid_data(format!(
                "light {index} has an invalid type, range, or spot payload"
            )));
        }
    };
    let mut light = Light::new(
        kind,
        raw.color.unwrap_or([1.0; 3]),
        raw.intensity.unwrap_or(1.0),
    );
    light.name = raw.name;
    light.source_index = crate::provenance::index(index)?;
    light.metadata = doc.metadata(raw.extras.as_deref(), raw.extensions.as_ref())?;
    if !light.is_valid() || light.color.iter().any(|&channel| channel > 1.0) {
        return Err(ImportError::invalid_data(format!(
            "light {index} has invalid emission, range, or cone parameters"
        )));
    }
    Ok(light)
}
