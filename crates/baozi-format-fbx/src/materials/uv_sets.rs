use std::collections::HashMap;

use baozi_core::{Material, Primitive};
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::{invalid, scene::reserve_map, tree::push};

use super::short_name;

#[derive(Default)]
pub(super) struct NamedUvSets<'tree> {
    by_name: HashMap<&'tree str, usize>,
    sets: Vec<NamedUvSet<'tree>>,
}

struct NamedUvSet<'tree> {
    name: &'tree str,
    bindings: Vec<usize>,
    resolution: UvIndex,
    projected_index: Option<u32>,
}

#[derive(Clone, Copy)]
enum UvIndex {
    Unused,
    Found(u32),
    Fallback,
}

impl<'tree> NamedUvSets<'tree> {
    pub(super) fn is_empty(&self) -> bool {
        self.sets.is_empty()
    }

    pub(super) fn add(
        &mut self,
        name: &'tree str,
        binding: usize,
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let index = if let Some(&index) = self.by_name.get(name) {
            index
        } else {
            let index = self.sets.len();
            reserve_map(&mut self.by_name, budget, "FBX material UV set lookup")?;
            push(
                &mut self.sets,
                NamedUvSet {
                    name,
                    bindings: Vec::new(),
                    resolution: UvIndex::Unused,
                    projected_index: None,
                },
                context,
            )?;
            self.by_name.insert(name, index);
            index
        };
        push(&mut self.sets[index].bindings, binding, context)
    }

    pub(super) fn observe(
        &mut self,
        primitive: &Primitive,
        material: i64,
        mesh: usize,
        context: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        for (index, channel) in primitive.texcoords.iter().enumerate() {
            if index.is_multiple_of(1024) {
                context.check_cancelled()?;
            }
            let Some(&set) = channel
                .name
                .as_deref()
                .and_then(|name| self.by_name.get(name))
            else {
                continue;
            };
            let set = &mut self.sets[set];
            if set.projected_index.is_none() && !matches!(set.resolution, UvIndex::Fallback) {
                set.projected_index =
                    Some(u32::try_from(index).map_err(|_| invalid("UV set index exceeds u32"))?);
            }
        }
        for set in &mut self.sets {
            context.check_cancelled()?;
            if matches!(set.resolution, UvIndex::Fallback) {
                continue;
            }
            let message = match (set.resolution, set.projected_index.take()) {
                (_, None) => format!(
                    "FBX material {material} refers to UV set {:?} absent from a primitive in mesh {mesh}",
                    short_name(set.name),
                ),
                (UvIndex::Found(previous), Some(index)) if previous != index => format!(
                    "FBX material {material} uses UV set {:?} at different indices across primitives",
                    short_name(set.name),
                ),
                (_, Some(index)) => {
                    set.resolution = UvIndex::Found(index);
                    continue;
                }
            };
            context.recover("fbx.texture_uv_set", message, None)?;
            set.resolution = UvIndex::Fallback;
        }
        Ok(())
    }

    pub(super) fn apply(
        self,
        material: &mut Material,
        context: &ImportContext<'_>,
    ) -> Result<(), ImportError> {
        for set in self.sets {
            context.check_cancelled()?;
            if let UvIndex::Found(index) = set.resolution {
                for binding in set.bindings {
                    context.check_cancelled()?;
                    material.bindings[binding].uv_set = index;
                }
            }
        }
        Ok(())
    }
}
