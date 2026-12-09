use std::collections::BTreeMap;

use crate::budget::ModelLedger;
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};

/// Orders only the skin bindings. Placements and their children keep authored order.
pub(crate) fn order_skin_bindings(
    bindings: &[(Option<&str>, &str)],
    known: impl Fn(&str) -> bool,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Vec<usize>, ModelError> {
    let count = bindings.len();
    ledger.charge_buffer(
        count,
        size_of::<(&str, usize)>() + 24 + 2 * size_of::<usize>() + 1,
    )?;
    let mut by_name = BTreeMap::new();
    for (index, &(name, source)) in bindings.iter().enumerate() {
        control.check()?;
        ledger.charge_work(1)?;
        if !known(source) {
            return Err(ModelError::new(
                ModelErrorKind::UnknownReference,
                format!("skin.from_placement references unknown placement {source:?}"),
            )
            .at_node(name.unwrap_or("unnamed placement")));
        }
        if let Some(name) = name {
            by_name.insert(name, index);
        }
    }

    let mut seen = vec![false; count];
    let mut chain = Vec::new();
    let mut order = Vec::with_capacity(count);
    for start in 0..count {
        let mut current = Some(start);
        while let Some(index) = current {
            control.check()?;
            ledger.charge_work(1)?;
            let (name, source) = bindings[index];
            if std::mem::replace(&mut seen[index], true) {
                if let Some(cycle) = chain.iter().position(|&pending| pending == index) {
                    let names = chain[cycle..]
                        .iter()
                        .copied()
                        .chain(std::iter::once(index))
                        .map(|index: usize| bindings[index].0.expect("named cycle member"))
                        .collect::<Vec<_>>()
                        .join(" -> ");
                    return Err(ModelError::new(
                        ModelErrorKind::CycleDetected,
                        format!("skin.from_placement dependency cycle: {names}"),
                    )
                    .at_node(name.expect("named cycle member")));
                }
                break;
            }
            chain.push(index);
            current = by_name.get(source).copied();
        }
        order.extend(chain.drain(..).rev());
    }
    Ok(order)
}
