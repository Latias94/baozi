use baozi::formats::gltf::{
    DracoAccessorFormat, DracoAccessorRequest, DracoAccessorShape, DracoAttributeRequest,
    DracoComponentType, DracoDecodeRequest, DracoDecoder,
};
use baozi::import::SharedByteBudget;
use baozi::scene::TopologyKind;
use baozi_draco::DracoMeshDecoder;

/// Exercises the direct decoder contract with a ten-byte request header and a Draco payload.
pub fn check(data: &[u8]) -> bool {
    let Some((
        &[
            flags,
            va,
            vb,
            ia,
            ib,
            normal,
            position,
            texcoord,
            extra,
            layout,
        ],
        compressed,
    )) = data.split_first_chunk::<10>()
    else {
        return false;
    };
    let vertex_count = usize::from(u16::from_le_bytes([va, vb]));
    let index_count = usize::from(u16::from_le_bytes([ia, ib]));
    if compressed.len() > 16 * 1024 || vertex_count > 4096 || index_count > 12288 {
        return false;
    }
    let bit = |index: u8| flags & (1u8 << index) != 0u8;
    let wire = |component_type, shape, count, stride, normalized| {
        DracoAccessorRequest::new(
            DracoAccessorFormat {
                component_type,
                shape,
                normalized,
            },
            count,
            count * stride,
        )
    };
    let floats = |shape, stride| wire(DracoComponentType::F32, shape, vertex_count, stride, false);
    let attribute =
        |semantic, id, accessor| DracoAttributeRequest::new(semantic, u32::from(id), accessor);
    let vec3 = floats(DracoAccessorShape::Vec3, 12);
    let mut attributes = Vec::with_capacity(4);
    if bit(2) {
        attributes.push(attribute("NORMAL", normal, vec3));
    }
    let positions = match layout & 3 {
        0 => vec3,
        1 => wire(
            DracoComponentType::I16,
            DracoAccessorShape::Vec3,
            vertex_count,
            6,
            false,
        ),
        2 => wire(
            DracoComponentType::U16,
            DracoAccessorShape::Vec3,
            vertex_count,
            6,
            true,
        ),
        _ => wire(
            DracoComponentType::I8,
            DracoAccessorShape::Vec3,
            vertex_count,
            3,
            true,
        ),
    };
    attributes.push(attribute("POSITION", position, positions));
    if bit(3) {
        attributes.push(attribute(
            "TEXCOORD_0",
            texcoord,
            floats(DracoAccessorShape::Vec2, 8),
        ));
    }
    if bit(7) {
        let (shape, stride) = match (layout >> 3) & 3 {
            0 => (DracoAccessorShape::Vec4, 4),
            1 => (DracoAccessorShape::Mat2, 8),
            2 => (DracoAccessorShape::Mat3, 12),
            _ => (DracoAccessorShape::Mat4, 16),
        };
        attributes.push(attribute(
            "_EXTRA",
            extra,
            wire(DracoComponentType::U8, shape, vertex_count, stride, true),
        ));
    }
    let (index_type, index_width) = if layout & 4 != 0 {
        (DracoComponentType::U8, 1)
    } else if bit(4) {
        (DracoComponentType::U32, 4)
    } else {
        (DracoComponentType::U16, 2)
    };
    let indices = (!bit(1)).then(|| {
        wire(
            index_type,
            DracoAccessorShape::Scalar,
            index_count,
            index_width,
            false,
        )
    });
    let total = attributes
        .iter()
        .map(|request| request.accessor.byte_len)
        .sum::<usize>()
        + indices.map_or(0, |layout| layout.byte_len);
    let request = DracoDecodeRequest::new(
        compressed,
        if bit(0) {
            TopologyKind::TriangleStrip
        } else {
            TopologyKind::Triangles
        },
        vertex_count,
        &attributes,
        indices,
        total.saturating_sub(usize::from(bit(5))),
    );
    let (scratch_bytes, work_units) = if bit(6) {
        (1024, 8192)
    } else {
        (4 << 20, 1 << 22)
    };
    let decoder = DracoMeshDecoder::with_work_limits(4 << 20, work_units);
    let output_bytes = request.max_output_bytes as u64;
    let budget = SharedByteBudget::new(output_bytes + scratch_bytes);
    let _output = budget.reserve("fuzz Draco output", output_bytes).unwrap();
    let temporary = budget.reserve("fuzz Draco scratch", 0).unwrap();
    let result = decoder.decode_with_budget(request, temporary);
    assert_eq!(budget.used(), output_bytes);
    let Ok(data) = result else {
        return false;
    };
    assert!(total <= request.max_output_bytes);
    assert_eq!(data.attributes.len(), attributes.len());
    for attr in &attributes {
        let output = &data.attributes[attr.semantic];
        assert_eq!(output.format, attr.accessor.format);
        assert_eq!(output.bytes.len(), attr.accessor.byte_len);
        if output.format.component_type == DracoComponentType::F32 {
            assert!(
                output
                    .bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|&word| f32::from_le_bytes(word).is_finite())
            );
        }
    }
    if let Some(layout) = indices {
        let output = data.indices.unwrap();
        assert_eq!(output.format, layout.format);
        assert_eq!(output.bytes.len(), layout.byte_len);
        for word in output.bytes.chunks_exact(index_width) {
            let mut bytes = [0; 4];
            bytes[..index_width].copy_from_slice(word);
            assert!((u32::from_le_bytes(bytes) as usize) < vertex_count);
        }
    } else {
        assert!(data.indices.is_none());
    }
    true
}

#[cfg(test)]
mod tests {
    #[test]
    fn existing_mesh_seeds_honor_output_and_scratch_budgets() {
        let seeds: &[&[u8]] = &[
            include_bytes!("../corpus/draco_decode/khronos_box.bin"),
            include_bytes!("../corpus/draco_decode/sequential_raw.bin"),
            include_bytes!("../corpus/draco_decode/sequential_rans.bin"),
            include_bytes!("../corpus/draco_decode/edgebreaker_valence.bin"),
            include_bytes!("../corpus/draco_decode/edgebreaker_shared_connectivity.bin"),
        ];
        for seed in seeds {
            assert!(super::check(seed));
            let mut too_small = seed.to_vec();
            too_small[0] |= 1 << 5;
            assert!(!super::check(&too_small));
            too_small[0] = seed[0] | (1 << 6);
            assert!(!super::check(&too_small));
        }
    }

    #[test]
    fn existing_box_can_be_decoded_with_byte_indices() {
        let mut seed = include_bytes!("../corpus/draco_decode/khronos_box.bin").to_vec();
        assert_eq!(seed[0] & 2, 0);
        seed[9] |= 4;
        assert!(super::check(&seed));
    }
}
