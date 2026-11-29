use baozi_format_gltf::DracoAttributeRequest;
use baozi_import::ImportError;
use draco_core::{draco_types::DataType, geometry_attribute::GeometryAttributeType};

use crate::{
    budget::{Budget, check},
    codec_error,
    connectivity::Connectivity,
    invalid, reserved,
};

use super::{
    Layout,
    compat::{BackendInput, GroupSplit},
    dequantize, prediction, supports,
};

// The codec's attribute lookup and portable-parent lists are linear in this
// count. It also keeps a point-to-value map for each Edgebreaker attribute.
pub(crate) const MAX_ATTRIBUTES: usize = 256;

#[derive(Clone, Copy)]
enum Encoding {
    Raw,
    Integer,
    Quantized,
    Normal,
}

#[derive(Clone, Copy)]
struct Descriptor {
    id: u32,
    data: DataType,
    components: usize,
    encoding: Encoding,
}

#[derive(Default)]
struct Group {
    rows: usize,
    end: usize,
    header_at: usize,
    descriptors_at: usize,
    encodings_at: usize,
}

pub(crate) fn preflight(
    connectivity: Connectivity<'_>,
    requests: &[DracoAttributeRequest<'_>],
    backend: &mut BackendInput<'_>,
    budget: &mut Budget,
) -> Result<u64, ImportError> {
    let mut stream = connectivity.attributes;
    let edge = connectivity.edge.as_ref();
    let corners = edge.map_or(0, |_| connectivity.faces * 3);
    let group_count_at = backend.offset(stream);
    let num_groups = usize::from(stream.byte()?);
    if num_groups == 0 {
        return Err(invalid("mesh has no attribute decoders"));
    }
    budget.retain(num_groups as u64 * 256)?;
    let mut groups = reserved(num_groups, "Draco attribute decoders")?;
    let mut seen_seams = 0u64;
    let mut seen_base = false;
    for _ in 0..num_groups {
        let rows = if let Some(edge) = edge {
            let id = stream.byte()?;
            let element = stream.byte()?;
            let traversal = stream.byte()?;
            if element > 1 || traversal > 1 || (element != 0 && traversal != 0) {
                return Err(invalid("invalid Edgebreaker attribute traversal"));
            }
            let seam = if id == u8::MAX {
                if element != 0 || seen_base {
                    return Err(invalid("invalid base Edgebreaker attribute decoder"));
                }
                seen_base = true;
                None
            } else {
                let seam = usize::from(id);
                if seam >= edge.seam_count() || seen_seams & (1u64 << seam) != 0 {
                    return Err(invalid("invalid or repeated Edgebreaker attribute seam"));
                }
                seen_seams |= 1u64 << seam;
                (element != 0).then_some(seam)
            };
            // The backend can generate both base and seam traversals for a
            // decoder. Their largest transient arrays are corner-sized.
            budget.check_temporary(corners as u64 * 76)?;
            budget.work(corners as u64 * 28)?;
            edge.rows(seam)?
        } else {
            connectivity.max_points
        };
        if rows == 0 || rows > connectivity.max_points {
            return Err(invalid("attribute rows outside the accessor point count"));
        }
        groups.push(Group {
            rows,
            ..Group::default()
        });
    }

    let mut descriptors = Vec::new();
    let mut decoded_bytes = 0;
    let mut position = None;
    for group in &mut groups {
        group.header_at = backend.offset(stream);
        let count = stream.count()?;
        group.descriptors_at = backend.offset(stream);
        if count == 0 || count > stream.remaining().len() / 6 {
            return Err(invalid("invalid attribute decoder descriptor count"));
        }
        let total = descriptors.len() + count;
        check("Draco attributes", total as u64, MAX_ATTRIBUTES as u64)?;
        budget.retain(count as u64 * 1024)?;
        budget.work(count as u64 * MAX_ATTRIBUTES as u64)?;
        let start = descriptors.len();
        descriptors
            .try_reserve_exact(count)
            .map_err(|_| ImportError::allocation("Draco attributes", count))?;
        for _ in 0..count {
            let kind = GeometryAttributeType::try_from(stream.byte()?).map_err(codec_error)?;
            let data = DataType::try_from(stream.byte()?).map_err(codec_error)?;
            let components = usize::from(stream.byte()?);
            if components == 0 || components > 16 || stream.byte()? > 1 {
                return Err(invalid(
                    "invalid attribute components or normalization flag",
                ));
            }
            let id = stream.count()? as u32;
            if position.is_none() && kind == GeometryAttributeType::Position {
                position = Some((descriptors.len(), backend.offset(stream)));
            }
            let descriptor = Descriptor {
                id,
                data,
                components,
                encoding: Encoding::Raw,
            };
            descriptors.push(descriptor);
            decoded_bytes +=
                (connectivity.max_points as u64) * (components * data.byte_length()) as u64;
        }
        group.end = total;
        group.encodings_at = backend.offset(stream);
        for descriptor in &mut descriptors[start..] {
            descriptor.encoding = match stream.byte()? {
                0 => Encoding::Raw,
                1 if descriptor.data.is_integral() && descriptor.data.byte_length() <= 4 => {
                    Encoding::Integer
                }
                2 if descriptor.data == DataType::Float32 => Encoding::Quantized,
                3 if descriptor.data == DataType::Float32 && descriptor.components == 3 => {
                    Encoding::Normal
                }
                _ => {
                    return Err(invalid(
                        "attribute decoder does not match its scalar type or width",
                    ));
                }
            };
        }
    }

    for (index, descriptor) in descriptors.iter().enumerate() {
        if descriptors[..index]
            .iter()
            .any(|other| other.id == descriptor.id)
        {
            return Err(invalid("repeated Draco attribute unique ID"));
        }
    }
    for request in requests {
        let descriptor = descriptors
            .iter()
            .find(|desc| desc.id == request.id)
            .ok_or_else(|| {
                invalid(format!(
                    "missing attribute ID {} for {}",
                    request.id, request.semantic
                ))
            })?;
        if descriptor.components != Layout::new(request.accessor.format).components()
            || !supports(descriptor.data, request.accessor.format)
        {
            return Err(invalid(format!(
                "attribute {} does not match the accessor layout",
                request.semantic
            )));
        }
    }

    budget.retain(decoded_bytes)?;
    if corners != 0 {
        budget.retain(corners as u64 * 4 * descriptors.len() as u64)?;
        budget.work(corners as u64 * 3 * descriptors.len() as u64)?;
    }
    let mut max_group_scratch = 0;
    let mut start = 0;
    for (group_index, group) in groups.into_iter().enumerate() {
        let parent = position.filter(|&(index, _)| {
            (start..group.end).contains(&index)
                && matches!(descriptors[index].encoding, Encoding::Quantized)
                && descriptors[index].components == 3
        });
        let descriptors = &descriptors[start..group.end];
        let mut portable = 0;
        let mut corrections = 0;
        let mut value_cut = None;
        let mut needs_split = false;
        for (local_index, &desc) in descriptors.iter().enumerate() {
            let rows = group.rows;
            let (current, needs_position) = match desc.encoding {
                Encoding::Raw => {
                    let stride = desc.components * desc.data.byte_length();
                    let size = rows
                        .checked_mul(stride)
                        .ok_or_else(|| invalid("raw attribute size overflow"))?;
                    stream.take(size)?;
                    budget.work(size as u64)?;
                    (0, false)
                }
                Encoding::Integer | Encoding::Quantized | Encoding::Normal => {
                    let components = if matches!(desc.encoding, Encoding::Normal) {
                        2
                    } else {
                        desc.components
                    };
                    let values = rows as u64 * components as u64;
                    if !matches!(desc.encoding, Encoding::Integer) {
                        portable += values * 4;
                        budget.work(values * 4)?;
                    }
                    prediction::integers(&mut stream, rows, components, corners, backend, budget)?
                }
            };
            needs_split |= needs_position && value_cut.is_some();
            if parent.is_some_and(|(index, _)| index == start + local_index) {
                value_cut = Some(backend.offset(stream));
            }
            corrections = corrections.max(current);
        }
        let transforms_at = backend.offset(stream);
        for (local_index, desc) in descriptors.iter().enumerate() {
            match desc.encoding {
                Encoding::Quantized => dequantize::quantization(&mut stream, desc.components)?,
                Encoding::Normal => dequantize::octahedral(&mut stream)?,
                _ => {}
            }
            if let Some(value_cut) = value_cut.filter(|_| needs_split)
                && let Some((_, descriptor_cut)) =
                    parent.filter(|&(index, _)| index == start + local_index)
            {
                backend.split(
                    GroupSplit {
                        group_count_at,
                        group_index,
                        header_at: group.header_at,
                        descriptors_at: group.descriptors_at,
                        descriptor_cut,
                        encodings_at: group.encodings_at,
                        prefix_count: local_index + 1,
                        count: descriptors.len(),
                        value_cut,
                        transforms_at,
                        transform_cut: backend.offset(stream),
                    },
                    corners,
                    budget,
                )?;
            }
        }
        max_group_scratch = max_group_scratch.max(portable + corrections);
        start = group.end;
    }
    // Portable positions can remain prediction parents for subsequent
    // groups. Charge an additional full decoded attribute allowance for them.
    budget.retain(decoded_bytes)?;
    budget.retain(max_group_scratch + corners as u64 * 76)?;
    let trailing = stream.remaining();
    if trailing.len() > 3 || trailing.iter().any(|&byte| byte != 0) {
        return Err(invalid("unexpected data after Draco attribute streams"));
    }
    Ok(decoded_bytes)
}
