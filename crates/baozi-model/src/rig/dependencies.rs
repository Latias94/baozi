use std::collections::BTreeMap;

use super::{SkinBindDef, WeightStrategy};
use crate::budget::ModelLedger;
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};

#[derive(Clone, Copy)]
pub(crate) struct SkinDependencies<'a> {
    pub(crate) name: Option<&'a str>,
    from: Option<&'a str>,
    transfer: Option<&'a str>,
}

impl SkinBindDef {
    pub(crate) fn dependencies<'a>(&'a self, name: Option<&'a str>) -> SkinDependencies<'a> {
        SkinDependencies {
            name,
            from: self.from_placement.as_deref(),
            transfer: match &self.weights {
                WeightStrategy::Transfer { source, .. } => Some(source),
                _ => None,
            },
        }
    }
}

impl<'a> SkinDependencies<'a> {
    pub(crate) fn edges(self) -> [(&'static str, Option<&'a str>); 2] {
        [
            ("skin.from_placement", self.from),
            ("skin.weights.transfer", self.transfer),
        ]
    }
}

impl<'a> From<(Option<&'a str>, &'a str)> for SkinDependencies<'a> {
    fn from((name, source): (Option<&'a str>, &'a str)) -> Self {
        Self {
            name,
            from: Some(source),
            transfer: None,
        }
    }
}

pub(crate) fn order_skin_bindings<'a>(
    bindings: &[impl Copy + Into<SkinDependencies<'a>>],
    known: impl Fn(&str) -> bool,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Vec<usize>, ModelError> {
    order_placement_skins(bindings, std::iter::empty(), known, ledger, control)
}

/// Orders mesh attachment jobs while placement and child nodes keep authored order.
pub(crate) fn order_placement_skins<'a>(
    bindings: &[impl Copy + Into<SkinDependencies<'a>>],
    aliases: impl Iterator<Item = (&'a str, usize)>,
    known: impl Fn(&str) -> bool,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Vec<usize>, ModelError> {
    let bytes = ledger.usage().memory_bytes;
    let count = bindings.len();
    let mut by_name = BTreeMap::new();
    for (index, &binding) in bindings.iter().enumerate() {
        control.check()?;
        ledger.charge_work(1)?;
        let binding = binding.into();
        for (field, source) in binding.edges() {
            if let Some(source) = source.filter(|source| !known(source)) {
                return Err(ModelError::new(
                    ModelErrorKind::UnknownReference,
                    format!("{field} references unknown placement {source:?}"),
                )
                .at_node(binding.name.unwrap_or("unnamed placement")));
            }
        }
        if let Some(name) = binding.name {
            ledger.charge_buffer(1, size_of::<(&str, usize)>() + 24)?;
            by_name.insert(name, index);
        }
    }
    for (name, index) in aliases {
        control.check()?;
        ledger.charge_work(1)?;
        if let std::collections::btree_map::Entry::Vacant(entry) = by_name.entry(name) {
            ledger.charge_buffer(1, size_of::<(&str, usize)>() + 24)?;
            entry.insert(index);
        }
    }

    #[derive(Clone, Copy, PartialEq)]
    enum State {
        Unseen,
        Active,
        Complete,
    }
    ledger.charge_buffer(
        count,
        size_of::<State>() + size_of::<(usize, usize)>() + size_of::<usize>(),
    )?;
    let mut states = vec![State::Unseen; count];
    let mut stack = Vec::with_capacity(count);
    let mut order = Vec::with_capacity(count);
    for start in 0..count {
        control.check()?;
        ledger.charge_work(1)?;
        if states[start] != State::Unseen {
            continue;
        }
        states[start] = State::Active;
        stack.push((start, 0));
        while let Some((index, edge)) = stack.last_mut() {
            control.check()?;
            ledger.charge_work(1)?;
            let binding = bindings[*index].into();
            let Some((field, source)) = binding.edges().get(*edge).copied() else {
                states[*index] = State::Complete;
                order.push(*index);
                stack.pop();
                continue;
            };
            *edge += 1;
            let Some((source, next)) = source.and_then(|name| Some((name, *by_name.get(name)?)))
            else {
                continue;
            };
            match states[next] {
                State::Complete => {}
                State::Unseen => {
                    states[next] = State::Active;
                    stack.push((next, 0));
                }
                State::Active => {
                    let mut members = stack.iter().skip_while(|(index, _)| *index != next);
                    let first = bindings[next].into().name.unwrap_or(source);
                    let mut cycle = first.to_owned();
                    members.next();
                    for &(member, _) in members {
                        cycle.push_str(" -> ");
                        cycle.push_str(bindings[member].into().name.unwrap_or("unnamed placement"));
                    }
                    cycle.push_str(" -> ");
                    cycle.push_str(first);
                    return Err(ModelError::new(
                        ModelErrorKind::CycleDetected,
                        format!("{field} dependency cycle: {cycle}"),
                    )
                    .at_node(first));
                }
            }
        }
    }
    drop((states, stack, by_name));
    ledger.release_memory(ledger.usage().memory_bytes - bytes - count * size_of::<usize>());
    Ok(order)
}
