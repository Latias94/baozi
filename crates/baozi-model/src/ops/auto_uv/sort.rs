use std::cmp::Ordering;

use crate::budget::{overflow, product};
use crate::csg::CsgControl;
use crate::{ModelError, ModelLedger};

const CHUNK: usize = 256;

pub(crate) fn sort_chunks<T: Copy>(
    values: &mut [T],
    scratch: &mut Vec<T>,
    compare: impl Fn(&T, &T) -> Ordering,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    control.check()?;
    let len = values.len();
    ledger.charge_work(product(len, 1 + len.checked_ilog2().unwrap_or(0) as usize)?)?;
    if len > CHUNK && scratch.capacity() < len {
        ledger.charge_buffer(len - scratch.capacity(), size_of::<T>())?;
        scratch
            .try_reserve_exact(len - scratch.len())
            .map_err(|_| overflow())?;
    }
    sort_chunks_polling(values, scratch, compare, || control.check())
}

pub(crate) fn sort_chunks_polling<T: Copy, E>(
    values: &mut [T],
    scratch: &mut Vec<T>,
    compare: impl Fn(&T, &T) -> Ordering,
    mut poll: impl FnMut() -> Result<(), E>,
) -> Result<(), E> {
    let len = values.len();
    for chunk in values.chunks_mut(CHUNK) {
        poll()?;
        chunk.sort_unstable_by(&compare);
    }
    let mut width = CHUNK;
    while width < len {
        scratch.clear();
        let merged = width.saturating_mul(2);
        for runs in values.chunks(merged) {
            let (left, right) = runs.split_at(width.min(runs.len()));
            let (mut a, mut b) = (0, 0);
            for start in (0..runs.len()).step_by(CHUNK) {
                poll()?;
                for _ in start..(start + CHUNK).min(runs.len()) {
                    if b == right.len() || a < left.len() && compare(&left[a], &right[b]).is_le() {
                        scratch.push(left[a]);
                        a += 1;
                    } else {
                        scratch.push(right[b]);
                        b += 1;
                    }
                }
            }
        }
        for (out, sorted) in values.chunks_mut(CHUNK).zip(scratch.chunks(CHUNK)) {
            poll()?;
            out.copy_from_slice(sorted);
        }
        width = merged;
    }
    poll()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_interrupts_a_merge_inside_the_current_run() {
        use baozi_core::CancellationToken;
        use std::cell::Cell;

        // Already sorted runs isolate the merge, which repeatedly compares 3 and 0.
        let mut values = vec![3; CHUNK];
        values.extend([0; CHUNK]);
        let token = CancellationToken::new();
        let control = CsgControl {
            cancel: Some(&token),
            deadline: None,
        };
        let comparisons = Cell::new(0);
        values.extend([2; CHUNK]);
        let error = sort_chunks(
            &mut values,
            &mut Vec::new(),
            |a, b| {
                if a != b {
                    comparisons.set(comparisons.get() + 1);
                    token.cancel();
                }
                a.cmp(b)
            },
            &mut ModelLedger::new(&Default::default()),
            control,
        )
        .unwrap_err();
        assert_eq!(error.kind, crate::ModelErrorKind::Cancelled);
        assert_eq!(comparisons.get(), CHUNK);
    }
}
