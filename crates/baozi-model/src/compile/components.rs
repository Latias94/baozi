use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use crate::budget::ModelLedger;
use crate::csg::CsgControl;
use crate::error::ModelError;

pub(super) fn labels<Key: Ord, Vertices: IntoIterator<Item = Key>>(
    faces: usize,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
    vertices: impl Fn(usize) -> Vertices,
) -> Result<Vec<usize>, ModelError> {
    ledger.charge_buffer(faces, 2 * size_of::<usize>())?;
    let mut first_face = BTreeMap::new();
    let mut parents: Vec<_> = (0..faces).collect();
    let mut sizes = vec![1usize; faces];
    for face in 0..faces {
        for key in vertices(face) {
            control.check()?;
            ledger.charge_work(1 + first_face.len().checked_ilog2().unwrap_or(0) as usize)?;
            match first_face.entry(key) {
                Entry::Vacant(entry) => {
                    ledger.charge_memory(size_of::<(Key, usize)>() + 32)?;
                    entry.insert(face);
                }
                Entry::Occupied(entry) => {
                    let mut a = root(&mut parents, face);
                    let mut b = root(&mut parents, *entry.get());
                    if a != b {
                        if sizes[a] < sizes[b] {
                            std::mem::swap(&mut a, &mut b);
                        }
                        parents[b] = a;
                        sizes[a] += sizes[b];
                    }
                }
            }
        }
    }
    ledger.charge_work(faces)?;
    for face in 0..faces {
        control.check()?;
        parents[face] = root(&mut parents, face);
    }
    Ok(parents)
}

fn root(parents: &mut [usize], mut face: usize) -> usize {
    while parents[face] != face {
        parents[face] = parents[parents[face]];
        face = parents[face];
    }
    face
}
