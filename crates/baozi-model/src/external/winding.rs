use baozi_core::{AttributeDomain, CustomAttributeData, Primitive, TexcoordValues, TopologyKind};
use earcut::Earcut;

use super::asset_error;
use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::lower::delivery_polygon::{MAX_POLYGON_CORNERS, triangulate};
use crate::math::Vec3D;

pub(crate) fn orient_external_primitive(
    primitive: &mut Primitive,
    reverse: bool,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    let polygons = primitive.topology == TopologyKind::Polygons;
    let count = match primitive.topology {
        TopologyKind::Polygons => primitive.corner_count(),
        TopologyKind::Triangles | TopologyKind::TriangleFan | TopologyKind::TriangleStrip => {
            product(primitive.face_count(), 3)?
        }
        _ => return Ok(()),
    };
    if count == 0 {
        return Ok(());
    }
    ledger.charge_buffer(count, size_of::<usize>() + size_of::<u32>())?;
    let mut corners = Vec::with_capacity(count);
    if let Some(sizes) = &primitive.polygon_face_sizes {
        let mut start = 0;
        for &size in sizes {
            control.check()?;
            let size = size as usize;
            corners.extend((0..size).map(|index| ring_corner(start, size, index, reverse)));
            start += size;
        }
    } else {
        for face in 0..primitive.face_count() {
            if face.is_multiple_of(1024) {
                control.check()?;
            }
            let mut triangle = primitive
                .triangle_corners(face)
                .ok_or_else(|| asset_error("invalid external triangle topology"))?;
            if reverse {
                triangle.swap(1, 2);
            }
            corners.extend(triangle);
        }
    }
    remap_attributes(primitive, &corners, None, ledger, control)?;
    if !polygons {
        primitive.topology = TopologyKind::Triangles;
    }
    Ok(())
}

pub(crate) fn triangulate_external_primitive(
    primitive: &mut Primitive,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    match primitive.topology {
        TopologyKind::TriangleStrip | TopologyKind::TriangleFan => {
            orient_external_primitive(primitive, false, ledger, control)
        }
        TopologyKind::Polygons => {
            let triangles = primitive.corner_count() - 2 * primitive.face_count();
            let count = product(3, triangles)?;
            ledger.charge_buffer(count, size_of::<usize>() + size_of::<u32>())?;
            ledger.charge_buffer(triangles, size_of::<usize>())?;
            let mut corners = Vec::with_capacity(count);
            let mut faces = Vec::with_capacity(triangles);
            visit_polygon_triangles(primitive, false, ledger, control, |face, triangle, _| {
                corners.extend(triangle);
                faces.push(face);
                Ok(())
            })?;
            remap_attributes(primitive, &corners, Some(&faces), ledger, control)?;
            primitive.topology = TopologyKind::Triangles;
            primitive.polygon_face_sizes = None;
            Ok(())
        }
        _ => Ok(()),
    }
}

pub(crate) fn visit_polygon_triangles(
    primitive: &Primitive,
    reverse: bool,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
    mut visit: impl FnMut(usize, [usize; 3], &mut ModelLedger) -> Result<(), ModelError>,
) -> Result<(), ModelError> {
    control.check()?;
    let sizes = primitive
        .polygon_face_sizes
        .as_deref()
        .ok_or_else(|| asset_error("missing polygon face sizes"))?;
    let mut max_size = 0;
    for (index, &size) in sizes.iter().enumerate() {
        if index.is_multiple_of(256) {
            control.check()?;
        }
        max_size = max_size.max(size as usize);
    }
    if max_size > MAX_POLYGON_CORNERS {
        return Err(asset_error("polygon exceeds earcut's vertex limit"));
    }
    // Local points, output corners, and reusable earcut working buffers.
    ledger.charge_buffer(max_size, size_of::<Vec3D>() + 3 * size_of::<usize>() + 256)?;
    let mut points = Vec::with_capacity(max_size);
    let mut triangles = Vec::new();
    let mut earcut = Earcut::new();
    let mut start = 0;
    for (face, &size) in sizes.iter().enumerate() {
        control.check()?;
        let size = size as usize;
        ledger.charge_work(product(size, size)?)?;
        ledger.charge_geometry(0, size - 2)?;
        points.clear();
        let corner = |index| ring_corner(start, size, index, reverse);
        for index in 0..size {
            if index.is_multiple_of(256) {
                control.check()?;
            }
            points.push(
                primitive
                    .positions
                    .get_f64(primitive.vertex_index(corner(index))),
            );
        }
        triangulate(&mut points, &mut earcut, &mut triangles, control)?;
        for (index, triangle) in triangles.as_chunks::<3>().0.iter().enumerate() {
            if index.is_multiple_of(256) {
                control.check()?;
            }
            visit(face, triangle.map(corner), ledger)?;
        }
        start += size;
    }
    Ok(())
}

