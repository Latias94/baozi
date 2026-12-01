use std::collections::HashMap;

use baozi_core::{AttributeDomain, Primitive, TopologyKind, TypedAttribute};
use baozi_import::{CancellationToken, DecodeBudget, ImportContext, ImportError, ImportErrorKind};

use crate::{invalid, layer::push};

use super::subsets::Group;
use super::topology::Topology;
use super::{CHECK_INTERVAL, checkpoint, filled, reserve_map_entry};

const UNMAPPED: u32 = u32::MAX;

pub(super) struct Projector<'a> {
    topology: &'a Topology<'a>,
    remap: Option<Vec<u32>>,
    // Topology already charged the authored points to the vertex quota.
    precounted_points: usize,
    first_group: bool,
}

impl<'a> Projector<'a> {
    pub(super) fn new(
        topology: &'a Topology<'a>,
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
            first_group: true,
        })
    }

    pub(super) fn project(
        &mut self,
        group: &Group<'_>,
        seam_normals: Option<&TypedAttribute<[f32; 3]>>,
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
        let mut normals_by_vertex = Vec::new();
        let mut seams = HashMap::new();
        for (face_row, &face) in group.faces.iter().enumerate() {
            if let Some(sizes) = &mut sizes {
                sizes.push(self.topology.face(face).len() as u32);
            }
            for corner in self.topology.corners(face) {
                checkpoint(indices.len(), context)?;
                let point = self.topology.indices[corner];
                let point_index = if let Some(normals) = seam_normals {
                    let normal = normals.values[match normals.domain {
                        AttributeDomain::Face => face_row,
                        AttributeDomain::Corner => indices.len(),
                        _ => unreachable!("only angular normals require a seam remap"),
                    }];
                    let key = (
                        point,
                        normal.map(|component| {
                            if component == 0.0 {
                                0
                            } else {
                                component.to_bits()
                            }
                        }),
                    );
                    if let Some(&mapped) = seams.get(&key) {
                        mapped
                    } else {
                        let mapped = map_vertex(
                            point,
                            &mut source_points,
                            &mut self.precounted_points,
                            budget,
                        )?;
                        push(&mut normals_by_vertex, normal, budget)?;
                        reserve_map_entry(&mut seams, budget, "OpenUSD normal seam lookup")?;
                        seams.insert(key, mapped);
                        mapped
                    }
                } else if let Some(remap) = &mut self.remap {
                    let mapped = &mut remap[point as usize];
                    if *mapped == UNMAPPED {
                        *mapped = map_vertex(
                            point,
                            &mut source_points,
                            &mut self.precounted_points,
                            budget,
                        )?;
                    }
                    *mapped
                } else {
                    point
                };
                indices.push(point_index);
            }
        }
        if seam_normals.is_none() {
            if let Some(remap) = &mut self.remap {
                for (vertex, &point) in source_points.iter().enumerate() {
                    checkpoint(vertex, context)?;
                    remap[point as usize] = UNMAPPED;
                }
            } else {
                source_points =
                    budget.array(self.topology.points.len(), "OpenUSD source points")?;
                for point in 0..self.topology.points.len() {
                    checkpoint(point, context)?;
                    source_points.push(point as u32);
                }
            }
        }
        if std::mem::take(&mut self.first_group) && (self.remap.is_some() || seam_normals.is_some())
        {
            self.append_unused_points(
                &mut source_points,
                seam_normals.is_some().then_some(&mut normals_by_vertex),
                budget,
                context,
            )?;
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
        if seam_normals.is_some() {
            primitive.normals = Some(TypedAttribute::new(
                AttributeDomain::Vertex,
                normals_by_vertex,
            ));
        }
        Ok((primitive, source_points))
    }

    fn append_unused_points(
        &mut self,
        source_points: &mut Vec<u32>,
        mut normals: Option<&mut Vec<[f32; 3]>>,
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let point_count = self.topology.points.len();
        let bits_per_word = u32::BITS as usize;
        let word_count = point_count.div_ceil(bits_per_word);
        let mut scratch;
        let unused_by_word = if let Some(remap) = &mut self.remap {
            &mut remap[..word_count]
        } else {
            scratch = filled(
                word_count,
                UNMAPPED,
                "OpenUSD unused point mask",
                budget,
                context,
            )?;
            &mut scratch
        };
        for (corner, &point) in self.topology.indices.iter().enumerate() {
            checkpoint(corner, context)?;
            let point = point as usize;
            unused_by_word[point / bits_per_word] &= !(1 << (point % bits_per_word));
        }
        for (word, bits) in unused_by_word.iter_mut().enumerate() {
            let first_point = word * bits_per_word;
            checkpoint(first_point, context)?;
            let mut unused = std::mem::replace(bits, UNMAPPED);
            while unused != 0 {
                let point = first_point + unused.trailing_zeros() as usize;
                if point >= point_count {
                    break;
                }
                map_vertex(
                    point as u32,
                    source_points,
                    &mut self.precounted_points,
                    budget,
                )?;
                if let Some(normals) = normals.as_deref_mut() {
                    push(normals, [0.0; 3], budget)?;
                }
                unused &= unused - 1;
            }
        }
        Ok(())
    }
}

