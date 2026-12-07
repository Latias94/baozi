use std::collections::BTreeMap;
use std::fmt::Write;

use baozi_model::Recipe;
use baozi_model::material::{MaterialDef, MaterialSlotId};
use baozi_model::recipe::NodeDef;
use baozi_model::selector::FaceSelector;

use crate::assets::placed_definitions;
use crate::{SessionError, SessionErrorKind};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Binding {
    Material {
        name: String,
        authored_slot: u32,
    },
    Unassigned {
        authored_slot: u32,
        palette_size: usize,
    },
}

#[derive(PartialEq, Eq)]
enum RuntimeMaterialSource {
    Imported(String),
    Baked { definition: String, source: String },
    Decaled { definition: String, source: String },
}

/// Interns selector bindings until publication, so a removed slot cannot alias a
/// surviving material simply because an edit gave the two the same slot number.
pub(super) struct MaterialSlots {
    palette: Vec<String>,
    runtime_sources: Vec<RuntimeMaterialSource>,
    bindings: Vec<Binding>,
    ids: BTreeMap<Binding, u32>,
}

impl MaterialSlots {
    pub(super) fn new(recipe: &mut Recipe) -> Result<Self, SessionError> {
        let mut slots = Self {
            palette: Vec::new(),
            runtime_sources: material_sources(recipe),
            bindings: Vec::new(),
            ids: BTreeMap::new(),
        };
        slots.update_palette(&recipe.materials);
        for def in recipe.defs.values_mut() {
            slots.bind(def, "")?;
        }
        Ok(slots)
    }

    pub(super) fn update_palette(&mut self, materials: &BTreeMap<String, MaterialDef>) {
        self.palette = materials.keys().cloned().collect();
    }

    pub(super) fn bind(
        &mut self,
        def: &mut NodeDef,
        edited_path: &str,
    ) -> Result<(), SessionError> {
        visit(def, |path, slot| {
            let edited = path == edited_path
                || path
                    .strip_prefix(edited_path)
                    .is_some_and(|suffix| suffix.starts_with('/'));
            if edited && slot.0 != 0 {
                let authored_slot = slot.0;
                let binding = match self.palette.get((authored_slot - 1) as usize) {
                    Some(name) => Binding::Material {
                        name: name.clone(),
                        authored_slot,
                    },
                    None => Binding::Unassigned {
                        authored_slot,
                        palette_size: self.palette.len(),
                    },
                };
                let next_id = self.bindings.len() + 1;
                let id = match self.ids.get(&binding) {
                    Some(&id) => id,
                    None => {
                        let id = slot_number(next_id)?;
                        self.bindings.push(binding.clone());
                        self.ids.insert(binding, id);
                        id
                    }
                };
                slot.0 = id;
            }
            Ok(())
        })
    }

