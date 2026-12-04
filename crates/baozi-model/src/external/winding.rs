use baozi_core::{AttributeDomain, CustomAttributeData, Primitive, TexcoordValues, TopologyKind};

use super::asset_error;
use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::error::ModelError;

pub(crate) fn reverse_external_winding(
    primitive: &mut Primitive,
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
            let end = start + size as usize;
            corners.push(start);
            corners.extend((start + 1..end).rev());
            start = end;
        }
    } else {
        for face in 0..primitive.face_count() {
            if face.is_multiple_of(1024) {
                control.check()?;
            }
            let [a, b, c] = primitive
                .triangle_corners(face)
                .ok_or_else(|| asset_error("invalid external triangle topology"))?;
            corners.extend([a, c, b]);
        }
    }

    let mut indices = Vec::with_capacity(count);
    for chunk in corners.chunks(1024) {
        control.check()?;
        for &corner in chunk {
            indices.push(u32::try_from(primitive.vertex_index(corner)).map_err(|_| overflow())?);
        }
    }
    let mut remap = CornerRemap {
        corners: &corners,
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
    primitive.indices = Some(indices);
    if !polygons {
        primitive.topology = TopologyKind::Triangles;
    }
    Ok(())
}

struct CornerRemap<'a, 'control> {
    corners: &'a [usize],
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
        if domain == AttributeDomain::Corner {
            let count = product(self.corners.len(), lanes)?;
            self.ledger.charge_buffer(count, size_of::<T>())?;
            let mut output = Vec::with_capacity(count);
            for chunk in self.corners.chunks(1024) {
                self.control.check()?;
                for &corner in chunk {
                    let start = corner * lanes;
                    output.extend_from_slice(&rows[start..start + lanes]);
                }
            }
            *rows = output;
        }
        Ok(())
    }
}