fn map_vertex(
    point: u32,
    source_points: &mut Vec<u32>,
    precounted_points: &mut usize,
    budget: &DecodeBudget,
) -> Result<u32, ImportError> {
    if *precounted_points == 0 {
        budget.count_geometry(1, 0)?;
    } else {
        *precounted_points -= 1;
    }
    let row = u32::try_from(source_points.len())
        .ok()
        .filter(|&row| row != UNMAPPED)
        .ok_or_else(|| invalid("OpenUSD projected vertex IDs exceed u32"))?;
    push(source_points, point, budget)?;
    Ok(row)
}

#[derive(Default)]
pub(super) struct Site {
    pub(super) point: usize,
    pub(super) face: usize,
    pub(super) corner: usize,
}

pub(super) struct Projection<'a> {
    topology: &'a Topology<'a>,
    group: &'a Group<'a>,
    points: &'a [u32],
}

impl<'a> Projection<'a> {
    pub(super) fn new(topology: &'a Topology<'a>, group: &'a Group<'a>, points: &'a [u32]) -> Self {
        Self {
            topology,
            group,
            points,
        }
    }

    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    pub(super) fn max_rows(&self) -> usize {
        self.points.len().max(self.group.corners)
    }

    pub(super) fn allocate<T>(
        &self,
        domain: AttributeDomain,
        budget: &DecodeBudget,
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
        budget.array(len, "OpenUSD projected attributes")
    }

    pub(super) fn sample<T>(
        &self,
        domain: AttributeDomain,
        values: &mut Vec<T>,
        mut sample: impl FnMut(Site) -> T,
        cancellation: &CancellationToken,
    ) -> Result<(), ImportError> {
        match domain {
            AttributeDomain::Vertex => {
                for (index, &point) in self.points.iter().enumerate() {
                    sample_checkpoint(index, cancellation)?;
                    values.push(sample(Site {
                        point: point as usize,
                        ..Site::default()
                    }));
                }
            }
            AttributeDomain::Face => {
                for (index, &face) in self.group.faces.iter().enumerate() {
                    sample_checkpoint(index, cancellation)?;
                    values.push(sample(Site {
                        face,
                        ..Site::default()
                    }));
                }
            }
            AttributeDomain::Corner => {
                for &face in &self.group.faces {
                    for corner in self.topology.corners(face) {
                        sample_checkpoint(values.len(), cancellation)?;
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
        Ok(())
    }

    pub(super) fn allocate_faceted_normals(
        &self,
        budget: &DecodeBudget,
    ) -> Result<Option<TypedAttribute<[f32; 3]>>, ImportError> {
        if self.group.faces.is_empty() {
            return Ok(None);
        }
        let values = budget.array(self.group.faces.len(), "OpenUSD faceted normals")?;
        Ok(Some(TypedAttribute::new(AttributeDomain::Face, values)))
    }

    pub(super) fn faceted_normals(
        &self,
        normals: &mut Vec<[f32; 3]>,
        cancellation: &CancellationToken,
    ) -> Result<(), ImportError> {
        for (row, &face) in self.group.faces.iter().enumerate() {
            sample_checkpoint(row, cancellation)?;
            let origin = self.point(self.topology.face(face).start);
            let mut normal = [0.0; 3];
            let mut previous = [0.0; 3];
            // The cyclic cross sum gives a polygon normal, including for concave faces.
            for (offset, corner) in self.topology.corners(face).enumerate() {
                sample_checkpoint(offset, cancellation)?;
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
        Ok(())
    }

    fn point(&self, corner: usize) -> [f64; 3] {
        self.topology.points[self.topology.indices[corner] as usize].map(f64::from)
    }
}

fn sample_checkpoint(index: usize, cancellation: &CancellationToken) -> Result<(), ImportError> {
    if index.is_multiple_of(CHECK_INTERVAL) && cancellation.is_cancelled() {
        return Err(ImportErrorKind::Cancelled.into());
    }
    Ok(())
}
