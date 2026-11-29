use baozi_core::TopologyKind;
use baozi_format_gltf::{
    DracoAccessorRequest, DracoAccessorShape, DracoComponentType, DracoDecodeRequest,
    DracoDecodedAccessor, DracoDecodedPrimitive,
};
use baozi_import::ImportError;
use draco_core::{
    Mesh, draco_types::DataType, geometry_attribute::PointAttribute, geometry_indices::PointIndex,
};

use crate::{
    attributes::{Layout, decode::MAX_ATTRIBUTES, supports},
    budget::{Budget, OUTPUT_BYTES, check},
    connectivity::strip,
    invalid, reserved,
};

pub(crate) fn admit(
    request: DracoDecodeRequest<'_>,
    budget: &mut Budget,
) -> Result<(), ImportError> {
    if !matches!(
        request.topology,
        TopologyKind::Triangles | TopologyKind::TriangleStrip
    ) {
        return Err(invalid("expected triangle or triangle strip topology"));
    }
    if request.vertex_count == 0
        || request.vertex_count > i32::MAX as usize
        || request.attributes.is_empty()
    {
        return Err(invalid("invalid accessor vertex or attribute count"));
    }
    check(
        "Draco requested attributes",
        request.attributes.len() as u64,
        MAX_ATTRIBUTES as u64,
    )?;
    let mut total = 0u64;
    let mut previous = None;
    for attr in request.attributes {
        budget.work((attr.semantic.len() as u64).saturating_mul(16))?;
        budget.retain(512 + attr.semantic.len() as u64)?;
        if attr.semantic.is_empty() || previous.is_some_and(|name| name >= attr.semantic) {
            return Err(invalid("accessor semantics must be unique and sorted"));
        }
        previous = Some(attr.semantic);
        if attr.accessor.count != request.vertex_count {
            return Err(invalid(
                "attribute accessor count does not match the vertex count",
            ));
        }
        total += accessor_size(attr.accessor)?;
    }
    if let Some(indices) = request.indices {
        if indices.format.shape != DracoAccessorShape::Scalar
            || indices.format.normalized
            || index_restart(indices.format.component_type).is_none()
        {
            return Err(invalid("invalid index accessor layout"));
        }
        total += accessor_size(indices)?;
    }
    check(OUTPUT_BYTES, total, request.max_output_bytes as u64)?;
    budget.retain(total)?;
    budget.work(total + request.attributes.len() as u64 * MAX_ATTRIBUTES as u64)?;
    Ok(())
}

fn accessor_size(accessor: DracoAccessorRequest) -> Result<u64, ImportError> {
    if accessor.format.normalized
        && matches!(
            accessor.format.component_type,
            DracoComponentType::F32 | DracoComponentType::U32
        )
    {
        return Err(invalid("invalid normalized accessor scalar type"));
    }
    if accessor.count == 0
        || accessor.count > u32::MAX as usize
        || accessor
            .count
            .checked_mul(Layout::new(accessor.format).stride())
            != Some(accessor.byte_len)
    {
        return Err(invalid("incorrect packed accessor size"));
    }
    Ok(accessor.byte_len as u64)
}

pub(crate) fn draw_count(request: DracoDecodeRequest<'_>) -> usize {
    request
        .indices
        .map_or(request.vertex_count, |indices| indices.count)
}

pub(crate) fn project(
    mesh: &Mesh,
    request: DracoDecodeRequest<'_>,
) -> Result<DracoDecodedPrimitive, ImportError> {
    let points = mesh.num_points();
    if points > request.vertex_count
        || (request.indices.is_some() && points != request.vertex_count)
    {
        return Err(invalid(
            "decoded point count does not match the vertex accessor count",
        ));
    }
    let faces = mesh.faces().as_flattened();
    if faces.iter().any(|index| index.0 as usize >= points) {
        return Err(invalid("decoded index is outside the point count"));
    }
    let strip = if request.topology == TopologyKind::TriangleStrip {
        Some(strip::draw_order(mesh, draw_count(request))?)
    } else {
        None
    };
    let draw = strip.as_deref().unwrap_or(faces);
    let mut result = DracoDecodedPrimitive::default();
    if let Some(accessor) = request.indices {
        result.indices = Some(indices(draw, accessor)?);
    } else if draw.len() != request.vertex_count {
        return Err(invalid(
            "draw order does not match the unindexed accessor count",
        ));
    }
    for attr in request.attributes {
        let source = mesh
            .attribute_by_unique_id(attr.id)
            .ok_or_else(|| invalid("decoded attribute is missing its unique ID"))?;
        let data = attribute(source, attr.accessor, draw, request.indices.is_some())?;
        let mut key = String::new();
        key.try_reserve_exact(attr.semantic.len()).map_err(|_| {
            ImportError::allocation("Draco attribute semantic", attr.semantic.len())
        })?;
        key.push_str(attr.semantic);
        result.attributes.insert(key, data);
    }
    Ok(result)
}

