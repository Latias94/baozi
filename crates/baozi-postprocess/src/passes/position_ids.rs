use std::{collections::HashMap, hash::Hash};

use baozi_core::Primitive;

use super::{
    float_scale::canonical_f64_bits,
    topology::{checked_vertex, checkpoint},
    vertex_map::{filled, reserved},
};
use crate::{PassContext, PostProcessError};

pub(super) trait RowIndex: Copy + Default + Hash + Ord + TryFrom<usize> {
    const NONE: Self;

    fn index(self) -> usize;

    // A CSR exclusive end can equal Self::NONE.
    fn from_row(row: usize) -> Result<Self, PostProcessError> {
        Self::try_from(row).map_err(|_| PostProcessError::invalid("mesh row index overflow"))
    }

    fn from_id(row: usize) -> Result<Self, PostProcessError> {
        match Self::try_from(row) {
            Ok(id) if id != Self::NONE => Ok(id),
            _ => Err(PostProcessError::invalid("mesh row index overflow")),
        }
    }
}

impl RowIndex for u32 {
    const NONE: Self = Self::MAX;

    fn index(self) -> usize {
        self as usize
    }
}

impl RowIndex for usize {
    const NONE: Self = Self::MAX;

    fn index(self) -> usize {
        self
    }
}

pub(super) enum PositionIds<Id> {
    Vertex(Vec<Id>),
    Corner(Vec<Id>),
}

impl<Id: RowIndex> PositionIds<Id> {
    pub(super) fn unassigned(primitive: &Primitive) -> Result<Self, PostProcessError> {
        let (positions, corners) = (primitive.positions.len(), primitive.corner_count());
        if positions <= corners {
            Ok(Self::Vertex(filled(positions, Id::NONE)?))
        } else {
            Ok(Self::Corner(filled(corners, Id::NONE)?))
        }
    }

    pub(super) fn at(&self, corner: usize, vertex: usize) -> Id {
        match self {
            Self::Vertex(rows) => rows[vertex],
            Self::Corner(rows) => rows[corner],
        }
    }

    pub(super) fn assign(
        &mut self,
        corner: usize,
        vertex: usize,
        position: [f64; 3],
        interner: &mut PositionInterner<Id>,
    ) -> Result<(), PostProcessError> {
        let row = match self {
            Self::Vertex(rows) => &mut rows[vertex],
            Self::Corner(rows) => &mut rows[corner],
        };
        if *row == Id::NONE {
            *row = interner.intern(position)?;
        }
        Ok(())
    }
}

pub(super) struct PositionInterner<Id> {
    ids: HashMap<[u64; 3], Id>,
}

impl<Id: RowIndex> PositionInterner<Id> {
    pub(super) fn new() -> Self {
        Self {
            ids: HashMap::new(),
        }
    }

    pub(super) fn len(&self) -> usize {
        self.ids.len()
    }

    pub(super) fn index(
        &mut self,
        primitive: &Primitive,
        ctx: &PassContext<'_>,
    ) -> Result<PositionIds<Id>, PostProcessError> {
        let positions = &primitive.positions;
        let corner_count = primitive.corner_count();
        // A sparsely indexed primitive can have many more positions than used corners.
        if positions.len() > corner_count {
            let mut rows = reserved(corner_count)?;
            for corner in 0..corner_count {
                checkpoint(Some(ctx), corner)?;
                let vertex = checked_vertex(primitive, corner)?;
                rows.push(self.intern(positions.get_f64(vertex))?);
            }
            return Ok(PositionIds::Corner(rows));
        }
        let mut rows = reserved(positions.len())?;
        for vertex in 0..positions.len() {
            checkpoint(Some(ctx), vertex)?;
            rows.push(self.intern(positions.get_f64(vertex))?);
        }
        Ok(PositionIds::Vertex(rows))
    }

    pub(super) fn intern(&mut self, position: [f64; 3]) -> Result<Id, PostProcessError> {
        let key = position.map(canonical_f64_bits);
        if let Some(&id) = self.ids.get(&key) {
            return Ok(id);
        }
        let id = Id::from_id(self.ids.len())?;
        self.ids.try_reserve(1)?;
        self.ids.insert(key, id);
        Ok(id)
    }
}
