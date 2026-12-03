use baozi_core::{
    ColorChannel, CustomAttribute, CustomAttributeData, LogicalMesh, MeshId, MeshInstance,
    MeshInstanceId, Node, NodeId, Positions, Primitive, ProgressCounter, Scene, TexcoordValues,
    TopologyKind, TypedAttribute,
};
use baozi_import::util::alloc::try_reserve;
use baozi_import::{ByteReservation, ImportContext, ImportError, ImportLimits};

use super::body::{Body, Indices, Kind};
use super::header::Header;
use super::lexer::{Text, copy_text};
use super::{ITEMS_PER_CHECK, PlyOptions, decoded_array, push, reserved, texcoords};

impl<'a> Header<'a> {
    pub(super) fn decode(
        self,
        ctx: &mut ImportContext<'_>,
        text: Text<'a>,
        staging: ByteReservation,
    ) -> Result<Scene, ImportError> {
        let vertex = self
            .elements
            .iter()
            .find(|element| element.name == "vertex")
            .ok_or_else(|| ImportError::invalid_data("missing PLY vertex element"))?;
        let vertices = vertex.count;
        let limits = *ctx.limits();
        ImportLimits::check_count(
            "vertices",
            vertices,
            limits.max_vertices.min(u32::MAX as usize),
        )?;
        ImportLimits::check_count("meshes", 1, limits.max_meshes)?;
        ImportLimits::check_count("nodes", 1, limits.max_nodes)?;
        ImportLimits::check_count("node depth", 1, limits.max_depth)?;
        let has_vertex_normals = vertex
            .scalars(["nx", "ny", "nz"])
            .iter()
            .all(Option::is_some);
        let mut body = Body::new(ctx, &self, text)?;
        ctx.report_progress("ply-body", Some(0.0))?;
        let total = self.elements.iter().fold(0_u64, |total, element| {
            total.saturating_add(element.count as u64)
        });
        let mut progress = ProgressCounter::new(total, 4096, 20);
        let mut completed = 0_u64;
        let mut record_read = |ctx: &ImportContext<'_>| {
            completed = completed.saturating_add(1);
            if let Some(fraction) = progress.advance(completed) {
                ctx.report_progress("ply-body", Some(fraction))?;
            }
            Ok::<(), ImportError>(())
        };
        let mut vertex = Primitive::default();
        let mut surfaces = Vec::new();
        let mut indices = Indices::new(vertices, limits.max_indices);
        let allow_unknown_elements = ctx
            .option::<PlyOptions>()
            .is_some_and(|options| options.allow_unknown_elements);
        for element in self.elements {
            let kind = match element.name {
                "vertex" => Kind::Vertex,
                "face" => Kind::Face,
                "tristrips" => Kind::Strip,
                _ => Kind::Ignored,
            };
            if kind == Kind::Ignored {
                element.mark.unsupported_with_opt_in(
                    ctx,
                    "ply.element_ignored",
                    format!("skipping unsupported PLY element {}", element.name),
                    allow_unknown_elements,
                )?;
            }
            let primitive = element.read(
                ctx,
                &mut body,
                kind,
                has_vertex_normals,
                &mut indices,
                &mut record_read,
            )?;
            if kind == Kind::Vertex {
                vertex = primitive;
            } else if primitive
                .indices
                .as_ref()
                .is_some_and(|indices| !indices.is_empty())
            {
                push(&mut surfaces, primitive, "PLY primitives")?;
            }
        }
        if total == 0 {
            ctx.report_progress("ply-body", Some(1.0))?;
        }
        drop(staging);
        ctx.check_cancelled()?;
        body.finish(ctx)?;
        if surfaces.len() == 2 {
            ImportLimits::check_count("vertices", vertices.saturating_mul(2), limits.max_vertices)?;
            merge(&mut surfaces[1], duplicate_vertex(ctx, &vertex)?)?;
        }
        if let Some(surface) = surfaces.first_mut() {
            merge(surface, vertex)?;
        } else {
            push(&mut surfaces, vertex, "PLY primitives")?;
        }
        let node_id = NodeId(0);
        let mut node = Node::new();
        node.mesh_instances = vec![MeshInstanceId(0)];
        let mut mesh = LogicalMesh::new(surfaces);
        mesh.metadata = self.metadata;
        Ok(Scene {
            roots: vec![node_id],
            nodes: vec![node],
            meshes: vec![mesh],
            mesh_instances: vec![MeshInstance::new(MeshId(0), node_id)],
            ..Default::default()
        })
    }
}

