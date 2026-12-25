use std::collections::BTreeMap;

use baozi_core::{AnimationMarker, GeometryRoleFlags as Roles, MetadataMap, MetadataValue};
use baozi_import::ImportError;
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::schema::{json_error, parse_metadata_value};

#[derive(Default, Deserialize)]
pub(super) struct BaoziExtras {
    #[serde(rename = "v")]
    version: u8,
    #[serde(default)]
    pub(super) site: bool,
    roles: Option<Vec<Role>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Role {
    Visual,
    Collider,
    Mass,
    Manufacturable,
}

impl BaoziExtras {
    pub(super) fn roles(self) -> Option<Roles> {
        let roles = self.roles?;
        let flags = roles.into_iter().fold(!Roles::SOLID_DEFAULT, |mask, role| {
            let flag = match role {
                Role::Visual => Roles::VISUAL,
                Role::Collider => Roles::COLLIDER,
                Role::Mass => Roles::STRUCTURAL_MASS,
                Role::Manufacturable => Roles::MANUFACTURABLE,
            };
            mask | flag
        });
        Some(flags)
    }
}

pub(super) fn read(
    raw: Option<&RawValue>,
    ignore: bool,
) -> Result<(Option<MetadataValue>, BaoziExtras), ImportError> {
    let Some(raw) = raw else {
        return Ok((None, BaoziExtras::default()));
    };
    if !raw.get().starts_with('{') {
        return Ok((Some(parse_metadata_value(raw)?), BaoziExtras::default()));
    }

    // Keep the reserved payload raw so it can be skipped without decoding it as metadata.
    let mut fields: BTreeMap<String, &RawValue> =
        serde_json::from_str(raw.get()).map_err(json_error)?;
    let payload = fields.remove("baozi");
    let metadata = if payload.is_some() && fields.is_empty() {
        None
    } else {
        let mut extras = MetadataMap::new();
        for (key, value) in fields {
            extras.insert(key, parse_metadata_value(value)?);
        }
        Some(MetadataValue::Map(extras))
    };
    let baozi = payload
        .filter(|raw| !ignore && raw.get().starts_with('{'))
        .and_then(|raw| serde_json::from_str::<BaoziExtras>(raw.get()).ok())
        .filter(|extras| extras.version == 1)
        .unwrap_or_default();
    Ok((metadata, baozi))
}

#[derive(Deserialize)]
struct BaoziAnimationExtras<'a> {
    #[serde(rename = "v")]
    version: u8,
    #[serde(borrow, default)]
    markers: Vec<RawAnimationMarker<'a>>,
}

#[derive(Deserialize)]
struct RawAnimationMarker<'a> {
    name: String,
    time: f64,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(borrow, default)]
    metadata: Option<&'a RawValue>,
}

fn decode_markers(
    raw_markers: Vec<RawAnimationMarker<'_>>,
) -> Result<Vec<AnimationMarker>, ImportError> {
    let mut out = Vec::new();
    for raw in raw_markers {
        if raw.name.is_empty() || !raw.time.is_finite() || raw.time < 0.0 {
            continue;
        }
        let duration = match raw.duration {
            Some(d) if d.is_finite() && d >= 0.0 => Some(d),
            Some(_) => continue,
            None => None,
        };
        let metadata = match raw.metadata {
            Some(value) => match parse_metadata_value(value)? {
                MetadataValue::Map(map) => map,
                _ => MetadataMap::new(),
            },
            None => MetadataMap::new(),
        };
        let mut marker = AnimationMarker::new(raw.name, raw.time);
        if let Some(d) = duration {
            marker = marker.with_duration(d);
        }
        if !metadata.is_empty() {
            marker = marker.with_metadata(metadata);
        }
        out.push(marker);
    }
    Ok(out)
}

pub(super) fn read_animation(
    raw: Option<&RawValue>,
    ignore: bool,
) -> Result<(Option<MetadataValue>, Vec<AnimationMarker>), ImportError> {
    let Some(raw) = raw else {
        return Ok((None, Vec::new()));
    };
    if !raw.get().starts_with('{') {
        return Ok((Some(parse_metadata_value(raw)?), Vec::new()));
    }

    let mut fields: BTreeMap<String, &RawValue> =
        serde_json::from_str(raw.get()).map_err(json_error)?;
    let baozi_payload = fields.remove("baozi");
    let mut markers = baozi_payload
        .filter(|raw| !ignore && raw.get().starts_with('{'))
        .and_then(|raw| serde_json::from_str::<BaoziAnimationExtras<'_>>(raw.get()).ok())
        .filter(|extras| extras.version == 1)
        .map(|extras| decode_markers(extras.markers))
        .transpose()?
        .unwrap_or_default();

    // Optional fallback for common community/Blender `extras.markers` arrays when `extras.baozi`
    // did not supply markers.
    if markers.is_empty()
        && !ignore
        && let Some(raw_markers) = fields.get("markers").copied()
        && raw_markers.get().starts_with('[')
        && let Ok(parsed) = serde_json::from_str::<Vec<RawAnimationMarker<'_>>>(raw_markers.get())
    {
        markers = decode_markers(parsed)?;
    }

    let metadata = if baozi_payload.is_some() && fields.is_empty() {
        None
    } else {
        let mut extras = MetadataMap::new();
        for (key, value) in fields {
            extras.insert(key, parse_metadata_value(value)?);
        }
        Some(MetadataValue::Map(extras))
    };
    Ok((metadata, markers))
}
