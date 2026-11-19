/// A payload-free primitive topology category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TopologyKind {
    Points,
    LineList,
    LineStrip,
    LineLoop,
    TriangleList,
    TriangleStrip,
    TriangleFan,
    Polygons,
}

/// The topology kinds present in one immutable Scene's geometry, including empty primitives.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct PrimitiveTopologies(u8);

impl PrimitiveTopologies {
    /// Whether the Scene contains no primitive rows.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether at least one primitive has this topology.
    pub const fn contains(self, topology: TopologyKind) -> bool {
        self.0 & (1 << topology as u8) != 0
    }

    /// Whether the Scene contains triangle lists, strips, fans or polygons.
    pub const fn has_surfaces(self) -> bool {
        self.contains(TopologyKind::TriangleList)
            || self.contains(TopologyKind::TriangleStrip)
            || self.contains(TopologyKind::TriangleFan)
            || self.contains(TopologyKind::Polygons)
    }

    pub(crate) fn insert(&mut self, topology: TopologyKind) {
        self.0 |= 1 << topology as u8;
    }

    pub(crate) fn remove(&mut self, topology: TopologyKind) {
        self.0 &= !(1 << topology as u8);
    }
}