fn indices(
    draw: &[PointIndex],
    accessor: DracoAccessorRequest,
) -> Result<DracoDecodedAccessor, ImportError> {
    if draw.len() != accessor.count {
        return Err(invalid("decoded index count does not match the accessor"));
    }
    let format = accessor.format;
    let mut bytes = reserved(accessor.byte_len, OUTPUT_BYTES)?;
    let width = Layout::new(format).component_bytes;
    let restart =
        index_restart(format.component_type).ok_or_else(|| invalid("invalid index type"))?;
    for &PointIndex(index) in draw {
        if index >= restart {
            return Err(invalid(
                "decoded index is out of range for the accessor or is a restart value",
            ));
        }
        bytes.extend_from_slice(&index.to_le_bytes()[..width]);
    }
    Ok(DracoDecodedAccessor { format, bytes })
}

fn index_restart(component: DracoComponentType) -> Option<u32> {
    match component {
        DracoComponentType::U8 => Some(u8::MAX.into()),
        DracoComponentType::U16 => Some(u16::MAX.into()),
        DracoComponentType::U32 => Some(u32::MAX),
        _ => None,
    }
}

fn attribute(
    attribute: &PointAttribute,
    accessor: DracoAccessorRequest,
    draw: &[PointIndex],
    indexed: bool,
) -> Result<DracoDecodedAccessor, ImportError> {
    let format = accessor.format;
    let layout = Layout::new(format);
    let source = attribute.data_type();
    let source_width = source.byte_length();
    let source_stride = source_width * layout.components();
    if !supports(source, format)
        || usize::from(attribute.num_components()) != layout.components()
        || attribute.byte_stride() != source_stride as i64
    {
        return Err(invalid(
            "decoded attribute does not match the accessor layout",
        ));
    }
    let mut bytes = reserved(accessor.byte_len, OUTPUT_BYTES)?;
    bytes.resize(accessor.byte_len, 0);
    for (row, out) in bytes.chunks_exact_mut(layout.stride()).enumerate() {
        let point = if indexed {
            PointIndex(row as u32)
        } else {
            draw[row]
        };
        let entry = attribute.mapped_index(point).0 as usize;
        if entry >= attribute.size() {
            return Err(invalid("point maps outside the decoded attribute"));
        }
        let start = entry
            .checked_mul(source_stride)
            .ok_or_else(|| invalid("attribute value offset overflow"))?;
        let input = attribute
            .buffer()
            .data()
            .get(start..)
            .and_then(|data| data.get(..source_stride))
            .ok_or_else(|| invalid("missing decoded attribute bytes"))?;
        for (lane, value) in input.chunks_exact(source_width).enumerate() {
            let start = lane / layout.rows * layout.column_bytes
                + lane % layout.rows * layout.component_bytes;
            write(
                value,
                source,
                format.component_type,
                &mut out[start..start + layout.component_bytes],
            )?;
        }
    }
    Ok(DracoDecodedAccessor { format, bytes })
}

fn write(
    bytes: &[u8],
    source: DataType,
    target: DracoComponentType,
    out: &mut [u8],
) -> Result<(), ImportError> {
    if target == DracoComponentType::F32 {
        let value = f32::from_le_bytes(
            bytes
                .try_into()
                .map_err(|_| invalid("invalid float attribute width"))?,
        );
        if !value.is_finite() {
            return Err(invalid("non-finite decoded attribute value"));
        }
        out.copy_from_slice(bytes);
        return Ok(());
    }
    let overflow = |_| invalid("decoded integer does not fit the accessor scalar type");
    let mut word = [0; 8];
    word[..bytes.len()].copy_from_slice(bytes);
    let number = u64::from_le_bytes(word);
    let integer = match source {
        DataType::Int8 => i64::from(number as i8),
        DataType::Int16 => i64::from(number as i16),
        DataType::Int32 => i64::from(number as i32),
        DataType::Int64 => number as i64,
        _ => i64::try_from(number).map_err(overflow)?,
    };
    // The glTF accessor owns normalization. Convert only the integer value,
    // including the signed minimum where normalization is asymmetric.
    match target {
        DracoComponentType::I8 => {
            out.copy_from_slice(&i8::try_from(integer).map_err(overflow)?.to_le_bytes())
        }
        DracoComponentType::U8 => {
            out.copy_from_slice(&u8::try_from(integer).map_err(overflow)?.to_le_bytes())
        }
        DracoComponentType::I16 => {
            out.copy_from_slice(&i16::try_from(integer).map_err(overflow)?.to_le_bytes())
        }
        DracoComponentType::U16 => {
            out.copy_from_slice(&u16::try_from(integer).map_err(overflow)?.to_le_bytes())
        }
        DracoComponentType::U32 => {
            out.copy_from_slice(&u32::try_from(integer).map_err(overflow)?.to_le_bytes())
        }
        DracoComponentType::F32 => return Err(invalid("expected an integer accessor")),
    }
    Ok(())
}
