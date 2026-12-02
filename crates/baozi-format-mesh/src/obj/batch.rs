use std::{collections::HashMap, num::NonZeroU32};

use baozi_core::{
    AttributeDomain, ColorChannel, ColorInterpretation, CustomAttribute, CustomAttributeData,
    MaterialId, MetadataValue, Positions, Primitive, TexcoordChannel, TexcoordValues, TopologyKind,
    TypedAttribute,
};
use baozi_import::util::alloc::try_reserve;
use baozi_import::{ByteReservation, DecodeBudget, ImportContext, ImportError, ImportErrorKind};

use super::{GEOMETRY_CHUNK, STAGING_BYTES, check_table, copy_string};

#[derive(Clone, Copy)]
pub(super) struct SourceVertex {
    pub(super) position: [f32; 3],
    pub(super) color: Option<NonZeroU32>,
}

#[derive(Clone, Copy)]
pub(super) struct VertexColor {
    pub(super) rgba: [f32; 4],
    pub(super) components: u32,
}

#[derive(Clone, Copy)]
pub(super) struct SourceUv {
    pub(super) value: [f32; 3],
    pub(super) width: u8,
}

#[derive(Default)]
pub(super) struct Geometry {
    pub(super) vertices: Vec<SourceVertex>,
    pub(super) colors: Vec<VertexColor>,
    pub(super) texcoords: Vec<SourceUv>,
    pub(super) normals: Vec<[f32; 3]>,
}

#[derive(Clone, Copy)]
pub(super) struct Corner {
    pub(super) vertex: u32,
    pub(super) texcoord: Option<NonZeroU32>,
    pub(super) normal: Option<NonZeroU32>,
}

pub(super) fn row(index: NonZeroU32) -> usize {
    index.get() as usize - 1
}

#[derive(Default)]
pub(super) struct Group {
    pub(super) name: String,
    pub(super) revision: usize,
}

struct GroupRun {
    name: String,
    revision: usize,
    start: usize,
    count: usize,
}

pub(super) struct Element<'a> {
    pub(super) corners: &'a [Corner],
    pub(super) index_count: usize,
    pub(super) group: &'a Group,
    pub(super) smoothing: Option<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct BatchKey {
    pub(super) topology: TopologyKind,
    pub(super) material: Option<MaterialId>,
    pub(super) uv_width: u8,
    pub(super) normals: bool,
}

pub(super) struct Batch {
    pub(super) key: BatchKey,
    remap: HashMap<u32, u32>,
    remap_bytes: ByteReservation,
    positions: Vec<[f32; 3]>,
    colors: Option<(Vec<[f32; 4]>, Vec<u32>)>,
    indices: Vec<u32>,
    texcoords: Option<TexcoordValues>,
    normals: Option<Vec<[f32; 3]>>,
    face_sizes: Vec<u32>,
    smoothing: Option<Vec<u32>>,
    face_count: usize,
    groups: Vec<GroupRun>,
}

impl Batch {
    pub(super) fn new(key: BatchKey, ctx: &ImportContext<'_>) -> Result<Self, ImportError> {
        Ok(Self {
            key,
            remap: HashMap::new(),
            remap_bytes: ctx.budget().reserve(STAGING_BYTES, 0)?,
            positions: Vec::new(),
            colors: None,
            indices: Vec::new(),
            texcoords: match key.uv_width {
                0 => None,
                3 => Some(TexcoordValues::Vec3(Vec::new())),
                _ => Some(TexcoordValues::Vec2(Vec::new())),
            },
            normals: key.normals.then(Vec::new),
            face_sizes: Vec::new(),
            smoothing: None,
            face_count: 0,
            groups: Vec::new(),
        })
    }

