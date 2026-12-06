use super::*;
use crate::material::MaterialDef;
use crate::recipe::metadata::Discriminator;
use crate::recipe::text::{decode, write_json};

impl Lowerer<'_, '_> {
    pub(in crate::recipe::text::lower) fn private_material(
        &mut self,
        token: Token,
        value: &Value,
    ) -> Result<(), TextError> {
        self.check_new_name(token)?;
        let part = self
            .calls
            .last()
            .expect("private material inside a part")
            .name;
        let material = self.name(token)?;
        if material.contains("__") {
            return Err(TextError::invalid(
                token.span,
                "private material names cannot contain `__`",
            ));
        }
        let parent = self.map.key(0, "materials", self.ledger)?;
        let id = self.map.key(parent, &material, self.ledger)?;
        let before = self.json_bytes.len;
        let json = self.value(value, Rule::Record(Record::Material), id, Some(token.span))?;
        self.json_bytes.len = before;
        decode::charge_decode(self.ledger, &json)?;
        let typed: MaterialDef = serde::Deserialize::deserialize(&json)
            .map_err(|error| TextError::invalid(value.span, error.to_string()))?;
        typed
            .validate()
            .map_err(|error| TextError::at(error, value.span))?;
        let mut workspace =
            LoweredJsonBytes::new(self.limits.lowered_json_limit(self.ledger.budget()));
        workspace.value(&typed)?;
        self.ledger.charge_buffer(workspace.len, 6)?;
        let raw = serde_json::to_string(&typed).map_err(crate::recipe::text::json_error)?;
        let mut canonical: Json =
            serde_json::from_str(&raw).map_err(crate::recipe::text::json_error)?;
        canonical.sort_all_objects();
        let content = write_json(
            &canonical,
            self.ledger,
            self.limits.lowered_json_limit(self.ledger.budget()),
        )?;
        self.ledger.charge_memory(64)?;
        let hash = crate::recipe::canonical::sha256_hex(content.as_bytes());
        let mut selected = None;
        for length in [8, 16, 32, 64] {
            let hash = &hash[..length];
            let key = self.counted_name(
                format_args!("~__mat__{part}__{material}__{hash}"),
                token.span,
            )?;
            if let Some(existing) = self.private_content.get(&key) {
                if *existing == content {
                    selected = Some(key);
                    break;
                }
            } else {
                self.json_bytes
                    .field(&key, !self.private_content.is_empty())?;
                self.json_bytes.value(&json)?;
                charge_map_entry::<String, String>(self.ledger)?;
                charge_map_entry::<String, Json>(self.ledger)?;
                let id = self.map.key(parent, &key, self.ledger)?;
                self.origin(id, value.span, Some(token.span))?;
                let stored = self.copy_string(&key)?;
                let hashed = self.copy_string(&key)?;
                self.private_materials.insert(stored, json);
                self.private_content.insert(hashed, content);
                selected = Some(key);
                break;
            }
        }
        let key = selected
            .ok_or_else(|| TextError::invalid(token.span, "private material SHA-256 collision"))?;
        push(
            &mut self.bindings,
            (
                material,
                Typed {
                    ty: Ty::Material,
                    value: Val::Material(key),
                },
            ),
            self.ledger,
        )?;
        Ok(())
    }

    pub(super) fn finish_materials(
        &mut self,
        root: &mut Map<String, Json>,
    ) -> Result<(), TextError> {
        if self.private_materials.is_empty() {
            return Ok(());
        }
        let mut slots = Vec::new();
        let materials = self
            .collection(root, "materials", Json::Object(Map::new()))?
            .as_object_mut()
            .expect("materials map");
        push(&mut slots, 0, self.ledger)?;
        for (index, name) in materials.keys().enumerate() {
            self.control.check()?;
            if self.private_materials.contains_key(name) {
                use crate::recipe::text::PathSegment;
                let path = [
                    PathSegment::Key("materials".into()),
                    PathSegment::Key(name.clone()),
                ];
                let span = self
                    .map
                    .get(&path)
                    .map_or(TextSpan::new(0, 0), |origin| origin.span);
                return Err(duplicate(name, span));
            }
            let shift = self
                .private_materials
                .keys()
                .filter(|key| *key < name)
                .count();
            let slot = u32::try_from(index + shift + 1).map_err(|_| overflow())?;
            push(&mut slots, slot, self.ledger)?;
        }
        let palette_shifted = slots
            .iter()
            .copied()
            .enumerate()
            .any(|(old, new)| old != new as usize);
        if palette_shifted {
            for node in self.defs.values_mut() {
                remap(
                    node,
                    Rule::Record(Record::Node),
                    &slots,
                    self.ledger,
                    self.control,
                )?;
            }
        }
        for (name, def) in std::mem::take(&mut self.private_materials) {
            materials.insert(name, def);
        }
        Ok(())
    }
}

fn remap(
    value: &mut Json,
    rule: Rule,
    slots: &[u32],
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), TextError> {
    control.check()?;
    ledger.charge_work(1)?;
    match value {
        Json::Array(items) => {
            for (index, item) in items.iter_mut().enumerate() {
                remap(
                    item,
                    rule.element_at(index).unwrap_or(PLAIN),
                    slots,
                    ledger,
                    control,
                )?;
            }
        }
        Json::Object(fields) => {
            if rule.record_kind() == Some(Record::FaceSelector)
                && let Some(slot) = fields.get_mut("material")
                && let Some(index) = slot.as_u64().and_then(|value| usize::try_from(value).ok())
                && let Some(&mapped) = slots.get(index)
            {
                *slot = Json::from(mapped);
            }
            let variant = rule.record_descriptor().and_then(|record| {
                let Discriminator::Internal(tag) = record.discriminator else {
                    return None;
                };
                let name = fields.get(tag.name)?.as_str()?;
                record.variant(name).map(|variant| variant.name)
            });
            for (key, value) in fields {
                let field = rule.field_with_sibling(key, variant, |_| None);
                remap(value, field, slots, ledger, control)?;
            }
        }
        _ => {}
    }
    Ok(())
}
