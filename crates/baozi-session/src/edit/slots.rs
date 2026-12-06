use std::collections::BTreeMap;
use std::fmt::Write;

use baozi_model::Recipe;
use baozi_model::material::{MaterialDef, MaterialSlotId};
use baozi_model::recipe::NodeDef;
use baozi_model::selector::FaceSelector;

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

/// Interns selector bindings until publication, so a removed slot cannot alias a
/// surviving material simply because an edit gave the two the same slot number.
pub(super) struct MaterialSlots {
    palette: Vec<String>,
    bindings: Vec<Binding>,
    ids: BTreeMap<Binding, u32>,
}

impl MaterialSlots {
    pub(super) fn new(recipe: &mut Recipe) -> Result<Self, SessionError> {
        let mut slots = Self {
            palette: Vec::new(),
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
        let has_imported_slots = recipe
            .defs
            .values()
            .any(|def| matches!(def, NodeDef::ExternalSolid { material: None, .. }));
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
                    } if has_imported_slots && *palette_size == final_slots.len() => {
                        (*authored_slot, *authored_slot)
                    }
                    Binding::Unassigned { authored_slot, .. }
                        if !has_imported_slots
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

fn slot_number(index: usize) -> Result<u32, SessionError> {
    u32::try_from(index).map_err(|_| {
        SessionError::new(
            SessionErrorKind::BudgetExceeded,
            "too many material slot bindings",
        )
    })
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
    let (path, selector) = match def {
        NodeDef::PaintMaterial { selector, .. } | NodeDef::TagFaces { selector, .. } => {
            ("/selector", selector)
        }
        NodeDef::Shell {
            open_faces: Some(selector),
            ..
        } => ("/open_faces", selector),
        _ => return Ok(()),
    };
    walk(selector, &mut path.to_owned(), &mut visitor)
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