fn merge(surface: &mut Primitive, mut vertex: Primitive) -> Result<(), ImportError> {
    surface.positions = vertex.positions;
    surface.normals = vertex.normals.or(surface.normals.take());
    prepend(&mut surface.texcoords, &mut vertex.texcoords)?;
    prepend(&mut surface.colors, &mut vertex.colors)?;
    prepend(
        &mut surface.custom_attributes,
        &mut vertex.custom_attributes,
    )?;
    Ok(())
}

fn prepend<T>(target: &mut Vec<T>, prefix: &mut Vec<T>) -> Result<(), ImportError> {
    try_reserve(prefix, target.len(), "PLY merged channels")?;
    prefix.append(target);
    std::mem::swap(target, prefix);
    Ok(())
}

fn duplicate_vertex(ctx: &ImportContext<'_>, source: &Primitive) -> Result<Primitive, ImportError> {
    let positions = match &source.positions {
        Positions::F32(values) => Positions::F32(copy_values(ctx, values)?),
        Positions::F64(values) => Positions::F64(copy_values(ctx, values)?),
        _ => {
            return Err(ImportError::invalid_data(
                "unsupported PLY position storage",
            ));
        }
    };
    let mut output = Primitive::new(TopologyKind::Points, positions);
    if let Some(normals) = &source.normals {
        output.normals = Some(TypedAttribute {
            domain: normals.domain,
            values: copy_values(ctx, &normals.values)?,
        });
    }
    for channel in &source.texcoords {
        let TexcoordValues::Vec2(values) = &channel.values else {
            unreachable!()
        };
        output
            .texcoords
            .push(texcoords(channel.domain, copy_values(ctx, values)?));
    }
    for channel in &source.colors {
        output.colors.push(ColorChannel {
            name: None,
            domain: channel.domain,
            color_space: channel.color_space,
            values: copy_values(ctx, &channel.values)?,
        });
    }
    output.custom_attributes = reserved(source.custom_attributes.len(), "PLY custom attributes")?;
    for attr in &source.custom_attributes {
        let data = match &attr.data {
            CustomAttributeData::F32(values) => CustomAttributeData::F32(copy_values(ctx, values)?),
            CustomAttributeData::F64(values) => CustomAttributeData::F64(copy_values(ctx, values)?),
            CustomAttributeData::I32(values) => CustomAttributeData::I32(copy_values(ctx, values)?),
            CustomAttributeData::U32(values) => CustomAttributeData::U32(copy_values(ctx, values)?),
            _ => {
                return Err(ImportError::invalid_data(
                    "unsupported PLY custom attribute storage",
                ));
            }
        };
        output.custom_attributes.push(CustomAttribute {
            name: copy_text(ctx, &attr.name)?,
            domain: attr.domain,
            data,
            lanes: attr.lanes,
        });
    }
    Ok(output)
}

fn copy_values<T: Copy>(ctx: &ImportContext<'_>, values: &[T]) -> Result<Vec<T>, ImportError> {
    let mut copy = decoded_array(ctx, values.len(), "PLY vertex channels")?;
    for chunk in values.chunks(ITEMS_PER_CHECK) {
        ctx.check_cancelled()?;
        copy.extend_from_slice(chunk);
    }
    Ok(copy)
}
