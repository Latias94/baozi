use std::collections::BTreeMap;

use baozi_core::{GeometryRoleFlags as Roles, MetadataMap, MetadataValue};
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
