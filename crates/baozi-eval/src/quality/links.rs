use std::collections::HashMap;

use baozi_core::CancellationToken;

use crate::{EvalError, check_cancelled, checkpoint};

const MISSING: usize = usize::MAX;

pub(super) fn non_manifold_vertices(
    links: &mut [[usize; 3]],
    cancellation: Option<&CancellationToken>,
) -> Result<usize, EvalError> {
    links.sort_unstable_by_key(|link| link[0]);
    check_cancelled(cancellation)?;
    let mut neighbors = HashMap::new();
    let mut count = 0;
    for (index, faces) in links
        .chunk_by(|left, right| left[0] == right[0])
        .enumerate()
    {
        checkpoint(cancellation, index)?;
        neighbors.clear();
        if !connected(faces, &mut neighbors, cancellation)? {
            count += 1;
        }
    }
    Ok(count)
}

fn connected(
    faces: &[[usize; 3]],
    neighbors: &mut HashMap<usize, [usize; 2]>,
    cancellation: Option<&CancellationToken>,
) -> Result<bool, EvalError> {
    for (index, &[_, left, right]) in faces.iter().enumerate() {
        checkpoint(cancellation, index)?;
        if !connect(neighbors, left, right)? || !connect(neighbors, right, left)? {
            return Ok(false);
        }
    }
    let mut ends = neighbors
        .iter()
        .filter(|(_, pair)| pair[1] == MISSING)
        .map(|(&key, _)| key);
    let start = match (ends.next(), ends.next(), ends.next()) {
        (None, None, None) => faces[0][1],
        (Some(first), Some(_), None) => first,
        _ => return Ok(false),
    };
    let mut current = start;
    let mut previous = MISSING;
    for steps in 0..=faces.len() {
        checkpoint(cancellation, steps)?;
        let [first, second] = neighbors[&current];
        let next = if first == previous { second } else { first };
        if next == MISSING {
            return Ok(steps == faces.len());
        }
        if next == start {
            return Ok(steps + 1 == faces.len());
        }
        (previous, current) = (current, next);
    }
    Ok(false)
}

fn connect(
    neighbors: &mut HashMap<usize, [usize; 2]>,
    from: usize,
    to: usize,
) -> Result<bool, EvalError> {
    if let Some(entry) = neighbors.get_mut(&from) {
        if entry[1] != MISSING {
            return Ok(false);
        }
        entry[1] = to;
    } else {
        neighbors.try_reserve(1)?;
        neighbors.insert(from, [to, MISSING]);
    }
    Ok(true)
}