    pub(super) fn finish(self, recipe: &mut Recipe) -> Result<usize, SessionError> {
        let final_slots = recipe
            .materials
            .keys()
            .enumerate()
            .map(|(index, name)| Ok((name.as_str(), slot_number(index + 1)?)))
            .collect::<Result<BTreeMap<_, _>, SessionError>>()?;
        let has_runtime_slots = recipe.defs.values().any(|def| {
            matches!(
                def,
                NodeDef::ExternalSolid { material: None, .. }
                    | NodeDef::BakeSurfaceMaps { .. }
                    | NodeDef::ProjectDecal { .. }
            )
        });
        let can_shift_runtime_slots =
            !self.runtime_sources.is_empty() && self.runtime_sources == material_sources(recipe);
        let had_derived_slots = self.runtime_sources.iter().any(|source| {
            matches!(
                source,
                RuntimeMaterialSource::Baked { .. } | RuntimeMaterialSource::Decaled { .. }
            )
        });
        let mut remapped = 0;
        for (definition, def) in &mut recipe.defs {
            visit(def, |path, slot| {
                if slot.0 == 0 {
                    return Ok(());
                }
                let binding = &self.bindings[(slot.0 - 1) as usize];
                let (new, old) = match binding {
                    Binding::Material {
                        name,
                        authored_slot,
                    } => {
                        let new = final_slots.get(name.as_str()).copied().ok_or_else(|| {
                            invalid_slot(
                                definition,
                                path,
                                format!("references removed material {name:?}"),
                            )
                        })?;
                        (new, *authored_slot)
                    }
                    Binding::Unassigned {
                        authored_slot,
                        palette_size,
                    } if has_runtime_slots && *palette_size == final_slots.len() => {
                        (*authored_slot, *authored_slot)
                    }
                    Binding::Unassigned {
                        authored_slot,
                        palette_size,
                    } if can_shift_runtime_slots => {
                        let offset = *authored_slot as usize - *palette_size;
                        let index = final_slots
                            .len()
                            .checked_add(offset)
                            .ok_or_else(slot_overflow)?;
                        let new = slot_number(index)?;
                        (new, *authored_slot)
                    }
                    Binding::Unassigned { authored_slot, .. }
                        if !has_runtime_slots
                            && !had_derived_slots
                            && (*authored_slot as usize) <= final_slots.len() =>
                    {
                        (*authored_slot, *authored_slot)
                    }
                    Binding::Unassigned { authored_slot, .. } => {
                        return Err(invalid_slot(
                            definition,
                            path,
                            format!(
                                "cannot resolve material slot {authored_slot}; update the selector for the final palette"
                            ),
                        ));
                    }
                };
                slot.0 = new;
                remapped += usize::from(new != old);
                Ok(())
            })?;
        }
        Ok(remapped)
    }
}

fn material_sources(recipe: &Recipe) -> Vec<RuntimeMaterialSource> {
    placed_definitions(recipe, |name, def| match def {
        NodeDef::ExternalSolid {
            logical_ref,
            material: None,
            ..
        } => Some(RuntimeMaterialSource::Imported(logical_ref.clone())),
        NodeDef::BakeSurfaceMaps { source, .. } => Some(RuntimeMaterialSource::Baked {
            definition: name.to_owned(),
            source: source.clone(),
        }),
        NodeDef::ProjectDecal { source, .. } => Some(RuntimeMaterialSource::Decaled {
            definition: name.to_owned(),
            source: source.clone(),
        }),
        _ => None,
    })
}

fn slot_number(index: usize) -> Result<u32, SessionError> {
    u32::try_from(index).map_err(|_| slot_overflow())
}

fn slot_overflow() -> SessionError {
    SessionError::new(
        SessionErrorKind::BudgetExceeded,
        "too many material slot bindings",
    )
}

fn invalid_slot(def: &str, path: &str, message: String) -> SessionError {
    SessionError::new(
        SessionErrorKind::InvalidRecipe,
        format!("definition {def:?} at {path} {message}"),
    )
}

fn visit(
    def: &mut NodeDef,
    mut visitor: impl FnMut(&str, &mut MaterialSlotId) -> Result<(), SessionError>,
) -> Result<(), SessionError> {
    if let Some((path, selector)) = face_selector_mut(def) {
        walk(selector, &mut path.to_owned(), &mut visitor)?;
    }
    Ok(())
}

pub(super) fn face_selector_mut(def: &mut NodeDef) -> Option<(&'static str, &mut FaceSelector)> {
    match def {
        NodeDef::PaintMaterial { selector, .. }
        | NodeDef::TagFaces { selector, .. }
        | NodeDef::InsetFaces { selector, .. }
        | NodeDef::ExtrudeFaces { selector, .. } => Some(("/selector", selector)),
        NodeDef::Shell {
            open_faces: Some(selector),
            ..
        } => Some(("/open_faces", selector)),
        NodeDef::ProjectDecal { face_selector, .. } => Some(("/face_selector", face_selector)),
        _ => None,
    }
}

