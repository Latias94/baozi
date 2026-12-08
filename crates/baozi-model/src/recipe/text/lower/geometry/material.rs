use super::*;
use crate::material::MaterialDef;
use crate::recipe::text::{decode, write_json};
use crate::texture::TextureDef;
use serde::{Serialize, de::DeserializeOwned};

#[derive(Default)]
pub(in crate::recipe::text::lower) struct PrivateAssets {
    values: Map<String, Json>,
    content: BTreeMap<String, String>,
}

impl Lowerer<'_, '_> {
    pub(in crate::recipe::text::lower) fn private_material(
        &mut self,
        token: Token,
        value: &Value,
    ) -> Result<(), TextError> {
        self.private_asset(token, value, Record::Material, MaterialDef::validate)
    }

    pub(in crate::recipe::text::lower) fn private_texture(
        &mut self,
        token: Token,
        value: &Value,
    ) -> Result<(), TextError> {
        self.private_asset(token, value, Record::Texture, TextureDef::validate)
    }

    fn private_asset<T: Serialize + DeserializeOwned>(
        &mut self,
        token: Token,
        value: &Value,
        record: Record,
        validate: impl FnOnce(&T) -> Result<(), ModelError>,
    ) -> Result<(), TextError> {
        self.check_new_name(token)?;
        let frame = self.calls.last().expect("private asset inside a callable");
        let file = frame.file;
        let part = frame.name;
        let asset = self.name(token)?;
        if asset.contains("__") {
            return Err(TextError::invalid(
                token.span,
                "private asset names cannot contain `__`",
            ));
        }
        let (collection, stem) = if record == Record::Material {
            ("materials", "mat")
        } else {
            ("textures", "tex")
        };
        let parent = self.map.key(0, collection, self.ledger)?;
        let id = self.map.detached(self.ledger)?;
        let before = self.json_bytes.len;
        let json = self.value(value, Rule::Record(record), id, Some(token.span))?;
        self.json_bytes.len = before;
        decode::charge_decode(self.ledger, &json)?;
        let typed: T = serde::Deserialize::deserialize(&json)
            .map_err(|error| TextError::invalid(value.span, error.to_string()))?;
        validate(&typed).map_err(|error| TextError::at(error, value.span))?;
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
            let key = if file == 0 {
                self.counted_name(
                    format_args!("~__{stem}__{part}__{asset}__{hash}"),
                    token.span,
                )?
            } else {
                self.counted_name(
                    format_args!("~__{stem}__m{file}__{part}__{asset}__{hash}"),
                    token.span,
                )?
            };
            let assets = if record == Record::Material {
                &mut self.private_materials
            } else {
                &mut self.private_textures
            };
            if let Some(existing) = assets.content.get(&key) {
                if *existing == content {
                    selected = Some(key);
                    break;
                }
            } else {
                self.json_bytes.field(&key, !assets.content.is_empty())?;
                self.json_bytes.value(&json)?;
                charge_map_entry::<String, String>(self.ledger)?;
                charge_map_entry::<String, Json>(self.ledger)?;
                let target = self.map.key(parent, &key, self.ledger)?;
                self.map.move_origin_tree(target, id);
                self.ledger.charge_buffer(key.len(), 2)?;
                assets.values.insert(key.clone(), json);
                assets.content.insert(key.clone(), content);
                selected = Some(key);
                break;
            }
        }
        let key = selected
            .ok_or_else(|| TextError::invalid(token.span, "private asset SHA-256 collision"))?;
        let binding = if record == Record::Material {
            Typed {
                ty: Ty::Material,
                value: Val::Material(key),
            }
        } else {
            Typed {
                ty: Ty::String,
                value: Val::String(key),
            }
        };
        push(&mut self.bindings, (asset, binding), self.ledger)?;
        Ok(())
    }

    pub(super) fn finish_materials(
        &mut self,
        root: &mut Map<String, Json>,
    ) -> Result<Vec<u32>, TextError> {
        if self.private_materials.values.is_empty() {
            return Ok(Vec::new());
        }
        let mut slots = Vec::new();
        let materials = self
            .collection(root, "materials", Json::Object(Map::new()))?
            .as_object_mut()
            .expect("materials map");
        self.json_bytes.add(usize::from(!materials.is_empty()))?;
        materials.sort_keys();
        push(&mut slots, 0, self.ledger)?;
        let mut private_keys = self.private_materials.content.keys().peekable();
        let mut shift = 0;
        for (index, name) in materials.keys().enumerate() {
            self.control.check()?;
            self.ledger.charge_work(1)?;
            while private_keys.peek().is_some_and(|key| *key < name) {
                self.control.check()?;
                self.ledger.charge_work(1)?;
                private_keys.next();
                shift += 1;
            }
            if private_keys.peek().is_some_and(|key| *key == name) {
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
            let slot = u32::try_from(index + shift + 1).map_err(|_| overflow())?;
            push(&mut slots, slot, self.ledger)?;
        }
        if shift == 0 {
            let bytes = product(slots.capacity(), size_of::<u32>())?;
            slots = Vec::new();
            self.ledger.release_memory(bytes);
        }
        for (name, def) in std::mem::take(&mut self.private_materials.values) {
            self.control.check()?;
            self.ledger.charge_work(1)?;
            materials.insert(name, def);
        }
        Ok(slots)
    }

    pub(super) fn finish_textures(
        &mut self,
        root: &mut Map<String, Json>,
    ) -> Result<(), TextError> {
        if self.private_textures.values.is_empty() {
            return Ok(());
        }
        let textures = self
            .collection(root, "textures", Json::Object(Map::new()))?
            .as_object_mut()
            .expect("textures map");
        self.json_bytes.add(usize::from(!textures.is_empty()))?;
        for (name, def) in std::mem::take(&mut self.private_textures.values) {
            self.control.check()?;
            self.ledger.charge_work(1)?;
            if textures.insert(name, def).is_some() {
                return Err(TextError::invalid(
                    TextSpan::new(0, 0),
                    "duplicate private texture name",
                ));
            }
        }
        Ok(())
    }
}
