use baozi_core::{
    AttributeDomain, LogicalMesh, Material, MetadataMap, MetadataValue, Primitive, TexcoordValues,
    TopologyKind,
};

use crate::{
    PassContext, PostProcessError,
    passes::topology::{checkpoint, collinear},
};

pub(super) fn declared(mesh: &LogicalMesh, draw: &Primitive, material: &Material) -> bool {
    named(mesh.name.as_deref())
        || named(material.name.as_deref())
        || marked(&mesh.metadata)
        || marked(&draw.metadata)
        || marked(&material.metadata)
}

pub(super) fn named(name: Option<&str>) -> bool {
    name.is_some_and(|name| {
        name.rsplit('.')
            .next()
            .is_some_and(|suffix| suffix.eq_ignore_ascii_case("mesh_card"))
            || name
                .split(|ch: char| !ch.is_ascii_alphanumeric())
                .any(|word| {
                    word.eq_ignore_ascii_case("decal") || word.eq_ignore_ascii_case("decalcard")
                })
    })
}

pub(super) fn marked(metadata: &MetadataMap) -> bool {
    metadata
        .get("baozi:decal")
        .or_else(|| metadata.get("decal"))
        == Some(&MetadataValue::Bool(true))
}

pub(super) fn compatible_draw(
    draw: &Primitive,
    require_card_shape: bool,
    context: &PassContext<'_>,
) -> Result<bool, PostProcessError> {
    if draw.topology != TopologyKind::Triangles
        || draw.corner_count() == 0
        || draw.influences.is_some()
        || !draw.material_variants.is_empty()
    {
        return Ok(false);
    }
    let Some(channel) = draw.texcoords.first() else {
        return Ok(false);
    };
    let TexcoordValues::Vec2(values) = &channel.values else {
        return Ok(false);
    };
    if require_card_shape && !rectangular_card(draw, channel.domain, values) {
        return Ok(false);
    }
    for (index, row) in values.iter().enumerate() {
        checkpoint(Some(context), index)?;
        if !row
            .iter()
            .all(|coordinate| (0.0..=1.0).contains(coordinate))
        {
            return Ok(false);
        }
    }
    Ok(true)
}

fn rectangular_card(draw: &Primitive, domain: AttributeDomain, uvs: &[[f32; 2]]) -> bool {
    if draw.corner_count() != 6 {
        return false;
    }
    let vertices = std::array::from_fn::<_, 6, _>(|corner| draw.vertex_index(corner));
    let corners = match domain {
        AttributeDomain::Vertex => vertices.map(|vertex| uvs[vertex]),
        AttributeDomain::Corner => uvs.try_into().expect("validated corner UVs"),
        _ => return false,
    };
    let mut lo = [f32::INFINITY; 2];
    let mut hi = [f32::NEG_INFINITY; 2];
    for uv in corners {
        for axis in 0..2 {
            lo[axis] = lo[axis].min(uv[axis]);
            hi[axis] = hi[axis].max(uv[axis]);
        }
    }
    if lo[0] >= hi[0] || lo[1] >= hi[1] {
        return false;
    }

    // The two triangles must cover one UV rectangle and share a diagonal in 3D.
    let mut positions = [None; 4];
    let mut slots = [0; 6];
    for (corner, (uv, vertex)) in corners.into_iter().zip(vertices).enumerate() {
        if !(0..2).all(|axis| uv[axis] == lo[axis] || uv[axis] == hi[axis]) {
            return false;
        }
        let slot = usize::from(uv[0] == hi[0]) | (usize::from(uv[1] == hi[1]) << 1);
        slots[corner] = slot;
        let position = draw.positions.get_f64(vertex);
        if !position.into_iter().all(f64::is_finite)
            || *positions[slot].get_or_insert(position) != position
        {
            return false;
        }
    }

    let ([first, second], _) = slots.as_chunks::<3>() else {
        unreachable!("six card corners");
    };
    let mask = |face: [usize; 3]| face.into_iter().fold(0u8, |bits, slot| bits | (1 << slot));
    let [a, b] = [mask(*first), mask(*second)];
    if a.count_ones() != 3 || b.count_ones() != 3 || !matches!(a & b, 0b1001 | 0b0110) {
        return false;
    }
    let pos = positions.map(|point| point.expect("four corners from the two triangles"));
    let (uv_faces, _) = corners.as_chunks::<3>();
    let nondegenerate = |[a, b, c]: [usize; 3]| !collinear(pos[a], pos[b], pos[c]);
    positive_winding(uv_faces[0]) == positive_winding(uv_faces[1])
        && nondegenerate(*first)
        && nondegenerate(*second)
        && affine_quad(pos)
}

fn positive_winding(uv: [[f32; 2]; 3]) -> bool {
    let [a, b, c] = uv.map(|p| p.map(f64::from));
    (b[0] - a[0]) * (c[1] - a[1]) > (b[1] - a[1]) * (c[0] - a[0])
}

fn affine_quad([a, b, c, d]: [[f64; 3]; 4]) -> bool {
    let edge =
        |from: [f64; 3], to: [f64; 3]| std::array::from_fn::<_, 3, _>(|axis| to[axis] - from[axis]);
    let [ab, ac, cd] = [edge(a, b), edge(a, c), edge(c, d)];
    let scale = ab
        .into_iter()
        .chain(ac)
        .chain(cd)
        .map(f64::abs)
        .fold(0.0, f64::max);
    // Allow rounding in authored f32 positions while requiring an affine map from the UVs.
    let tolerance = 8.0 * f64::from(f32::EPSILON) * scale;
    scale.is_finite()
        && ab
            .into_iter()
            .zip(cd)
            .all(|(a, b)| (a - b).abs() <= tolerance)
}
