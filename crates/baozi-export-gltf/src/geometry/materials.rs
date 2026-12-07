use std::collections::{BTreeMap, BTreeSet, HashMap, hash_map::Entry};

use baozi_export::{ExportContext, ExportError};
use serde_json::{Map, Value};

use crate::{Builder, CHECK_ROWS};

#[derive(Default)]
pub(crate) struct MaterialUses(HashMap<(usize, usize), usize>);

impl MaterialUses {
    pub(crate) fn destinations(
        &self,
        ctx: &ExportContext<'_>,
    ) -> Result<BTreeMap<usize, BTreeSet<usize>>, ExportError> {
        let mut destinations: BTreeMap<_, BTreeSet<_>> = BTreeMap::new();
        for (index, (&(source, _), &emitted)) in self.0.iter().enumerate() {
            if index % CHECK_ROWS == 0 {
                ctx.check_cancelled()?;
            }
            destinations.entry(source).or_default().insert(emitted);
        }
        Ok(destinations)
    }

    pub(super) fn resolve(
        &mut self,
        builder: &mut Builder<'_, '_>,
        material: usize,
        uv_sets: usize,
    ) -> Result<usize, ExportError> {
        let entry = match self.0.entry((material, uv_sets)) {
            Entry::Occupied(entry) => return Ok(*entry.get()),
            Entry::Vacant(entry) => entry,
        };
        let materials = builder
            .root
            .get_mut("materials")
            .and_then(Value::as_array_mut)
            .expect("wrote referenced materials");
        let original_id =
            builder.resources.materials[material].expect("retained primitive material");
        let original = materials[original_id].as_object().expect("material object");
        let id = if has_unbound_textures(original, uv_sets) {
            builder.ctx.warn_loss("gltf.material_uv", format!("material {material} references unavailable texture coordinates; omitted affected textures"))?;
            let mut mapped = original.clone();
            omit_unbound_textures(&mut mapped, uv_sets);
            let index = materials.len();
            builder
                .deferred_metadata
                .clone_material(original_id, index, &mut mapped);
            materials.push(Value::Object(mapped));
            index
        } else {
            original_id
        };
        entry.insert(id);
        Ok(id)
    }
}

fn has_unbound_textures(fields: &Map<String, Value>, sets: usize) -> bool {
    fields.iter().any(|(field, entry)| {
        field != "extras"
            && (uses_unavailable_uv(field, entry, sets)
                || entry
                    .as_object()
                    .is_some_and(|nested| has_unbound_textures(nested, sets)))
    })
}

fn omit_unbound_textures(fields: &mut Map<String, Value>, sets: usize) {
    fields.retain(|field, entry| {
        if uses_unavailable_uv(field, entry, sets) {
            return false;
        }
        if field != "extras"
            && let Some(nested) = entry.as_object_mut()
        {
            omit_unbound_textures(nested, sets);
        }
        true
    });
}

fn uses_unavailable_uv(field: &str, entry: &Value, sets: usize) -> bool {
    field.ends_with("Texture")
        && field != "matcapTexture"
        && entry.get("index").is_some()
        && entry
            .pointer("/extensions/KHR_texture_transform/texCoord")
            .or_else(|| entry.get("texCoord"))
            .and_then(Value::as_u64)
            .unwrap_or_default()
            >= sets as u64
}
