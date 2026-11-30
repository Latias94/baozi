use std::{collections::HashMap, mem::size_of};

use baozi_import::util::alloc::try_reserve_map;
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::{layer::push, mesh};

use super::Index;

type Binding<'a> = (usize, mesh::MaterialBinding<'a>);

#[derive(Default)]
pub(super) struct MaterialAncestors<'a> {
    effective: HashMap<usize, Option<Binding<'a>>>,
    pending: Vec<usize>,
}

impl<'a> MaterialAncestors<'a> {
    pub(super) fn resolve(
        &mut self,
        index: &Index<'a, '_>,
        row: usize,
        budget: &DecodeBudget,
        context: &mut ImportContext<'_>,
    ) -> Result<Option<Binding<'a>>, ImportError> {
        let mut inherited = None;
        for ancestor in std::iter::successors(index.parent(row), |&row| index.parent(row)) {
            context.check_cancelled()?;
            if let Some(cached) = self.effective.get(&ancestor) {
                inherited = *cached;
                break;
            }
            push(&mut self.pending, ancestor, budget)?;
        }
        while let Some(ancestor) = self.pending.pop() {
            context.check_cancelled()?;
            let authored = mesh::material_binding(index.nth(ancestor), context)?;
            if !inherited.is_some_and(|(_, binding)| binding.stronger)
                && let Some(binding) = authored
            {
                inherited = Some((ancestor, binding));
            }
            if self.effective.len() == self.effective.capacity() {
                let growth = self.effective.capacity().max(4).saturating_mul(2);
                budget.charge_arrays(&[(growth, size_of::<(usize, Option<Binding<'_>>)>() + 1)])?;
                try_reserve_map(
                    &mut self.effective,
                    1,
                    "OpenUSD inherited material bindings",
                )?;
            }
            self.effective.insert(ancestor, inherited);
        }
        Ok(inherited)
    }
}
