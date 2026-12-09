use std::collections::BTreeMap;
use std::fmt::Write;

use baozi_model::csg::CsgControl;
use baozi_model::material::{MaterialDef, MaterialSlotId};
use baozi_model::recipe::NodeDef;
use baozi_model::selector::FaceSelector;
use baozi_model::{ModelLedger, Recipe};

use crate::assets::placed_definitions;
use crate::revision::invalid_model;
use crate::{SessionError, SessionErrorKind};

#[cfg(test)]
mod derived_tests;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Binding {
    Material {
        name: String,
        authored_slot: u32,
    },
    Unassigned {
        authored_slot: u32,
        palette_size: usize,
        source_order: usize,
    },
}

#[derive(Debug, PartialEq, Eq)]
enum RuntimeMaterialSource {
    Imported(String),
    Baked { definition: String, source: String },
    Decaled { definition: String, source: String },
}

impl RuntimeMaterialSource {
    fn is_derived(&self) -> bool {
        matches!(self, Self::Baked { .. } | Self::Decaled { .. })
    }
}

enum RuntimeSlotStatus {
    Stable,
    Stale,
    Unresolved,
}

/// Interns selector bindings until publication, so a removed slot cannot alias a
/// surviving material simply because an edit gave the two the same slot number.
pub(super) struct MaterialSlots {
    palette: Vec<String>,
    // Selectors authored at different points in a batch can see different source orders.
    source_orders: Vec<Vec<RuntimeMaterialSource>>,
    bindings: Vec<Binding>,
    ids: BTreeMap<Binding, u32>,
}