    pub(super) fn add_element(
        &mut self,
        element: Element<'_>,
        geometry: &Geometry,
        output_vertices: &mut usize,
        ctx: &ImportContext<'_>,
        decoded: &DecodeBudget,
    ) -> Result<(), ImportError> {
        let count = element.corners.len();
        let topology = self.key.topology;
        let faces = match topology {
            TopologyKind::Points => count,
            TopologyKind::Lines => count - 1,
            TopologyKind::Triangles | TopologyKind::Polygons => 1,
            _ => {
                return Err(ImportError::invalid_data(
                    "unsupported OBJ element topology",
                ));
            }
        };
        self.record_group(element.group, faces, ctx)?;
        let smoothing_count = match (&self.smoothing, element.smoothing) {
            (None, None) => 0,
            (None, Some(_)) => self.face_count + 1,
            (Some(_), _) => 1,
        };
        let additional = element.index_count;
        decoded.charge_arrays(&[
            (additional, size_of::<u32>()),
            (
                additional,
                usize::from(self.key.uv_width) * size_of::<f32>(),
            ),
            (
                additional,
                usize::from(self.key.normals) * size_of::<[f32; 3]>(),
            ),
            (
                usize::from(topology == TopologyKind::Polygons),
                size_of::<u32>(),
            ),
            (smoothing_count, size_of::<u32>()),
        ])?;
        if topology == TopologyKind::Polygons {
            try_reserve(&mut self.face_sizes, 1, "OBJ polygon face sizes")?;
            self.face_sizes.push(count as u32);
        }
        if let (None, Some(_)) = (&self.smoothing, element.smoothing) {
            let mut groups = Vec::new();
            extend_defaults(&mut groups, self.face_count, 0, "OBJ smoothing groups", ctx)?;
            self.smoothing = Some(groups);
        }
        if let Some(groups) = &mut self.smoothing {
            try_reserve(groups, 1, "OBJ smoothing groups")?;
            groups.push(element.smoothing.unwrap_or(0));
        }
        self.face_count += faces;

        try_reserve(&mut self.indices, additional, "OBJ indices")?;
        if let Some(normals) = &mut self.normals {
            try_reserve(normals, additional, "OBJ corner normals")?;
        }
        match &mut self.texcoords {
            Some(TexcoordValues::Vec2(values)) => {
                try_reserve(values, additional, "OBJ corner UVs")?
            }
            Some(TexcoordValues::Vec3(values)) => {
                try_reserve(values, additional, "OBJ corner UVs")?
            }
            Some(_) => {
                return Err(ImportError::invalid_data(
                    "unsupported OBJ texture coordinate storage",
                ));
            }
            None => {}
        }
        for (index, &corner) in element.corners.iter().enumerate() {
            if index != 0 && index.is_multiple_of(GEOMETRY_CHUNK) {
                ctx.check_cancelled()?;
            }
            let vertex =
                self.local_vertex(corner.vertex, geometry, output_vertices, ctx, decoded)?;
            self.push_corner(vertex, corner, geometry);
            // In a polyline, each interior corner belongs to both adjacent edges.
            if topology == TopologyKind::Lines && index != 0 && index + 1 != count {
                self.push_corner(vertex, corner, geometry);
            }
        }
        Ok(())
    }

    fn local_vertex(
        &mut self,
        source: u32,
        geometry: &Geometry,
        output_vertices: &mut usize,
        ctx: &ImportContext<'_>,
        decoded: &DecodeBudget,
    ) -> Result<u32, ImportError> {
        if let Some(&local) = self.remap.get(&source) {
            return Ok(local);
        }
        check_table("vertices", *output_vertices, ctx.limits().max_vertices)?;
        let vertex = geometry.vertices[source as usize];
        let color = vertex.color.map(|id| geometry.colors[row(id)]);
        let colors = if self.colors.is_some() {
            1
        } else if color.is_some() {
            self.positions.len() + 1
        } else {
            0
        };
        decoded.charge_arrays(&[
            (1, size_of::<[f32; 3]>()),
            (colors, size_of::<[f32; 4]>() + size_of::<u32>()),
        ])?;
        self.remap_bytes
            .reserve_more(STAGING_BYTES, size_of::<(u32, u32)>() as u64)?;
        self.remap
            .try_reserve(1)
            .map_err(|_| ImportErrorKind::Allocation {
                resource: "OBJ position remap",
                additional: 1,
            })?;
        try_reserve(&mut self.positions, 1, "OBJ positions")?;
        if self.colors.is_none() && color.is_some() {
            let (mut colors, mut widths) = (Vec::new(), Vec::new());
            let prior = self.positions.len();
            extend_defaults(&mut colors, prior, [1.0; 4], "OBJ vertex colors", ctx)?;
            extend_defaults(&mut widths, prior, 0, "OBJ color component counts", ctx)?;
            self.colors = Some((colors, widths));
        }
        if let Some((colors, widths)) = &mut self.colors {
            try_reserve(colors, 1, "OBJ vertex colors")?;
            try_reserve(widths, 1, "OBJ color component counts")?;
            let color = color.unwrap_or(VertexColor {
                rgba: [1.0; 4],
                components: 0,
            });
            colors.push(color.rgba);
            widths.push(color.components);
        }
        let local = self.positions.len() as u32;
        self.positions.push(vertex.position);
        self.remap.insert(source, local);
        *output_vertices += 1;
        Ok(local)
    }

