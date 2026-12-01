use baozi_import::ImportError;

use crate::{
    invalid,
    layer::{Value, field, push},
};

use super::{Composer, Site};

impl Composer<'_, '_, '_, '_> {
    pub(super) fn expand_variants(
        &mut self,
        sites: &[Site],
        selections: &[Site],
        destination: &str,
        result: &mut Vec<Site>,
    ) -> Result<(), ImportError> {
        let variant_stack = self.inherit_selections(selections, sites)?;
        let sets = self.list(&variant_stack, &["variantSets"], |slot| {
            self.item(slot).text()
        })?;
        for set in sets {
            self.context.check_cancelled()?;
            let name = self
                .item(set)
                .text()
                .ok_or_else(|| invalid("variant set name must be text"))?;
            let Some(selection) = self.selection(selections, result, name)? else {
                continue;
            };
            let mut branches = Vec::new();
            for &owner in sites {
                self.context.check_cancelled()?;
                for branch in &self.catalog.trees[owner.tree].variants[owner.row] {
                    self.context.check_cancelled()?;
                    if branch.set == name && branch.selection == selection {
                        self.check_depth(owner.depth + 1)?;
                        push(
                            &mut branches,
                            Site {
                                tree: branch.tree,
                                row: 0,
                                depth: owner.depth + 1,
                                ..owner
                            },
                            self.budget,
                        )?;
                    }
                }
            }
            if !branches.is_empty() {
                let inherited = self.inherit_selections(selections, result)?;
                for opinion in self.expand(&branches, &inherited, destination)? {
                    push(result, opinion, self.budget)?;
                }
            }
        }
        Ok(())
    }

    fn selection<'a>(
        &'a self,
        outer: &[Site],
        current: &[Site],
        set: &str,
    ) -> Result<Option<&'a str>, ImportError> {
        for &site in outer.iter().chain(current) {
            self.context.check_cancelled()?;
            if let Some(value) = field(&self.prim(site).fields, "variants") {
                let Value::Dictionary(items) = value else {
                    return Err(invalid("variant selections must be a dictionary"));
                };
                for (key, value) in items {
                    self.context.check_cancelled()?;
                    if key.text() == Some(set) {
                        let choice = value
                            .text()
                            .ok_or_else(|| invalid("variant selection must be text"))?;
                        return Ok((!choice.is_empty()).then_some(choice));
                    }
                }
            }
        }
        Ok(None)
    }
}
