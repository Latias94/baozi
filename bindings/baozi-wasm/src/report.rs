use baozi::scene::{
    AttributeDomain, Axis, FrontFaceWinding, Handedness, LogicalMesh, Primitive, TexcoordValues,
    TopologyKind, UvOrigin,
};
use baozi::{
    Aabb, AssetObservation, DiagnosticView, ImportReport, ObservedAsset, Scene, SceneSpace,
    Severity,
};
use serde::Serialize;

#[derive(Debug, Serialize)]
pub(crate) struct Diagnostic<'a> {
    severity: &'static str,
    code: &'static str,
    message: &'a str,
    location: Option<Location<'a>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Location<'a> {
    path: Option<&'a str>,
    line: Option<usize>,
    column: Option<usize>,
    byte_span: Option<[usize; 2]>,
}

pub(crate) fn diagnostics(rows: &[impl DiagnosticView]) -> Vec<Diagnostic<'_>> {
    rows.iter()
        .map(|row| Diagnostic {
            severity: match row.severity() {
                Severity::Info => "info",
                Severity::Warning => "warning",
                Severity::Error => "error",
            },
            code: row.code(),
            message: row.message(),
            location: row.location().map(|location| Location {
                path: location.path.as_ref().map(|path| path.as_str()),
                line: location.line,
                column: location.column,
                byte_span: location
                    .byte_span
                    .as_ref()
                    .map(|span| [span.start, span.end]),
            }),
        })
        .collect()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LoadInfo<'a> {
    format: &'static str,
    diagnostics: Vec<Diagnostic<'a>>,
    observed_assets: Vec<Observation<'a>>,
}

pub(crate) struct SourceReport {
    format: &'static str,
    diagnostics: Vec<baozi::Diagnostic>,
    observed_assets: Vec<ObservedAsset>,
}

impl SourceReport {
    pub fn take(report: &mut ImportReport) -> Self {
        Self {
            format: report.format.id,
            diagnostics: std::mem::take(&mut report.diagnostics),
            observed_assets: std::mem::take(&mut report.observed_assets),
        }
    }
}

#[derive(Serialize)]
struct Observation<'a> {
    path: &'a str,
    status: &'static str,
    bytes: Option<u64>,
}

