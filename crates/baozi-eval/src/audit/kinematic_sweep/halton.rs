use baozi_core::CancellationToken;

use crate::{EvalError, checkpoint};

use super::JointGrid;

pub(super) const BYTES_PER_AXIS: usize = size_of::<(&str, f64)>() + size_of::<usize>();

pub(super) fn sample<'a>(
    grids: &[JointGrid<'a>],
    total: usize,
    mut visit: impl FnMut(&[(&'a str, f64)]) -> Result<bool, EvalError>,
    cancellation: Option<&CancellationToken>,
) -> Result<(), EvalError> {
    let mut values = Vec::new();
    values.try_reserve_exact(grids.len())?;
    for (index, grid) in grids.iter().enumerate() {
        checkpoint(cancellation, index)?;
        values.push((grid.name, 0.0_f64.clamp(grid.lower, grid.upper)));
    }
    // The neutral combination is either the already audited rest or an endpoint below.
    for (axis, grid) in grids.iter().enumerate() {
        let rest = values[axis].1;
        for fraction in [0.0, 0.5, 1.0] {
            values[axis].1 = grid.at_fraction(fraction);
            if !visit(&values)? {
                return Ok(());
            }
        }
        values[axis].1 = rest;
    }
    let remaining = total - grids.len() * 3;
    if remaining == 0 {
        return Ok(());
    }
    let mut primes = Vec::new();
    primes.try_reserve_exact(grids.len())?;
    for candidate in 2_usize.. {
        checkpoint(cancellation, candidate)?;
        if primes
            .iter()
            .take_while(|&&p| p <= candidate / p)
            .all(|&p| !candidate.is_multiple_of(p))
        {
            primes.push(candidate);
            if primes.len() == grids.len() {
                break;
            }
        }
    }
    for index in 1..=remaining {
        for ((value, grid), &base) in values.iter_mut().zip(grids).zip(&primes) {
            value.1 = grid.at_fraction(radical_inverse(index, base));
        }
        if !visit(&values)? {
            break;
        }
    }
    Ok(())
}

fn radical_inverse(mut index: usize, base: usize) -> f64 {
    let reciprocal = (base as f64).recip();
    let mut weight = reciprocal;
    let mut fraction = 0.0;
    while index != 0 {
        fraction += (index % base) as f64 * weight;
        index /= base;
        weight *= reciprocal;
    }
    fraction
}
