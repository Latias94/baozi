use baozi_import::{DecodeBudget, ImportContext, ImportError, ImportLimits};

use super::{MeshSource, UNMAPPED, checkpoint};
use crate::{invalid, tree::FbxNode};

pub(super) struct Edges {
    by_corner: Vec<u32>,
    pub(super) count: usize,
    pub(super) covers_corners: bool,
}

impl Edges {
    pub(super) fn read(
        node: &FbxNode<'_>,
        source: &MeshSource,
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let count = node.numeric_len();
        ImportLimits::check_count(
            "FBX edges",
            count,
            context.limits().max_indices.min(UNMAPPED as usize),
        )?;
        let corners = node.integers(budget, context)?;
        let mut by_corner = budget.array(source.polygon_vertices.len(), "FBX corner edges")?;
        for corner in 0..source.polygon_vertices.len() {
            checkpoint(corner, context)?;
            by_corner.push(UNMAPPED);
        }
        let mut pairs = budget.array(count, "FBX edge pairs")?;
        for (index, anchor) in corners.into_iter().enumerate() {
            checkpoint(index, context)?;
            let corner = usize::try_from(anchor)
                .ok()
                .filter(|&corner| corner < by_corner.len())
                .ok_or_else(|| {
                    invalid(format_args!(
                        "Edges entry {index} is outside PolygonVertexIndex"
                    ))
                })?;
            if by_corner[corner] != UNMAPPED {
                return Err(invalid(format_args!(
                    "Edges entry {index} repeats polygon corner {corner}"
                )));
            }
            by_corner[corner] = index as u32;
            // An edge's explicit corner points to the next corner of its own polygon.
            let next = if source.polygon_vertices[corner] < 0 || corner + 1 == by_corner.len() {
                let face = source.polygon_ends.partition_point(|&end| end <= corner);
                source.corners(face).start
            } else {
                corner + 1
            };
            pairs.push((edge_key(source, corner, next), index as u32));
        }
        context.check_cancelled()?;
        pairs.sort_unstable();
        context.check_cancelled()?;

        let mut covers_corners = true;
        for face in 0..source.polygon_ends.len() {
            checkpoint(face, context)?;
            let corners = source.corners(face);
            for corner in corners.clone() {
                checkpoint(corner, context)?;
                if by_corner[corner] != UNMAPPED {
                    continue;
                }
                let next = if corner + 1 == corners.end {
                    corners.start
                } else {
                    corner + 1
                };
                let key = edge_key(source, corner, next);
                let first = pairs.partition_point(|&(pair, _)| pair < key);
                if let Some(&(pair, edge)) = pairs.get(first)
                    && pair == key
                    && pairs.get(first + 1).is_none_or(|&(next, _)| next != key)
                {
                    by_corner[corner] = edge;
                } else {
                    // With no unique authored edge, the corner has no resolvable edge row.
                    covers_corners = false;
                }
            }
        }
        Ok(Self {
            by_corner,
            count,
            covers_corners,
        })
    }

    pub(super) fn at(&self, corner: usize) -> Option<usize> {
        self.by_corner
            .get(corner)
            .copied()
            .filter(|&index| index != UNMAPPED)
            .map(|index| index as usize)
    }
}

fn edge_key(source: &MeshSource, a: usize, b: usize) -> u64 {
    let a = source.point(a);
    let b = source.point(b);
    (u64::from(a.min(b)) << 32) | u64::from(a.max(b))
}