    fn push_corner(&mut self, vertex: u32, corner: Corner, geometry: &Geometry) {
        self.indices.push(vertex);
        if let Some(normals) = &mut self.normals {
            normals.push(
                corner
                    .normal
                    .map_or([0.0; 3], |id| geometry.normals[row(id)]),
            );
        }
        if let Some(texcoords) = &mut self.texcoords {
            let [u, v, w] = corner
                .texcoord
                .map_or([0.0; 3], |id| geometry.texcoords[row(id)].value);
            match texcoords {
                TexcoordValues::Vec2(values) => values.push([u, v]),
                TexcoordValues::Vec3(values) => values.push([u, v, w]),
                _ => unreachable!("OBJ corner UV storage was checked before appending"),
            }
        }
    }

    fn record_group(
        &mut self,
        group: &Group,
        faces: usize,
        ctx: &ImportContext<'_>,
    ) -> Result<(), ImportError> {
        if let Some(run) = self.groups.last_mut() {
            if run.revision == group.revision || run.name == group.name {
                run.revision = group.revision;
                run.count += faces;
                return Ok(());
            }
        } else if group.name.is_empty() {
            return Ok(());
        }
        let names = ctx.reserve_bytes("OBJ group name bytes", group.name.len() as u64)?;
        try_reserve(&mut self.groups, 1, "OBJ group memberships")?;
        self.groups.push(GroupRun {
            name: copy_string(&group.name)?,
            revision: group.revision,
            start: self.face_count,
            count: faces,
        });
        names.commit();
        Ok(())
    }

    pub(super) fn finish(self, ctx: &ImportContext<'_>) -> Result<Primitive, ImportError> {
        let mut primitive = Primitive::new(self.key.topology, Positions::F32(self.positions));
        primitive.material = self.key.material;
        primitive.indices = Some(self.indices);
        primitive.polygon_face_sizes =
            (self.key.topology == TopologyKind::Polygons).then_some(self.face_sizes);
        primitive.smoothing_groups = self.smoothing;
        primitive.normals = self.normals.map(|values| TypedAttribute {
            domain: AttributeDomain::Corner,
            values,
        });
        if let Some(values) = self.texcoords {
            primitive.texcoords.push(TexcoordChannel {
                name: None,
                domain: AttributeDomain::Corner,
                values,
            });
        }
        if let Some((values, widths)) = self.colors {
            primitive.colors.push(ColorChannel {
                name: None,
                domain: AttributeDomain::Vertex,
                color_space: ColorInterpretation::LinearColor,
                values,
            });
            primitive.custom_attributes.push(CustomAttribute {
                name: "obj:color_components".into(),
                domain: AttributeDomain::Vertex,
                data: CustomAttributeData::U32(widths),
                lanes: 1,
            });
        }
        for (index, group) in self.groups.into_iter().enumerate() {
            if index.is_multiple_of(GEOMETRY_CHUNK) {
                ctx.check_cancelled()?;
            }
            for (field, value) in [
                ("names", MetadataValue::String(group.name)),
                ("start", MetadataValue::Uint(group.start as u64)),
                ("count", MetadataValue::Uint(group.count as u64)),
            ] {
                primitive
                    .metadata
                    .insert(format!("obj:group{index}_{field}"), value);
            }
        }
        Ok(primitive)
    }
}

fn extend_defaults<T: Copy>(
    values: &mut Vec<T>,
    count: usize,
    default: T,
    resource: &'static str,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    try_reserve(values, count, resource)?;
    let end = values.len() + count;
    while values.len() < end {
        ctx.check_cancelled()?;
        values.resize((values.len() + GEOMETRY_CHUNK).min(end), default);
    }
    Ok(())
}
