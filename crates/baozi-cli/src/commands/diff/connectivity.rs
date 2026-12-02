//! Compare the connectivity and winding of authored and sampled mesh faces.

use std::io;

use baozi::SceneSpace;
use baozi::scene::{FrontFaceWinding, Handedness, Primitive, TopologyKind};
use serde_json::Value;

use super::Diff;

pub(super) fn surface(topology: TopologyKind) -> bool {
    matches!(
        topology,
        TopologyKind::Triangles
            | TopologyKind::TriangleStrip
            | TopologyKind::TriangleFan
            | TopologyKind::Polygons
    )
}

pub(super) fn reversed(space: SceneSpace, reflected: bool) -> bool {
    (space.handedness == Some(Handedness::LeftHanded))
        ^ (space.front_face_winding == Some(FrontFaceWinding::Clockwise))
        ^ reflected
}

#[derive(Clone, Copy)]
enum Face {
    Contiguous { first: usize, len: usize },
    Triangle([usize; 3]),
    Segment([usize; 2]),
}

impl Face {
    fn len(self) -> usize {
        match self {
            Self::Contiguous { len, .. } => len,
            Self::Triangle(_) => 3,
            Self::Segment(_) => 2,
        }
    }

    fn corner(self, index: usize, reverse: bool) -> usize {
        let index = if reverse && index > 0 {
            self.len() - index
        } else {
            index
        };
        match self {
            Self::Contiguous { first, .. } => first + index,
            Self::Triangle(indices) => indices[index],
            Self::Segment(indices) => indices[index],
        }
    }
}

fn faces(primitive: &Primitive) -> impl Iterator<Item = Face> + '_ {
    let mut first_polygon_corner = 0;
    (0..primitive.face_count()).map(move |index| match primitive.topology {
        TopologyKind::Points => Face::Contiguous {
            first: index,
            len: 1,
        },
        TopologyKind::Lines => Face::Contiguous {
            first: index * 2,
            len: 2,
        },
        TopologyKind::LineStrip => Face::Contiguous {
            first: index,
            len: 2,
        },
        TopologyKind::LineLoop => Face::Segment([index, (index + 1) % primitive.corner_count()]),
        TopologyKind::Polygons => {
            let len = primitive
                .polygon_face_sizes
                .as_ref()
                .expect("validated polygons")[index] as usize;
            let first = first_polygon_corner;
            first_polygon_corner += len;
            Face::Contiguous { first, len }
        }
        _ => Face::Triangle(
            primitive
                .triangle_corners(index)
                .expect("validated triangle"),
        ),
    })
}

impl Diff<'_> {
    pub(super) fn compare_face_corners<T: Copy + Into<Value>>(
        &mut self,
        path: &str,
        left: (&Primitive, impl Fn(usize) -> bool, impl Fn(usize) -> T),
        right: (&Primitive, impl Fn(usize) -> bool, impl Fn(usize) -> T),
        close: impl Fn(T, T, f64) -> bool,
    ) -> io::Result<()> {
        let (left, left_reverse, left_value) = left;
        let (right, right_reverse, right_value) = right;
        if left.topology != right.topology {
            return Ok(());
        }
        for (index, (left, right)) in faces(left).zip(faces(right)).enumerate() {
            let left_reverse = left_reverse(index);
            let right_reverse = right_reverse(index);
            self.count(
                format_args!("{path}.connectivity[{index}].count"),
                left.len(),
                right.len(),
            );
            for corner in 0..left.len().min(right.len()) {
                if corner.is_multiple_of(1024) {
                    self.check_cancelled()?;
                }
                let left = left_value(left.corner(corner, left_reverse));
                let right = right_value(right.corner(corner, right_reverse));
                if !close(left, right, self.tolerance) {
                    self.record(
                        format_args!("{path}.connectivity[{index}][{corner}]"),
                        left,
                        right,
                    );
                }
            }
        }
        Ok(())
    }
}
