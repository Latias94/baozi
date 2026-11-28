use baozi_core::{AttributeDomain, Primitive, TopologyKind, TypedAttribute};
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::layer::push;

use super::subsets::Group;
use super::topology::Topology;
use super::{checkpoint, filled};

const UNMAPPED: u32 = u32::MAX;

pub(super) struct Projector<'a> {
    topology: &'a Topology,
    remap: Option<Vec<u32>>,
    // Topology already charged the authored points to the vertex quota.
    precounted_points: usize,
}

impl<'a> Projector<'a> {
    pub(super) fn new(
        topology: &'a Topology,
        split: bool,
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let remap = if split {
            Some(filled(
                topology.points.len(),
                UNMAPPED,
                "OpenUSD point remapping",
                budget,
                context,
            )?)
        } else {
            None
        };
        Ok(Self {
            topology,
            remap,
            precounted_points: topology.points.len(),
        })
    }

    pub(super) fn project(
        &mut self,
        group: &Group<'_>,
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
    ) -> Result<(Primitive, Vec<u32>), ImportError> {
        let mut indices = budget.array(group.corners, "OpenUSD projected indices")?;
        let mut sizes = if group.triangles {
            None
        } else {
            Some(budget.array(group.faces.len(), "OpenUSD polygon counts")?)
        };
        let mut source_points = Vec::new();
        for &face in &group.faces {
            if let Some(sizes) = &mut sizes {
                sizes.push(self.topology.face(face).len() as u32);
            }
            for corner in self.topology.corners(face) {
                checkpoint(indices.len(), context)?;
                let point = self.topology.indices[corner];
                let point_index = if let Some(remap) = &mut self.remap {
                    let mapped = &mut remap[point as usize];
                    if *mapped == UNMAPPED {
                        if self.precounted_points == 0 {
                            budget.count_geometry(1, 0)?;
                        } else {
                            self.precounted_points -= 1;
                        }
                        *mapped = source_points.len() as u32;
                        push(&mut source_points, point, budget)?;
                    }
                    *mapped
                } else {
                    point
                };
                indices.push(point_index);
            }
        }
        if let Some(remap) = &mut self.remap {
            for (vertex, &point) in source_points.iter().enumerate() {
                checkpoint(vertex, context)?;
                remap[point as usize] = UNMAPPED;
            }
        } else {
            source_points = budget.array(self.topology.points.len(), "OpenUSD source points")?;
            for point in 0..self.topology.points.len() {
                checkpoint(point, context)?;
                source_points.push(point as u32);
            }
        }
        let mut positions = budget.array(source_points.len(), "OpenUSD projected positions")?;
        for (vertex, &point) in source_points.iter().enumerate() {
            checkpoint(vertex, context)?;
            positions.push(self.topology.points[point as usize]);
        }

        let kind = if group.triangles {
            TopologyKind::Triangles
        } else {
            TopologyKind::Polygons
        };
        let mut primitive = Primitive::new(kind, positions.into());
        primitive.indices = Some(indices);
        primitive.polygon_face_sizes = sizes;
        Ok((primitive, source_points))
    }
}

#[derive(Default)]
pub(super) struct Site {
    pub(super) point: usize,
    pub(super) face: usize,
    pub(super) corner: usize,
}

pub(super) struct Projection<'a> {
    topology: &'a Topology,
    group: &'a Group<'a>,
    points: &'a [u32],
}

impl<'a> Projection<'a> {
    pub(super) fn new(topology: &'a Topology, group: &'a Group<'a>, points: &'a [u32]) -> Self {
        Self {
            topology,
            group,
            points,
        }
    }

    pub(super) fn sample<T>(
        &self,
        domain: AttributeDomain,
        mut sample: impl FnMut(Site) -> T,
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
    ) -> Result<Vec<T>, ImportError> {
        let len = match domain {
            AttributeDomain::Vertex => self.points.len(),
            AttributeDomain::Face => self.group.faces.len(),
            AttributeDomain::Corner => self.group.corners,
            _ => {
                return Err(ImportError::invalid_data(
                    "unsupported OpenUSD attribute domain",
                ));
            }
        };
        let mut values = budget.array(len, "OpenUSD projected attributes")?;
        match domain {
            AttributeDomain::Vertex => {
                for (index, &point) in self.points.iter().enumerate() {
                    checkpoint(index, context)?;
                    values.push(sample(Site {
                        point: point as usize,
                        ..Site::default()
                    }));
                }
            }
            AttributeDomain::Face => {
                for (index, &face) in self.group.faces.iter().enumerate() {
                    checkpoint(index, context)?;
                    values.push(sample(Site {
                        face,
                        ..Site::default()
                    }));
                }
            }
            AttributeDomain::Corner => {
                for &face in &self.group.faces {
                    for corner in self.topology.corners(face) {
                        checkpoint(values.len(), context)?;
                        let point = self.topology.indices[corner] as usize;
                        values.push(sample(Site {
                            point,
                            face,
                            corner,
                        }));
                    }
                }
            }
            _ => {
                return Err(ImportError::invalid_data(
                    "unsupported OpenUSD attribute domain",
                ));
            }
        }
        Ok(values)
    }

    pub(super) fn faceted_normals(
        &self,
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
    ) -> Result<Option<TypedAttribute<[f32; 3]>>, ImportError> {
        if self.group.faces.is_empty() {
            return Ok(None);
        }
        let mut normals = budget.array(self.group.faces.len(), "OpenUSD faceted normals")?;
        for (row, &face) in self.group.faces.iter().enumerate() {
            checkpoint(row, context)?;
            let origin = self.point(self.topology.face(face).start);
            let mut normal = [0.0; 3];
            let mut previous = [0.0; 3];
            // The cyclic cross sum gives a polygon normal, including for concave faces.
            for (offset, corner) in self.topology.corners(face).enumerate() {
                checkpoint(offset, context)?;
                let [x, y, z] = self.point(corner);
                let current = [x - origin[0], y - origin[1], z - origin[2]];
                normal[0] += previous[1] * current[2] - previous[2] * current[1];
                normal[1] += previous[2] * current[0] - previous[0] * current[2];
                normal[2] += previous[0] * current[1] - previous[1] * current[0];
                previous = current;
            }
            let length = normal.iter().map(|value| value * value).sum::<f64>().sqrt();
            normals.push(if length > 0.0 {
                normal.map(|value| (value / length) as f32)
            } else {
                [0.0; 3]
            });
        }
        Ok(Some(TypedAttribute::new(AttributeDomain::Face, normals)))
    }

    fn point(&self, corner: usize) -> [f64; 3] {
        self.topology.points[self.topology.indices[corner] as usize].map(f64::from)
    }
}