impl<'a> From<&'a SourceReport> for LoadInfo<'a> {
    fn from(report: &'a SourceReport) -> Self {
        Self {
            format: report.format,
            diagnostics: diagnostics(&report.diagnostics),
            observed_assets: report
                .observed_assets
                .iter()
                .map(|asset| {
                    let (status, bytes) = match asset.status {
                        AssetObservation::Loaded { byte_len, .. } => ("loaded", Some(byte_len)),
                        AssetObservation::Missing => ("missing", None),
                        _ => ("failed", None),
                    };
                    Observation {
                        path: asset.path.as_str(),
                        status,
                        bytes,
                    }
                })
                .collect(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Summary<'a> {
    nodes: usize,
    meshes: usize,
    mesh_primitive_counts: Vec<usize>,
    primitives: usize,
    materials: usize,
    vertices: usize,
    indices: usize,
    animations: Vec<Animation<'a>>,
    space: Space,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Animation<'a> {
    name: Option<&'a str>,
    duration_seconds: f64,
}

impl<'a> From<&'a Scene> for Summary<'a> {
    fn from(scene: &'a Scene) -> Self {
        let mut summary = Self {
            nodes: scene.nodes.len(),
            meshes: scene.meshes.len(),
            mesh_primitive_counts: scene
                .meshes
                .iter()
                .map(|mesh| mesh.primitives.len())
                .collect(),
            primitives: 0,
            materials: scene.materials.len(),
            vertices: 0,
            indices: 0,
            animations: scene
                .animations
                .iter()
                .map(|clip| Animation {
                    name: clip.name.as_deref(),
                    duration_seconds: clip.duration,
                })
                .collect(),
            space: scene.space.into(),
        };
        for primitive in scene.meshes.iter().flat_map(|mesh| &mesh.primitives) {
            summary.primitives += 1;
            summary.vertices += primitive.positions.len();
            summary.indices += primitive.indices.as_ref().map_or(0, Vec::len);
        }
        summary
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Space {
    handedness: Option<&'static str>,
    up_axis: Option<&'static str>,
    front_axis: Option<&'static str>,
    unit_scale_to_meters: Option<f64>,
    front_face_winding: Option<&'static str>,
    uv_origin: Option<&'static str>,
}

impl From<SceneSpace> for Space {
    fn from(space: SceneSpace) -> Self {
        Self {
            handedness: space.handedness.map(|value| match value {
                Handedness::LeftHanded => "leftHanded",
                Handedness::RightHanded => "rightHanded",
            }),
            up_axis: space.up_axis.map(axis),
            front_axis: space.front_axis.map(axis),
            unit_scale_to_meters: space.unit_scale_to_meters,
            front_face_winding: space.front_face_winding.map(|value| match value {
                FrontFaceWinding::Clockwise => "clockwise",
                FrontFaceWinding::CounterClockwise => "counterClockwise",
            }),
            uv_origin: space.uv_origin.map(|value| match value {
                UvOrigin::TopLeft => "topLeft",
                UvOrigin::BottomLeft => "bottomLeft",
            }),
        }
    }
}

fn axis(value: Axis) -> &'static str {
    match value {
        Axis::PosX => "posX",
        Axis::NegX => "negX",
        Axis::PosY => "posY",
        Axis::NegY => "negY",
        Axis::PosZ => "posZ",
        Axis::NegZ => "negZ",
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MeshInfo<'a> {
    name: Option<&'a str>,
    primitive_count: usize,
}

impl<'a> From<&'a LogicalMesh> for MeshInfo<'a> {
    fn from(mesh: &'a LogicalMesh) -> Self {
        Self {
            name: mesh.name.as_deref(),
            primitive_count: mesh.primitives.len(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PrimitiveInfo {
    topology: &'static str,
    material: Option<usize>,
    vertices: usize,
    corners: usize,
    normal_domain: Option<&'static str>,
    has_tangents: bool,
    tangent_domain: Option<&'static str>,
    texcoords: Vec<TexcoordInfo>,
}

#[derive(Serialize)]
struct TexcoordInfo {
    components: usize,
    domain: &'static str,
}

impl From<&Primitive> for PrimitiveInfo {
    fn from(primitive: &Primitive) -> Self {
        let topology = match primitive.topology {
            TopologyKind::Points => "points",
            TopologyKind::Lines => "lines",
            TopologyKind::LineLoop => "lineLoop",
            TopologyKind::LineStrip => "lineStrip",
            TopologyKind::Triangles => "triangles",
            TopologyKind::TriangleStrip => "triangleStrip",
            TopologyKind::TriangleFan => "triangleFan",
            TopologyKind::Polygons => "polygons",
            _ => "unknown",
        };
        Self {
            topology,
            material: primitive.material.map(|id| id.index()),
            vertices: primitive.positions.len(),
            corners: primitive.corner_count(),
            normal_domain: primitive
                .normals
                .as_ref()
                .map(|channel| domain(channel.domain)),
            has_tangents: primitive.tangents.is_some(),
            tangent_domain: primitive
                .tangents
                .as_ref()
                .map(|channel| domain(channel.domain)),
            texcoords: primitive
                .texcoords
                .iter()
                .map(|channel| TexcoordInfo {
                    components: match channel.values {
                        TexcoordValues::Vec2(_) => 2,
                        TexcoordValues::Vec3(_) => 3,
                        _ => 0,
                    },
                    domain: domain(channel.domain),
                })
                .collect(),
        }
    }
}

fn domain(value: AttributeDomain) -> &'static str {
    match value {
        AttributeDomain::Vertex => "vertex",
        AttributeDomain::Corner => "corner",
        AttributeDomain::Face => "face",
        _ => "unknown",
    }
}

#[derive(Serialize)]
pub(crate) struct Bounds {
    min: [f32; 3],
    max: [f32; 3],
}

impl From<Aabb> for Bounds {
    fn from(bounds: Aabb) -> Self {
        Self {
            min: bounds.min.to_array(),
            max: bounds.max.to_array(),
        }
    }
}
