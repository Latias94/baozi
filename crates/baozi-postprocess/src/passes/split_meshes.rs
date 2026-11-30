use std::ops::Range;

use baozi_core::{Primitive, Scene, TopologyKind};

use super::{
    topology::{checkpoint, lower_strips_with_context},
    vertex_map::{Rows, VertexMap, VertexOrder, face_sizes, is_strip, reserved},
};
use crate::{PassContext, PostProcessError, PostProcessPass};

/// Partitions primitives into face-aligned chunks within the same logical mesh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct SplitLargeMeshes {
    /// Positive maximum number of vertices per chunk.
    pub max_vertices: usize,
    /// Positive maximum number of triangles per chunk for triangle topologies.
    pub max_triangles: usize,
}

impl Default for SplitLargeMeshes {
    fn default() -> Self {
        Self {
            max_vertices: 65_535,
            max_triangles: usize::MAX,
        }
    }
}

impl PostProcessPass for SplitLargeMeshes {
    fn name(&self) -> &'static str {
        "split_large_meshes"
    }

    fn validate(&self, _: &Scene) -> Result<(), PostProcessError> {
        if self.max_vertices == 0 || self.max_triangles == 0 {
            return Err(PostProcessError::invalid(
                "mesh split limits must be positive",
            ));
        }
        Ok(())
    }

    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        context.check_cancelled()?;
        self.validate(scene)?;
        for mesh in &mut scene.meshes {
            let mut replacements = reserved(mesh.primitives.len())?;
            let mut count = mesh.primitives.len();
            for primitive in &mesh.primitives {
                context.check_cancelled()?;
                let replacement = self.split(primitive, context)?;
                if let Some(chunks) = &replacement {
                    count = count.checked_add(chunks.len() - 1).ok_or_else(|| {
                        PostProcessError::invalid("mesh split output count overflow")
                    })?;
                }
                replacements.push(replacement);
            }
            if replacements.iter().any(Option::is_some) {
                let mut output = reserved(count)?;
                for (primitive, replacement) in std::mem::take(&mut mesh.primitives)
                    .into_iter()
                    .zip(replacements)
                {
                    if let Some(chunks) = replacement {
                        output.extend(chunks);
                    } else {
                        output.push(primitive);
                    }
                }
                mesh.primitives = output;
            }
        }
        Ok(())
    }
}

impl SplitLargeMeshes {
    /// Sets the `max_vertices` setting.
    #[must_use]
    pub const fn with_max_vertices(mut self, value: usize) -> Self {
        self.max_vertices = value;
        self
    }

    /// Sets the `max_triangles` setting.
    #[must_use]
    pub const fn with_max_triangles(mut self, value: usize) -> Self {
        self.max_triangles = value;
        self
    }

    fn split(
        &self,
        primitive: &Primitive,
        context: &PassContext<'_>,
    ) -> Result<Option<Vec<Primitive>>, PostProcessError> {
        let max_faces = match primitive.topology {
            TopologyKind::Triangles | TopologyKind::TriangleStrip | TopologyKind::TriangleFan => {
                self.max_triangles
            }
            _ => usize::MAX,
        };
        let faces = primitive.face_count();
        let corners = primitive.corner_count();
        if primitive.indices.is_none() && corners <= self.max_vertices && faces <= max_faces {
            return Ok(None);
        }
        if is_strip(primitive.topology) {
            // A strip can be compacted without lowering if all of its faces fit in one chunk.
            if faces <= max_faces {
                let mut chunk = Chunk::new(primitive)?;
                if chunk.append(primitive, 0..corners, self.max_vertices, context)? {
                    if chunk.order.vertices().len() == primitive.positions.len() {
                        return Ok(None);
                    }
                    return Ok(Some(vec![
                        chunk.finish(primitive, faces, corners, context)?,
                    ]));
                }
            }
            let mut lowered = primitive.clone();
            lower_strips_with_context(&mut lowered, Some(context))?;
            return Ok(Some(
                self.split_list(&lowered, max_faces, context)?
                    .unwrap_or_else(|| vec![lowered]),
            ));
        }
        self.split_list(primitive, max_faces, context)
    }

    fn split_list(
        &self,
        primitive: &Primitive,
        max_faces: usize,
        context: &PassContext<'_>,
    ) -> Result<Option<Vec<Primitive>>, PostProcessError> {
        let sizes = face_sizes(primitive, context)?;
        let face_count = sizes.len();
        let mut output = Vec::new();
        let mut chunk = Chunk::new(primitive)?;
        let mut corner = 0;
        for (face, width) in sizes.enumerate() {
            let end = corner + width;
            let vertex_count = chunk.order.vertices().len();
            let index_count = chunk.indices.len();
            if face - chunk.first_face >= max_faces
                || !chunk.append(primitive, corner..end, self.max_vertices, context)?
            {
                if face == chunk.first_face {
                    return Err(oversized_face(face, self.max_vertices));
                }
                chunk.order.truncate(vertex_count);
                chunk.indices.truncate(index_count);
                output.try_reserve(1)?;
                output.push(chunk.finish(primitive, face, corner, context)?);
                if !chunk.append(primitive, corner..end, self.max_vertices, context)? {
                    return Err(oversized_face(face, self.max_vertices));
                }
            }
            corner = end;
        }
        if output.is_empty() && chunk.order.vertices().len() == primitive.positions.len() {
            return Ok(None);
        }
        output.try_reserve(1)?;
        output.push(chunk.finish(primitive, face_count, corner, context)?);
        Ok(Some(output))
    }
}

fn oversized_face(face: usize, limit: usize) -> PostProcessError {
    PostProcessError::invalid(format!(
        "face {face} requires more than {limit} distinct vertices"
    ))
}

struct Chunk {
    order: VertexOrder,
    indices: Vec<u32>,
    first_face: usize,
    first_corner: usize,
}

impl Chunk {
    fn new(primitive: &Primitive) -> Result<Self, PostProcessError> {
        Ok(Self {
            order: VertexOrder::new(primitive.positions.len())?,
            indices: Vec::new(),
            first_face: 0,
            first_corner: 0,
        })
    }

    fn append(
        &mut self,
        primitive: &Primitive,
        corners: Range<usize>,
        limit: usize,
        context: &PassContext<'_>,
    ) -> Result<bool, PostProcessError> {
        for corner in corners {
            checkpoint(Some(context), corner)?;
            let index = self.order.index(primitive.vertex_index(corner))?;
            if self.order.vertices().len() > limit {
                return Ok(false);
            }
            if primitive.indices.is_some() {
                self.indices.try_reserve(1)?;
                self.indices.push(index);
            }
        }
        Ok(true)
    }

    fn finish(
        &mut self,
        source: &Primitive,
        face: usize,
        corner: usize,
        context: &PassContext<'_>,
    ) -> Result<Primitive, PostProcessError> {
        let indices = source
            .indices
            .as_ref()
            .map(|_| std::mem::take(&mut self.indices));
        let mut chunk = VertexMap::Separate {
            vertices: self.order.vertices(),
            corners: Rows::range(self.first_corner..corner),
        }
        .remap_with_context(
            source,
            Rows::range(self.first_face..face),
            indices,
            Some(context),
        )?;
        chunk.bounds = None;
        self.order.truncate(0);
        self.first_face = face;
        self.first_corner = corner;
        Ok(chunk)
    }
}
