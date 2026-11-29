use std::io::{self, Write};

use baozi::eval::quality::MeshQualityReport;
use baozi::import::Severity;
use baozi::scene::{SceneFeatureReport, TopologyKind};
use baozi::{AssetPath, Diagnostic, ImportReport, Scene};
use serde_json::{Value, json};

pub fn write_json(
    report: &ImportReport,
    features: Option<&SceneFeatureReport>,
    quality: Option<&MeshQualityReport>,
    out: &mut impl Write,
) -> io::Result<()> {
    #[derive(serde::Serialize)]
    struct JsonReport<'a> {
        #[serde(flatten)]
        summary: Value,
        #[serde(skip_serializing_if = "Option::is_none")]
        features: Option<&'a SceneFeatureReport>,
        #[serde(skip_serializing_if = "Option::is_none")]
        quality: Option<Value>,
    }

    let scene = &report.scene;
    let bounds = scene
        .compute_bounds()
        .map(|bounds| json!({"min": bounds.min.to_array(), "max": bounds.max.to_array()}));
    let diagnostics = report.diagnostics.iter().map(diagnostic_json).collect();
    let summary = Value::from_iter([
        ("format", json!(report.format.id)),
        ("name", json!(scene.name)),
        ("scene_space", json!(scene.space)),
        ("bounds", bounds.unwrap_or(Value::Null)),
        ("counts", Value::from_iter(counts(scene))),
        ("diagnostics", Value::Array(diagnostics)),
    ]);
    serde_json::to_writer_pretty(
        &mut *out,
        &JsonReport {
            summary,
            features,
            quality: quality.map(quality_json),
        },
    )?;
    writeln!(out)
}

pub fn write_text(
    report: &ImportReport,
    features: Option<&SceneFeatureReport>,
    quality: Option<&MeshQualityReport>,
    out: &mut impl Write,
) -> io::Result<()> {
    let scene = &report.scene;
    writeln!(out, "Format: {} ({})", report.format.name, report.format.id)?;
    writeln!(
        out,
        "Name: {}",
        scene.name.as_deref().unwrap_or("(unnamed)")
    )?;
    writeln!(out, "Scene space: {:?}", scene.space)?;
    if let Some(bounds) = scene.compute_bounds() {
        writeln!(
            out,
            "Bounds: {:?} to {:?}",
            bounds.min.to_array(),
            bounds.max.to_array()
        )?;
    } else {
        writeln!(out, "Bounds: unavailable")?;
    }
    writeln!(out, "Counts:")?;
    for (name, count) in counts(scene) {
        writeln!(out, "  {name}: {count}")?;
    }
    if let Some(features) = features {
        writeln!(out, "Features:")?;
        if features.is_empty() {
            writeln!(out, "  (none)")?;
        }
        for (feature, entities) in features.iter() {
            write!(out, "  {feature:?}:")?;
            let mut separator = " ";
            for entity in entities {
                write!(out, "{separator}{entity}")?;
                separator = ", ";
            }
            writeln!(out)?;
        }
    }
    if let Some(quality) = quality {
        writeln!(out, "Mesh quality:")?;
        writeln!(
            out,
            "  Watertight: {}",
            if quality.is_watertight { "yes" } else { "no" }
        )?;
        writeln!(out, "  Surface area: {}", quality.surface_area)?;
        writeln!(out, "  Signed volume: {}", quality.signed_volume)?;
        writeln!(out, "  Surface vertices: {}", quality.vertex_count)?;
        writeln!(out, "  Surface triangles: {}", quality.triangle_count)?;
        writeln!(out, "  Boundary edges: {}", quality.boundary_edges)?;
        writeln!(out, "  Non-manifold edges: {}", quality.non_manifold_edges)?;
        writeln!(
            out,
            "  Non-manifold vertices: {}",
            quality.non_manifold_vertices
        )?;
        writeln!(
            out,
            "  Inconsistent winding edges: {}",
            quality.inconsistent_winding_edges
        )?;
        writeln!(
            out,
            "  Degenerate triangles: {}",
            quality.degenerate_triangles
        )?;
        writeln!(
            out,
            "  Duplicate triangles: {}",
            quality.duplicate_triangles
        )?;
    }
    Ok(())
}

fn quality_json(report: &MeshQualityReport) -> Value {
    json!({
        "vertex_count": report.vertex_count,
        "triangle_count": report.triangle_count,
        "boundary_edges": report.boundary_edges,
        "non_manifold_edges": report.non_manifold_edges,
        "non_manifold_vertices": report.non_manifold_vertices,
        "inconsistent_winding_edges": report.inconsistent_winding_edges,
        "degenerate_triangles": report.degenerate_triangles,
        "duplicate_triangles": report.duplicate_triangles,
        "is_watertight": report.is_watertight,
        "surface_area": report.surface_area,
        "signed_volume": report.signed_volume,
    })
}

fn counts(scene: &Scene) -> [(&'static str, usize); 10] {
    let (mut primitives, mut vertices, mut triangles) = (0, 0, 0);
    for primitive in scene.meshes.iter().flat_map(|mesh| &mesh.primitives) {
        primitives += 1;
        vertices += primitive.positions.len();
        triangles += match primitive.topology {
            TopologyKind::Triangles | TopologyKind::TriangleStrip | TopologyKind::TriangleFan => {
                primitive.face_count()
            }
            TopologyKind::Polygons => primitive
                .polygon_face_sizes
                .iter()
                .flatten()
                .map(|&corners| (corners as usize).saturating_sub(2))
                .sum(),
            _ => 0,
        };
    }
    [
        ("nodes", scene.nodes.len()),
        ("meshes", scene.meshes.len()),
        ("primitives", primitives),
        ("vertices", vertices),
        ("triangles", triangles),
        ("materials", scene.materials.len()),
        ("images", scene.images.len()),
        ("skins", scene.skins.len()),
        ("animations", scene.animations.len()),
        ("variants", scene.material_variants.len()),
    ]
}

fn diagnostic_json(diagnostic: &Diagnostic) -> Value {
    let severity = match diagnostic.severity {
        Severity::Info => "info",
        Severity::Warning => "warning",
        Severity::Error => "error",
    };
    let location = diagnostic.location.as_ref().map(|location| {
        json!({
            "path": location.path.as_ref().map(AssetPath::as_str),
            "line": location.line,
            "column": location.column,
            "byte_span": location.byte_span,
        })
    });
    json!({
        "severity": severity,
        "code": diagnostic.code,
        "message": diagnostic.message,
        "location": location,
    })
}