fn ring_corner(start: usize, size: usize, index: usize, reverse: bool) -> usize {
    start
        + if reverse && index != 0 {
            size - index
        } else {
            index
        }
}

fn remap_attributes(
    primitive: &mut Primitive,
    corners: &[usize],
    faces: Option<&[usize]>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    let mut indices = Vec::with_capacity(corners.len());
    for chunk in corners.chunks(1024) {
        control.check()?;
        for &corner in chunk {
            indices.push(u32::try_from(primitive.vertex_index(corner)).map_err(|_| overflow())?);
        }
    }
    let mut remap = CornerRemap {
        corners,
        faces,
        ledger,
        control,
    };
    for attr in [&mut primitive.normals, &mut primitive.bitangents]
        .into_iter()
        .flatten()
    {
        remap.rows(attr.domain, &mut attr.values, 1)?;
    }
    if let Some(attr) = &mut primitive.tangents {
        remap.rows(attr.domain, &mut attr.values, 1)?;
    }
    for attr in &mut primitive.texcoords {
        match &mut attr.values {
            TexcoordValues::Vec2(rows) => remap.rows(attr.domain, rows, 1)?,
            TexcoordValues::Vec3(rows) => remap.rows(attr.domain, rows, 1)?,
            _ => return Err(asset_error("unsupported external UV layout")),
        }
    }
    for attr in &mut primitive.colors {
        remap.rows(attr.domain, &mut attr.values, 1)?;
    }
    for attr in &mut primitive.custom_attributes {
        match &mut attr.data {
            CustomAttributeData::F32(rows) => remap.rows(attr.domain, rows, attr.lanes)?,
            CustomAttributeData::F64(rows) => remap.rows(attr.domain, rows, attr.lanes)?,
            CustomAttributeData::I32(rows) => remap.rows(attr.domain, rows, attr.lanes)?,
            CustomAttributeData::U32(rows) => remap.rows(attr.domain, rows, attr.lanes)?,
            _ => return Err(asset_error("unsupported external custom attribute layout")),
        }
    }
    if let Some(groups) = &mut primitive.smoothing_groups {
        remap.rows(AttributeDomain::Face, groups, 1)?;
    }
    primitive.indices = Some(indices);
    Ok(())
}

struct CornerRemap<'a, 'control> {
    corners: &'a [usize],
    faces: Option<&'a [usize]>,
    ledger: &'a mut ModelLedger,
    control: CsgControl<'control>,
}

impl CornerRemap<'_, '_> {
    fn rows<T: Copy>(
        &mut self,
        domain: AttributeDomain,
        rows: &mut Vec<T>,
        lanes: usize,
    ) -> Result<(), ModelError> {
        let indices = match domain {
            AttributeDomain::Corner => Some(self.corners),
            AttributeDomain::Face => self.faces,
            _ => None,
        };
        if let Some(indices) = indices {
            let count = product(indices.len(), lanes)?;
            self.ledger.charge_buffer(count, size_of::<T>())?;
            let mut output = Vec::with_capacity(count);
            for chunk in indices.chunks(1024) {
                self.control.check()?;
                for &index in chunk {
                    let start = index * lanes;
                    output.extend_from_slice(&rows[start..start + lanes]);
                }
            }
            *rows = output;
        }
        Ok(())
    }
}
