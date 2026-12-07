use std::collections::BTreeSet;
use std::ops::{BitOr, BitOrAssign};

use super::{PolyMesh, VertId, canonical_edge};

/// Independent semantic categories carried along a geometric edge.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct EdgeMarks(u8);

impl EdgeMarks {
    /// Splits smooth corner normals.
    pub const HARD: Self = Self(1);
    /// Traces the intersection between Boolean operands.
    pub const BOOLEAN_SEAM: Self = Self(2);
    /// Marks a construction boundary excluded from semantic edge selection.
    pub const CONSTRUCTION: Self = Self(4);
    /// Connects triangles belonging to one logical coplanar polygon.
    pub const TRIANGULATION_DIAGONAL: Self = Self(8);

    /// Returns whether all of the requested categories are present.
    pub const fn contains(self, marks: Self) -> bool {
        self.0 & marks.0 == marks.0
    }

    /// Returns whether there are no categories present.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub(crate) const fn count(self) -> usize {
        self.0.count_ones() as usize
    }
}

impl BitOr for EdgeMarks {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for EdgeMarks {
    fn bitor_assign(&mut self, rhs: Self) {
        *self = *self | rhs;
    }
}

impl PolyMesh {
    #[cfg(feature = "csg")]
    pub(crate) fn clear_triangulation_diagonal(&mut self, [a, b]: [VertId; 2]) {
        self.triangulation_diagonals.remove(&canonical_edge(a, b));
    }

    /// Returns the edges marked as Boolean seams, keyed by sorted vertex IDs.
    pub fn boolean_seam_edges(&self) -> &BTreeSet<[VertId; 2]> {
        &self.boolean_seam_edges
    }

    /// Returns the edges marked as construction boundaries, keyed by sorted vertex IDs.
    pub fn construction_edges(&self) -> &BTreeSet<[VertId; 2]> {
        &self.construction_edges
    }

    /// Returns internal triangulation diagonals, keyed by sorted vertex IDs.
    pub fn triangulation_diagonals(&self) -> &BTreeSet<[VertId; 2]> {
        &self.triangulation_diagonals
    }

    /// Returns the categories carried by an undirected vertex pair.
    pub fn edge_marks(&self, [a, b]: [VertId; 2]) -> EdgeMarks {
        let edge = canonical_edge(a, b);
        let mut marks = EdgeMarks::default();
        for (category, edges) in [
            (EdgeMarks::HARD, &self.hard_edges),
            (EdgeMarks::BOOLEAN_SEAM, &self.boolean_seam_edges),
            (EdgeMarks::CONSTRUCTION, &self.construction_edges),
            (
                EdgeMarks::TRIANGULATION_DIAGONAL,
                &self.triangulation_diagonals,
            ),
        ] {
            if edges.contains(&edge) {
                marks |= category;
            }
        }
        marks
    }

    /// Adds all the given categories to an undirected vertex pair.
    pub fn mark_edge_categories(&mut self, a: VertId, b: VertId, marks: EdgeMarks) {
        let edge = canonical_edge(a, b);
        for (category, edges) in [
            (EdgeMarks::HARD, &mut self.hard_edges),
            (EdgeMarks::BOOLEAN_SEAM, &mut self.boolean_seam_edges),
            (EdgeMarks::CONSTRUCTION, &mut self.construction_edges),
            (
                EdgeMarks::TRIANGULATION_DIAGONAL,
                &mut self.triangulation_diagonals,
            ),
        ] {
            if marks.contains(category) {
                edges.insert(edge);
            }
        }
    }
}
