use std::collections::BTreeMap;
use std::mem::size_of;

use baozi_core::{AnimationMarker, GeometryRoleFlags as Roles, MetadataMap, MetadataValue};
use baozi_import::{Diagnostic, ImportError, ImportMode, util::alloc::try_reserve};
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::{
    DecodeContext,
    budget::DecodeBudget,
    schema::{json_error, parse_metadata_value},
};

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
    markers: Option<Vec<&'a RawValue>>,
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

fn recover_marker(ctx: &mut impl DecodeContext, message: String) -> Result<(), ImportError> {
    if ctx.mode() == ImportMode::Strict {
        return Err(ImportError::invalid_data(message));
    }
    ctx.warn(Diagnostic::warning("gltf.animation_marker", message));
    Ok(())
}

fn decode_marker_entries(
    raw_entries: Vec<&RawValue>,
    source_label: &str,
    budget: &DecodeBudget,
    ctx: &mut impl DecodeContext,
) -> Result<Vec<AnimationMarker>, ImportError> {
    let mut out = Vec::new();
    try_reserve(&mut out, raw_entries.len(), "glTF animation markers")?;
    for (idx, raw_entry) in raw_entries.into_iter().enumerate() {
        ctx.check_cancelled()?;
        let raw = match serde_json::from_str::<RawAnimationMarker<'_>>(raw_entry.get()) {
            Ok(parsed) => parsed,
            Err(_) => {
                recover_marker(ctx, format!("ignored malformed {source_label} entry {idx}"))?;
                continue;
            }
        };
        if raw.name.is_empty() || !raw.time.is_finite() || raw.time < 0.0 {
            recover_marker(
                ctx,
                format!("ignored {source_label} entry {idx} with empty name or invalid time"),
            )?;
            continue;
        }
        let duration = match raw.duration {
            Some(d) if d.is_finite() && d >= 0.0 && (raw.time + d).is_finite() => Some(d),
            Some(_) => {
                recover_marker(
                    ctx,
                    format!("ignored {source_label} entry {idx} with invalid duration"),
                )?;
                continue;
            }
            None => None,
        };
        let metadata = match raw.metadata {
            Some(value) => match parse_metadata_value(value)? {
                MetadataValue::Map(map) => map,
                _ => {
                    recover_marker(
                        ctx,
                        format!("ignored non-object metadata on {source_label} entry {idx}"),
                    )?;
                    MetadataMap::new()
                }
            },
            None => MetadataMap::new(),
        };
        budget.charge_arrays(&[
            (1, size_of::<AnimationMarker>()),
            (raw.name.len(), 1),
            (metadata.len(), size_of::<(String, MetadataValue)>()),
        ])?;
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
    budget: &DecodeBudget,
    ctx: &mut impl DecodeContext,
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
    let mut handled_by_baozi_v1 = false;
    let mut markers = Vec::new();
    let mut consumed_community_markers = false;

    if !ignore
        && let Some(payload) = baozi_payload
        && payload.get().starts_with('{')
    {
        match serde_json::from_str::<BaoziAnimationExtras<'_>>(payload.get()) {
            Ok(extras) if extras.version == 1 => {
                handled_by_baozi_v1 = true;
                if let Some(entries) = extras.markers {
                    markers = decode_marker_entries(entries, "extras.baozi.markers", budget, ctx)?;
                }
            }
            Ok(_) => {}
            Err(_) => {
                recover_marker(
                    ctx,
                    "ignored malformed extras.baozi animation payload".into(),
                )?;
            }
        }
    }

    // Fallback for community/Blender `extras.markers` arrays ONLY when `extras.baozi` v1 is absent.
    // Remove the consumed `"markers"` key from `fields` so deleted or sliced markers never resurrect
    // on glTF round-trip.
    if !handled_by_baozi_v1
        && !ignore
        && let Some(raw_markers) = fields.get("markers").copied()
        && raw_markers.get().starts_with('[')
        && let Ok(entries) = serde_json::from_str::<Vec<&RawValue>>(raw_markers.get())
    {
        markers = decode_marker_entries(entries, "extras.markers", budget, ctx)?;
        fields.remove("markers");
        consumed_community_markers = true;
    }

    let metadata = if (baozi_payload.is_some() || consumed_community_markers) && fields.is_empty() {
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