impl MaterialSlots {
    pub(super) fn new(
        recipe: &mut Recipe,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, SessionError> {
        let mut slots = Self {
            palette: Vec::new(),
            source_orders: Vec::new(),
            bindings: Vec::new(),
            ids: BTreeMap::new(),
        };
        slots.capture_sources(recipe, ledger, control)?;
        slots.update_palette(&recipe.materials);
        for def in recipe.defs.values_mut() {
            control.check().map_err(invalid_model)?;
            slots.bind(def, "", 0)?;
        }
        Ok(slots)
    }

    pub(super) fn update_palette(&mut self, materials: &BTreeMap<String, MaterialDef>) {
        self.palette = materials.keys().cloned().collect();
    }

    pub(super) fn bind_edited(
        &mut self,
        recipe: &mut Recipe,
        name: &str,
        edited_path: &str,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<(), SessionError> {
        let def = recipe
            .defs
            .get_mut(name)
            .expect("definition was just edited");
        if self.bind(def, edited_path, self.source_orders.len())? {
            self.capture_sources(recipe, ledger, control)?;
        }
        Ok(())
    }

    fn capture_sources(
        &mut self,
        recipe: &Recipe,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<(), SessionError> {
        let sources = material_sources(recipe, ledger, || control.check().map_err(invalid_model))?;
        ledger
            .charge_buffer(1, size_of::<Vec<RuntimeMaterialSource>>())
            .map_err(invalid_model)?;
        self.source_orders
            .try_reserve_exact(1)
            .map_err(allocation)?;
        self.source_orders.push(sources);
        Ok(())
    }

    pub(super) fn rewrite_refs(
        &mut self,
        from: &str,
        to: &str,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<(), SessionError> {
        for entry in self.source_orders.iter_mut().flatten() {
            control.check().map_err(invalid_model)?;
            ledger.charge_work(1).map_err(invalid_model)?;
            match entry {
                RuntimeMaterialSource::Baked { definition, source }
                | RuntimeMaterialSource::Decaled { definition, source } => {
                    for name in [definition, source] {
                        if name == from {
                            *name = copy_source_name(to, ledger)?;
                        }
                    }
                }
                RuntimeMaterialSource::Imported(_) => {}
            }
        }
        Ok(())
    }

    fn bind(
        &mut self,
        def: &mut NodeDef,
        edited_path: &str,
        source_order: usize,
    ) -> Result<bool, SessionError> {
        let mut needs_source_order = false;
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
                    None => {
                        needs_source_order = true;
                        Binding::Unassigned {
                            authored_slot,
                            palette_size: self.palette.len(),
                            source_order,
                        }
                    }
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
        })?;
        Ok(needs_source_order)
    }

    pub(super) fn finish(
        self,
        recipe: &mut Recipe,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<usize, SessionError> {
        let final_sources =
            material_sources(recipe, ledger, || control.check().map_err(invalid_model))?;
        let has_derived_slots = final_sources.iter().any(RuntimeMaterialSource::is_derived);
        ledger
            .charge_buffer(self.source_orders.len(), size_of::<RuntimeSlotStatus>())
            .map_err(invalid_model)?;
        let mut statuses = Vec::with_capacity(self.source_orders.len());
        for sources in self.source_orders {
            control.check().map_err(invalid_model)?;
            ledger.charge_work(sources.len()).map_err(invalid_model)?;
            // With imports alone, keep the legacy numeric fallback when the
            // palette size agrees.
            let status = if !sources.is_empty() && sources == final_sources {
                RuntimeSlotStatus::Stable
            } else if has_derived_slots || sources.iter().any(RuntimeMaterialSource::is_derived) {
                RuntimeSlotStatus::Stale
            } else {
                RuntimeSlotStatus::Unresolved
            };
            statuses.push(status);
        }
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
        let mut remapped = 0;
        for (definition, def) in &mut recipe.defs {
            control.check().map_err(invalid_model)?;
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
                        source_order,
                    } => {
                        let authored = *authored_slot as usize;
                        let final_count = final_slots.len();
                        let can_keep_number = if has_runtime_slots {
                            *palette_size == final_count
                        } else {
                            authored <= final_count
                        };
                        let new = match statuses[*source_order] {
                            RuntimeSlotStatus::Stable => final_count
                                .checked_add(authored - *palette_size)
                                .ok_or_else(slot_overflow)?,
                            RuntimeSlotStatus::Unresolved if can_keep_number => authored,
                            RuntimeSlotStatus::Stale => {
                                return Err(invalid_slot(
                                    definition,
                                    path,
                                    format!(
                                        "references material slot {authored_slot} after its runtime material source order changed. Update the selector for the final palette"
                                    ),
                                ));
                            }
                            RuntimeSlotStatus::Unresolved => {
                                return Err(invalid_slot(
                                    definition,
                                    path,
                                    format!(
                                        "cannot resolve material slot {authored_slot}. Update the selector for the final palette"
                                    ),
                                ));
                            }
                        };
                        (slot_number(new)?, *authored_slot)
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

fn material_sources(
    recipe: &Recipe,
    ledger: &mut ModelLedger,
    check: impl FnMut() -> Result<(), SessionError>,
) -> Result<Vec<RuntimeMaterialSource>, SessionError> {
    placed_definitions(recipe, ledger, check, |name, def, ledger| {
        Ok(match def {
            NodeDef::ExternalSolid {
                logical_ref,
                material: None,
                ..
            } => Some(RuntimeMaterialSource::Imported(copy_source_name(
                logical_ref,
                ledger,
            )?)),
            NodeDef::BakeSurfaceMaps { source, .. } => Some(RuntimeMaterialSource::Baked {
                definition: copy_source_name(name, ledger)?,
                source: copy_source_name(source, ledger)?,
            }),
            NodeDef::ProjectDecal { source, .. } => Some(RuntimeMaterialSource::Decaled {
                definition: copy_source_name(name, ledger)?,
                source: copy_source_name(source, ledger)?,
            }),
            _ => None,
        })
    })
}

fn copy_source_name(name: &str, ledger: &mut ModelLedger) -> Result<String, SessionError> {
    ledger.charge_memory(name.len()).map_err(invalid_model)?;
    let mut copy = String::new();
    copy.try_reserve_exact(name.len()).map_err(allocation)?;
    copy.push_str(name);
    Ok(copy)
}

fn allocation(error: std::collections::TryReserveError) -> SessionError {
    SessionError::new(SessionErrorKind::BudgetExceeded, error)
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
        | NodeDef::ExtrudeFaces { selector, .. }
        | NodeDef::FaceFeature { selector, .. } => Some(("/selector", selector)),
        NodeDef::Shell {
            open_faces: Some(selector),
            ..
        } => Some(("/open_faces", selector)),
        NodeDef::ProjectDecal { face_selector, .. }
        | NodeDef::TransferNormals {
            face_selector: Some(face_selector),
            ..
        } => Some(("/face_selector", face_selector)),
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
        | FaceSelector::Unpainted
        | FaceSelector::AreaGt(_) => {}
        _ => return Err(super::invalid_edit("unsupported face selector")),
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

        let mut reorder = vec![
            json!({"op":"upsert_root","target":{"index":0},"root":{"source":"tag"}}),
            json!({"op":"upsert_root","target":"append","root":{"source":"b"}}),
        ];
        let candidate = run(json!(reorder), Some(&baseline)).unwrap();
        assert_eq!(
            to_value(&candidate.recipe.defs["tag"]).unwrap()["selector"],
            json!({"material":3})
        );

        reorder.push(add);
        let error = run(json!(reorder), Some(&baseline)).unwrap_err();
        assert_eq!(error.kind, SessionErrorKind::InvalidRecipe);
    }
}
