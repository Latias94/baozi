use std::collections::BTreeSet;

use baozi_core::{
    AttributeDomain, CancellationToken, MetadataValue, Primitive, Scene, TextureRole, TopologyKind,
};

use crate::{EvalError, checkpoint};

use super::{AuditReport, AuditSeverity, AuditSourceFormat, AuditSubject, QUALITY_HINT};

#[derive(Default)]
struct MeshCounts {
    vertices: usize,
    triangles: usize,
    referenced: bool,
}

pub(super) fn audit(
    scene: &Scene,
    source_format: AuditSourceFormat,
    report: &mut AuditReport,
    cancellation: Option<&CancellationToken>,
) -> Result<(), EvalError> {
    let mut meshes = Vec::new();
    meshes.try_reserve_exact(scene.meshes.len())?;
    for (mesh_index, mesh) in scene.meshes.iter().enumerate() {
        checkpoint(cancellation, mesh_index)?;
        // OBJ import marks every object mesh with its source ordinal. Use it when
        // the caller has not supplied a more specific format, including mixed scenes.
        let source_format = if source_format == AuditSourceFormat::Other
            && mesh.source_index.is_none()
            && matches!(
                mesh.metadata.get("obj:ordinal"),
                Some(MetadataValue::Uint(_))
            ) {
            AuditSourceFormat::Obj
        } else {
            source_format
        };
        let mut counts = MeshCounts::default();
        for (primitive_index, primitive) in mesh.primitives.iter().enumerate() {
            checkpoint(cancellation, primitive_index)?;
            counts.vertices = counts.vertices.saturating_add(primitive.positions.len());
            if let Some(triangles) = surface_triangles(primitive, cancellation)? {
                counts.triangles = counts.triangles.saturating_add(triangles);
                if primitive.normals.is_none() {
                    let (severity, reason, hint) = match source_format {
                        AuditSourceFormat::ThreeMf => (
                            AuditSeverity::Info,
                            " 3MF derives normals from triangle winding.",
                            None,
                        ),
                        AuditSourceFormat::Stl => (
                            AuditSeverity::Info,
                            " STL facet normals can be derived from triangle winding.",
                            None,
                        ),
                        _ => (AuditSeverity::Warning, "", Some(QUALITY_HINT.into())),
                    };
                    let finding = report.push_finding(
                        severity,
                        "geometry.missing_normals",
                        format!(
                            "Mesh {mesh_index} primitive {primitive_index} has no surface normals.{reason}"
                        ),
                        None,
                        hint,
                    );
                    finding.subject = Some(AuditSubject::Primitive {
                        mesh: mesh_index,
                        primitive: primitive_index,
                    });
                }
            }
            audit_texture_attributes(
                scene,
                primitive,
                mesh_index,
                primitive_index,
                source_format,
                report,
                cancellation,
            )?;
        }
        let metrics = &mut report.metrics;
        metrics.stored_vertices = metrics.stored_vertices.saturating_add(counts.vertices);
        metrics.stored_triangles = metrics.stored_triangles.saturating_add(counts.triangles);
        meshes.push(counts);
    }

    let metrics = &mut report.metrics;
    if scene.mesh_instances.is_empty() {
        metrics.evaluated_vertices = metrics.stored_vertices;
        metrics.evaluated_triangles = metrics.stored_triangles;
        return Ok(());
    }

    let mut unplaced = meshes.len();
    for (index, instance) in scene.mesh_instances.iter().enumerate() {
        checkpoint(cancellation, index)?;
        let Some(counts) = meshes.get_mut(instance.mesh.index()) else {
            continue;
        };
        if !counts.referenced {
            counts.referenced = true;
            unplaced -= 1;
        }
        if scene.node(instance.node).is_none() {
            continue;
        }
        let placements = instance.instance_transforms.as_ref().map_or(1, Vec::len);
        metrics.evaluated_vertices = metrics
            .evaluated_vertices
            .saturating_add(counts.vertices.saturating_mul(placements));
        metrics.evaluated_triangles = metrics
            .evaluated_triangles
            .saturating_add(counts.triangles.saturating_mul(placements));
    }

    let stored = metrics.stored_triangles;
    let evaluated = metrics.evaluated_triangles;
    if evaluated > stored.saturating_mul(10) && evaluated > 100_000 {
        report.push_finding(
            AuditSeverity::Warning,
            "geometry.high_instancing_expansion",
            format!("Mesh placements expand {stored} stored triangles to {evaluated} evaluated triangles."),
            Some(evaluated as f64),
            Some("Reduce the number of placements or simplify the instanced meshes.".into()),
        );
    }
    if unplaced > 0 {
        report.push_finding(
            AuditSeverity::Warning,
            "geometry.unplaced_meshes",
            format!("There are {unplaced} mesh definitions without mesh instances."),
            Some(unplaced as f64),
            Some("Attach the meshes to scene nodes or remove unused mesh definitions.".into()),
        );
    }
    Ok(())
}