fn walk(
    selector: &mut FaceSelector,
    path: &mut String,
    visitor: &mut impl FnMut(&str, &mut MaterialSlotId) -> Result<(), SessionError>,
) -> Result<(), SessionError> {
    let len = path.len();
    match selector {
        FaceSelector::Material(slot) => {
            path.push_str("/material");
            visitor(path, slot)?;
        }
        FaceSelector::Not(inner) => {
            path.push_str("/not");
            walk(inner, path, visitor)?;
        }
        FaceSelector::And(items) => walk_items(items, "and", path, visitor)?,
        FaceSelector::Or(items) => walk_items(items, "or", path, visitor)?,
        FaceSelector::All
        | FaceSelector::Top
        | FaceSelector::Bottom
        | FaceSelector::Sides
        | FaceSelector::FromPart(_)
        | FaceSelector::Facing { .. }
        | FaceSelector::InBox { .. }
        | FaceSelector::Tag(_)
        | FaceSelector::AreaGt(_) => {}
    }
    path.truncate(len);
    Ok(())
}

fn walk_items(
    items: &mut [FaceSelector],
    operator: &str,
    path: &mut String,
    visitor: &mut impl FnMut(&str, &mut MaterialSlotId) -> Result<(), SessionError>,
) -> Result<(), SessionError> {
    let len = path.len();
    for (index, item) in items.iter_mut().enumerate() {
        write!(path, "/{operator}/{index}").expect("writing to a String is infallible");
        walk(item, path, visitor)?;
        path.truncate(len);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::{json, to_value};

    use crate::edit::tests::{revision, run};

    use super::*;

    #[test]
    fn face_ops_remap_nested_material_slots() {
        let baseline = revision(json!([{"op":"replace_recipe","recipe":{
            "schema_version":1, "materials":{"blue":{}},
            "defs":{
                "body":{"op":"box","size":[1,1,1]},
                "inset":{"op":"inset_faces","source":"body","distance":0.1,"selector":{"and":["top",{"material":1}]}},
                "extruded":{"op":"extrude_faces","source":"inset","distance":0.1,"selector":{"not":{"material":1}}}
            },
            "roots":[{"source":"extruded"}]
        }}]));
        let recipe = run(
            json!([{"op":"upsert_material","name":"aqua","material":{}}]),
            Some(&baseline),
        )
        .unwrap()
        .recipe;
        assert_eq!(
            to_value(&recipe.defs["inset"]).unwrap()["selector"]["and"][1],
            json!({"material":2})
        );
        assert_eq!(
            to_value(&recipe.defs["extruded"]).unwrap()["selector"]["not"],
            json!({"material":2})
        );
    }

    #[test]
    fn imported_slots_shift_with_the_named_palette_if_import_order_agrees() {
        let baseline = revision(json!([{"op":"replace_recipe","recipe":{
            "schema_version":1, "materials":{"named":{}},
            "defs":{
                "a":{"op":"external_solid","logical_ref":"a.stl"},
                "b":{"op":"external_solid","logical_ref":"b.stl"},
                "tag":{"op":"tag_faces","source":"a","tag":"cap","selector":{"material":3}}
            },
            "roots":[{"source":"b","children":[{"source":"tag"}]}]
        }}]));
        let add = json!({"op":"upsert_material","name":"new","material":{}});
        let candidate = run(json!([add.clone()]), Some(&baseline)).unwrap();
        assert_eq!(
            to_value(&candidate.recipe.defs["tag"]).unwrap()["selector"],
            json!({"material":4})
        );
        assert_eq!(
            candidate.diagnostics[0].code,
            "session.material_slot_remapped"
        );

        let candidate = run(
            json!([{"op":"remove_material","name":"named"}]),
            Some(&baseline),
        )
        .unwrap();
        assert_eq!(
            to_value(&candidate.recipe.defs["tag"]).unwrap()["selector"],
            json!({"material":2})
        );

        let error = run(
            json!([
                {"op":"upsert_root","target":{"index":0},"root":{"source":"tag"}},
                {"op":"upsert_root","target":"append","root":{"source":"b"}},
                add
            ]),
            Some(&baseline),
        )
        .unwrap_err();
        assert_eq!(error.kind, SessionErrorKind::InvalidRecipe);
    }
}