fn surface_triangles(
    primitive: &Primitive,
    cancellation: Option<&CancellationToken>,
) -> Result<Option<usize>, EvalError> {
    Ok(match primitive.topology {
        TopologyKind::Triangles | TopologyKind::TriangleStrip | TopologyKind::TriangleFan => {
            Some(primitive.face_count())
        }
        TopologyKind::Polygons => {
            let mut triangles = 0usize;
            for (index, &corners) in primitive.polygon_face_sizes.iter().flatten().enumerate() {
                checkpoint(cancellation, index)?;
                triangles = triangles.saturating_add((corners as usize).saturating_sub(2));
            }
            Some(triangles)
        }
        _ => None,
    })
}

fn audit_texture_attributes(
    scene: &Scene,
    primitive: &Primitive,
    mesh_index: usize,
    primitive_index: usize,
    source_format: AuditSourceFormat,
    report: &mut AuditReport,
    cancellation: Option<&CancellationToken>,
) -> Result<(), EvalError> {
    let subject = Some(AuditSubject::Primitive {
        mesh: mesh_index,
        primitive: primitive_index,
    });
    let mut has_normal_map = false;
    let mut missing_uvs = BTreeSet::new();
    let bindings = primitive
        .material
        .into_iter()
        .chain(
            primitive
                .material_variants
                .iter()
                .map(|&(_, material)| material),
        )
        .filter_map(|material| scene.material(material))
        .flat_map(|material| &material.bindings);
    for (index, binding) in bindings.enumerate() {
        checkpoint(cancellation, index)?;
        has_normal_map |= matches!(
            binding.role,
            TextureRole::Normal | TextureRole::ClearcoatNormal
        );
        if primitive.texcoord(binding.uv_set).is_none() {
            missing_uvs.insert(binding.uv_set);
        }
    }
    if has_normal_map
        && primitive.tangents.as_ref().is_none_or(|tangents| {
            !matches!(
                tangents.domain,
                AttributeDomain::Vertex | AttributeDomain::Corner
            )
        })
    {
        let (severity, reason, hint) = match source_format {
            AuditSourceFormat::Usd => (
                AuditSeverity::Info,
                " OpenUSD has no standard glTF-style vertex tangent attribute.",
                None,
            ),
            AuditSourceFormat::Obj => (
                AuditSeverity::Info,
                " Wavefront OBJ has no standard vertex tangent attribute.",
                None,
            ),
            _ => (
                AuditSeverity::Warning,
                "",
                Some("baozi convert <in> <out> --preset gpu".into()),
            ),
        };
        report.push_finding(
            severity,
            "geometry.missing_tangents_for_normal_map",
            format!("Mesh {mesh_index} primitive {primitive_index} uses a normal map without vertex tangents.{reason}"),
            None,
            hint,
        ).subject = subject;
    }
    for uv_set in missing_uvs {
        report.push_finding(
            AuditSeverity::Warning,
            "geometry.missing_uvs_for_textured_material",
            format!("Mesh {mesh_index} primitive {primitive_index} lacks UV set {uv_set} required by its material."),
            None,
            Some("Author the required UV channel or update the material to use an existing channel.".into()),
        ).subject = subject;
    }
    Ok(())
}
