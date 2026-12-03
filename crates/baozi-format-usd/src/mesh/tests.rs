use baozi_core::{
    AttributeDomain, Axis, LogicalMesh, Scene, TexcoordValues, TopologyKind, UvOrigin,
};
use baozi_import::{
    CancellationToken, DecodeBudget, FormatImporter, FormatInfo, ImportContext, ImportError,
    ImportErrorKind, ImportLimits, ImportMode, ImportReport, Importer,
};

use crate::UsdImporter;
use crate::layer::{Field, Prim, Property, Specifier, Value};

use super::{Geometry, read};

struct MeshCase<F>(F);

impl<F> FormatImporter for MeshCase<F>
where
    F: Fn(&mut ImportContext<'_>) -> Result<LogicalMesh, ImportError> + Send + Sync + 'static,
{
    fn info(&self) -> FormatInfo {
        FormatInfo::new("mesh-test", "USD Mesh test", &["usda"])
    }

    fn import(&self, context: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        let mut scene = Scene::default();
        scene.meshes.push(self.0(context)?);
        Ok(scene)
    }
}

fn run(
    mesh: Prim<'static>,
    subsets: Vec<Prim<'static>>,
    mode: ImportMode,
    inspect: impl Fn(&Geometry<'_>) + Send + Sync + 'static,
) -> Result<ImportReport, ImportError> {
    Importer::default()
        .with_mode(mode)
        .with_format(MeshCase(move |context: &mut ImportContext<'_>| {
            let budget = DecodeBudget::new(*context.limits(), context.budget());
            let geometry = read(&mesh, subsets.iter(), &budget, context)?;
            inspect(&geometry);
            Ok(geometry.mesh)
        }))
        .read_bytes("mesh.usda", b"")
}

fn prim(
    name: &'static str,
    type_name: &'static str,
    properties: Vec<Property<'static>>,
) -> Prim<'static> {
    Prim {
        variant_sets: Vec::new(),
        parent: None,
        specifier: Specifier::Def,
        name: name.into(),
        type_name: type_name.into(),
        fields: Vec::new(),
        properties,
    }
}

fn property(
    name: &'static str,
    type_name: &'static str,
    value: Value<'static>,
) -> Property<'static> {
    Property {
        name: name.into(),
        type_name: type_name.into(),
        is_custom: false,
        value: Some(value),
        fields: Vec::new(),
    }
}

fn field(name: &'static str, value: Value<'static>) -> Field<'static> {
    Field {
        name: name.into(),
        value,
        operation: None,
    }
}

fn text(value: &'static str) -> Value<'static> {
    Value::Text(value.into())
}

fn integers(values: &[i64]) -> Value<'static> {
    Value::Array(values.iter().copied().map(Value::Integer).collect())
}

fn tuples<const N: usize>(values: &[[f64; N]]) -> Value<'static> {
    Value::Array(
        values
            .iter()
            .map(|value| Value::Tuple(value.iter().copied().map(Value::Float).collect()))
            .collect(),
    )
}

fn sequence(name: &'static str, values: &[i64]) -> Property<'static> {
    property(name, "int[]", integers(values))
}

fn token(name: &'static str, value: &'static str) -> Property<'static> {
    property(name, "token", text(value))
}

fn binding(path: &'static str) -> Property<'static> {
    property("material:binding", "rel", Value::Path(path.into()))
}

fn subset(name: &'static str, path: &'static str, indices: &[i64]) -> Prim<'static> {
    prim(
        name,
        "GeomSubset",
        vec![
            token("familyName", "materialBind"),
            sequence("indices", indices),
            binding(path),
        ],
    )
}

fn mesh() -> Prim<'static> {
    prim(
        "Mesh",
        "Mesh",
        vec![
            property(
                "points",
                "point3f[]",
                tuples(&[
                    [0.0, 0.0, 0.0],
                    [2.0, 0.0, 0.0],
                    [2.0, 2.0, 0.0],
                    [0.0, 2.0, 0.0],
                    [2.0, 2.0, 3.0],
                ]),
            ),
            sequence("faceVertexCounts", &[4, 3]),
            sequence("faceVertexIndices", &[0, 1, 2, 3, 2, 1, 4]),
            token("subdivisionScheme", "none"),
        ],
    )
}

fn interpolated(mut property: Property<'static>, interpolation: &'static str) -> Property<'static> {
    property
        .fields
        .push(field("interpolation", text(interpolation)));
    property
}

#[test]
fn subdiv_cage_reports_authored_and_schema_default() {
    for scheme in [None, Some("catmullClark"), Some("loop"), Some("bilinear")] {
        let make = || {
            let mut mesh = mesh();
            mesh.properties.pop();
            if let Some(scheme) = scheme {
                mesh.properties.push(token("subdivisionScheme", scheme));
            }
            mesh
        };
        let strict = run(make(), vec![], ImportMode::Strict, |_| {}).unwrap_err();
        assert!(
            strict
                .to_string()
                .contains(scheme.unwrap_or("catmullClark"))
        );
        let report = run(make(), vec![], ImportMode::Lenient, |geometry| {
            assert_eq!(geometry.source_points, [vec![0, 1, 2, 3, 4]]);
            assert_eq!(
                geometry.mesh.primitives[0].polygon_face_sizes,
                Some(vec![4, 3])
            );
        })
        .unwrap();
        assert_eq!(report.diagnostics[0].code, "usd.subdivision");
    }
}

#[test]
fn subset_projection_preserves_source_points_and_reverses_corner_attributes() {
    let mut mesh = mesh();
    mesh.properties.extend([
        token("orientation", "leftHanded"),
        binding("/Looks/Base"),
        interpolated(
            property(
                "primvars:st",
                "texCoord2f[]",
                tuples(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]),
            ),
            "faceVarying",
        ),
        sequence("primvars:st:indices", &[0, 1, 2, 3, 2, 0, 1]),
        interpolated(
            property("primvars:detail:tex", "float2[]", tuples(&[[0.25, 0.75]])),
            "constant",
        ),
        interpolated(
            property(
                "primvars:displayColor",
                "color3f[]",
                tuples(&[[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]),
            ),
            "uniform",
        ),
        interpolated(
            property(
                "normals",
                "normal3f[]",
                tuples(&[
                    [1.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [-1.0, 0.0, 0.0],
                    [0.0, -1.0, 0.0],
                    [0.0, 0.0, -1.0],
                    [1.0, 0.0, 0.0],
                ]),
            ),
            "faceVarying",
        ),
    ]);

    run(
        mesh,
        vec![subset("Detail", "/Looks/Detail", &[1])],
        ImportMode::Strict,
        |geometry| {
            assert_eq!(
                geometry.bindings,
                [Some("/Looks/Base"), Some("/Looks/Detail")]
            );
            assert_eq!(geometry.binding_owners, [None, None]);
            assert_eq!(geometry.source_points, [vec![0, 3, 2, 1], vec![2, 4, 1]]);
            let [quad, tri] = geometry.mesh.primitives.as_slice() else {
                panic!("expected two primitives")
            };
            assert_eq!(quad.topology, TopologyKind::Polygons);
            assert_eq!(quad.polygon_face_sizes, Some(vec![4]));
            assert_eq!(tri.topology, TopologyKind::Triangles);
            assert_eq!(tri.positions.as_f32().unwrap()[1], [2.0, 2.0, 3.0]);
            assert_eq!(quad.texcoords[0].name.as_deref(), Some("st"));
            assert_eq!(quad.texcoords[0].domain, AttributeDomain::Corner);
            assert_eq!(
                quad.texcoords[0].values,
                TexcoordValues::Vec2(vec![[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]])
            );
            assert_eq!(
                tri.texcoords[0].values,
                TexcoordValues::Vec2(vec![[1.0, 1.0], [1.0, 0.0], [0.0, 0.0]])
            );
            assert_eq!(tri.texcoords[1].name.as_deref(), Some("detail:tex"));
            assert_eq!(
                tri.texcoords[1].values,
                TexcoordValues::Vec2(vec![[0.25, 0.75]; 3])
            );
            assert_eq!(quad.colors[0].domain, AttributeDomain::Face);
            assert_eq!(quad.colors[0].values, [[1.0, 0.0, 0.0, 1.0]]);
            assert_eq!(tri.colors[0].values, [[0.0, 1.0, 0.0, 1.0]]);
            assert_eq!(
                tri.normals.as_ref().unwrap().values,
                [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]]
            );
        },
    )
    .unwrap();
}

#[test]
fn relative_subset_bindings_keep_their_anchor_and_the_authored_point_count() {
    let mut mesh = mesh();
    let Some(Value::Array(points)) = &mut mesh.properties[0].value else {
        panic!("expected points");
    };
    points.push(Value::Tuple(
        [5.0; 3].into_iter().map(Value::Float).collect(),
    ));
    run(
        mesh,
        vec![
            subset("First", "Local", &[0]),
            subset("Second", "Local", &[1]),
        ],
        ImportMode::Strict,
        |geometry| {
            assert_eq!(geometry.bindings, [Some("Local"), Some("Local")]);
            assert_eq!(geometry.binding_owners, [Some("First"), Some("Second")]);
            assert_eq!(geometry.point_count, 6);
            assert_eq!(geometry.source_points, [vec![0, 1, 2, 3, 5], vec![2, 1, 4]]);
        },
    )
    .unwrap();
}

#[test]
fn falls_back_from_unsupported_primvars_and_subset_membership() {
    let make = || {
        let mut mesh = mesh();
        mesh.properties.extend([
            token("subsetFamily:materialBind:familyType", "partition"),
            interpolated(
                property("primvars:bad", "texCoord2f[]", tuples(&[[1.0, 0.0]])),
                "segment",
            ),
            interpolated(
                property("primvars:st", "texCoord2f[]", tuples(&[[1.0, 0.0]])),
                "faceVarying",
            ),
            sequence("primvars:st:indices", &[0, 0, 0, 0, 0, 0, 5]),
        ]);
        mesh
    };
    assert!(run(make(), vec![], ImportMode::Strict, |_| {}).is_err());

    let mut point_subset = subset("Points", "/Looks/Point", &[1]);
    point_subset.properties.push(token("elementType", "point"));
    let report = run(
        make(),
        vec![
            subset("First", "/Looks/First", &[0]),
            subset("Overlap", "/Looks/Overlap", &[0, -1, 3]),
            point_subset,
        ],
        ImportMode::Lenient,
        |geometry| {
            assert_eq!(geometry.bindings, [None, Some("/Looks/First")]);
            assert!(
                geometry
                    .mesh
                    .primitives
                    .iter()
                    .all(|primitive| primitive.texcoords.is_empty())
            );
        },
    )
    .unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "usd.primvar")
    );
    assert!(
        report
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "usd.geom_subset")
            .count()
            >= 3
    );
    assert!(
        run(
            mesh(),
            vec![subset("Bad", "/Looks/M", &[2])],
            ImportMode::Strict,
            |_| {}
        )
        .is_err()
    );
}

#[test]
fn rejects_malformed_geometry_in_both_modes() {
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        for (property, value, message) in [
            (
                "faceVertexCounts",
                integers(&[4, 2]),
                "invalid size for face 1",
            ),
            (
                "faceVertexCounts",
                integers(&[i64::MAX]),
                "invalid size for face 0",
            ),
            (
                "faceVertexIndices",
                integers(&[0, 1, 2, 3, 2, 1, -1]),
                "corner 6 is out of bounds",
            ),
            (
                "faceVertexIndices",
                integers(&[0, 1, 2, 3, 2, 1, 5]),
                "corner 6 is out of bounds",
            ),
            (
                "faceVertexIndices",
                integers(&[0, 1, 2]),
                "exceeds the corner stream",
            ),
            (
                "points",
                tuples(&[[f64::INFINITY, 0.0, 0.0]]),
                "finite float components",
            ),
            (
                "points",
                tuples(&[[f64::MAX, 0.0, 0.0]]),
                "finite float components",
            ),
        ] {
            let mut mesh = mesh();
            mesh.properties
                .iter_mut()
                .find(|p| p.name == property)
                .unwrap()
                .value = Some(value);
            let error = run(mesh, vec![], mode, |_| {}).unwrap_err();
            assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
            assert!(error.to_string().contains(message));
        }
    }
}

#[test]
fn holes_preserve_source_domains_and_missing_normals_are_faceted() {
    let mut mesh = mesh();
    mesh.properties.extend([
        token("orientation", "leftHanded"),
        sequence("holeIndices", &[0]),
        interpolated(
            property(
                "primvars:displayColor",
                "color3f[]",
                tuples(&[
                    [0.0, 0.0, 0.0],
                    [1.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0],
                    [0.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                ]),
            ),
            "varying",
        ),
        interpolated(
            property(
                "primvars:displayOpacity",
                "float[]",
                Value::Array(vec![Value::Float(1.0), Value::Float(0.5)]),
            ),
            "uniform",
        ),
    ]);
    run(mesh, vec![], ImportMode::Strict, |geometry| {
        let primitive = &geometry.mesh.primitives[0];
        assert_eq!(primitive.indices, Some(vec![2, 4, 1]));
        let normals = primitive.normals.as_ref().unwrap();
        assert_eq!(normals.domain, AttributeDomain::Face);
        assert_eq!(normals.values, [[1.0, 0.0, 0.0]]);
        let color = &primitive.colors[0];
        assert_eq!(color.domain, AttributeDomain::Corner);
        assert_eq!(
            color.values,
            [
                [0.0, 1.0, 0.0, 0.5],
                [0.0, 0.0, 1.0, 0.5],
                [1.0, 0.0, 0.0, 0.5]
            ]
        );
    })
    .unwrap();
}

#[test]
fn usda_geometry_uses_parsed_time_samples_and_preserves_default_values() {
    const SOURCE: &[u8] = br#"#usda 1.0
def Mesh "Animated"
{
    uniform token subdivisionScheme = "none"
    int[] faceVertexCounts = [3]
    int[] faceVertexIndices = [0, 1, 2]
    point3f[] points.timeSamples = {
        4: [(0, 0, 9), (1, 0, 9), (0, 1, 9)],
        2: [(0, 0, 3), (1, 0, 3), (0, 1, 3)],
    }
    texCoord2f[] primvars:st = [(0, 1)]
    texCoord2f[] primvars:st (interpolation = "constant")
    texCoord2f[] primvars:st.timeSamples = {
        2: [(0, 0)],
    }
    float customWeight.timeSamples = { 2: 0.25 }
}"#;
    let importer = Importer::default().with_format(MeshCase(|context: &mut ImportContext<'_>| {
        let budget = DecodeBudget::new(*context.limits(), context.budget());
        let bytes = context.read_primary()?;
        let layer = crate::usda::read(&bytes, &budget, context, &|_| Ok(()))?;
        Ok(read(&layer.prims[0], std::iter::empty(), &budget, context)?.mesh)
    }));
    let strict = importer.options().clone().with_mode(ImportMode::Strict);
    let error = importer
        .read_bytes_with("animated.usda", SOURCE, &strict)
        .unwrap_err();
    assert!(error.to_string().contains("time-sampled points"));
    let report = importer.read_bytes("animated.usda", SOURCE).unwrap();
    assert_eq!(
        report
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "usd.mesh_time_samples")
            .count(),
        3
    );
    let primitive = &report.scene.meshes[0].primitives[0];
    assert_eq!(primitive.positions.as_f32().unwrap()[0], [0.0, 0.0, 3.0]);
    assert_eq!(
        primitive.texcoords[0].values,
        TexcoordValues::Vec2(vec![[0.0, 1.0]; 3])
    );
}

#[test]
fn public_usda_import_preserves_scene_axes_and_subset_materials() {
    const SOURCE: &str = r##"#usda 1.0
(
    upAxis = "Z"
)
def Material "Base"
{
    token outputs:surface.connect = </Base/Preview.outputs:surface>
    def Shader "Preview"
    {
        uniform token info:id = "UsdPreviewSurface"
        token outputs:surface
    }
}
def Material "Paint"
{
    token outputs:surface.connect = </Paint/Preview.outputs:surface>
    def Shader "Preview"
    {
        uniform token info:id = "UsdPreviewSurface"
        color3f inputs:diffuseColor = (0, 1, 0)
        token outputs:surface
    }
}
def Mesh "Mixed"
{
    uniform token subdivisionScheme = "none"
    uniform token orientation = "leftHanded"
    point3f[] points = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0), (1, 1, 2)]
    int[] faceVertexCounts = [4, 3]
    int[] faceVertexIndices = [0, 1, 2, 3, 2, 1, 4]
    texCoord2f[] primvars:st = [(0, 0), (1, 0), (1, 1), (0, 1)] (interpolation = "faceVarying")
    int[] primvars:st:indices = [0, 1, 2, 3, 2, 0, 1]
    rel material:binding = </Base>
    def GeomSubset "Second"
    {
        uniform token familyName = "materialBind"
        int[] indices = [1]
        rel material:binding = </Paint>
    }
}
"##;
    let importer = Importer::default()
        .with_format(UsdImporter)
        .with_mode(ImportMode::Strict);
    for (axis, up, paint) in [
        ("Y", Axis::PosY, "</Paint>"),
        ("Z", Axis::PosZ, "<../../Paint>"),
    ] {
        let source = SOURCE
            .replace("upAxis = \"Z\"", &format!("upAxis = \"{axis}\""))
            .replace(
                "rel material:binding = </Paint>",
                &format!("rel material:binding = {paint}"),
            );
        let report = importer.read_bytes("axes.usda", source.as_bytes()).unwrap();
        assert_eq!(report.scene.space.up_axis, Some(up));
        assert_eq!(report.scene.space.uv_origin, Some(UvOrigin::BottomLeft));
        let [quad, triangle] = report.scene.meshes[0].primitives.as_slice() else {
            panic!("expected two material primitives");
        };
        assert_eq!(quad.topology, TopologyKind::Polygons);
        assert_eq!(triangle.topology, TopologyKind::Triangles);
        assert_eq!(triangle.positions.as_f32().unwrap()[1], [1.0, 1.0, 2.0]);
        assert_eq!(
            quad.texcoords[0].values,
            TexcoordValues::Vec2(vec![[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]])
        );
        assert!(quad.material.is_some() && triangle.material.is_some());
        assert_ne!(quad.material, triangle.material);
    }
}

#[test]
fn geometry_limits_charge_authored_and_duplicated_vertices_and_cancel_during_subsets() {
    let authored_mesh = mesh();
    for (vertices, indices, resource) in [(4, 7, "vertices"), (6, 7, "vertices"), (7, 6, "indices")]
    {
        let limits = ImportLimits::default()
            .with_max_vertices(vertices)
            .with_max_indices(indices);
        let case = Importer::default()
            .with_limits(limits)
            .with_format(MeshCase(|context: &mut ImportContext<'_>| {
                let budget = DecodeBudget::new(*context.limits(), context.budget());
                Ok(read(
                    &mesh(),
                    [subset("Second", "/Looks/Second", &[1])].iter(),
                    &budget,
                    context,
                )?
                .mesh)
            }));
        let error = case.read_bytes("mesh.usda", b"").unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::LimitExceeded { resource: got, .. } if *got == resource)
        );
    }

    let cancellation = CancellationToken::new();
    let token = cancellation.clone();
    let case = Importer::default()
        .with_cancellation(cancellation)
        .with_format(MeshCase(move |context: &mut ImportContext<'_>| {
            let budget = DecodeBudget::new(*context.limits(), context.budget());
            let subsets = [subset("Second", "/Looks/Second", &[1])];
            let subsets = subsets.iter().inspect(|_| token.cancel());
            Ok(read(&authored_mesh, subsets, &budget, context)?.mesh)
        }));
    assert!(matches!(
        case.read_bytes("mesh.usda", b"").unwrap_err().kind(),
        ImportErrorKind::Cancelled
    ));
}

#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
#[test]
fn host_workers_poll_cancellation_during_projection() {
    use std::sync::Arc;

    use super::primvars::project_in_pool;
    use super::{CHECK_INTERVAL, projection::Projection, subsets, topology::Topology};

    let case = Importer::default().with_format(MeshCase(|context: &mut ImportContext<'_>| {
        let budget = DecodeBudget::new(*context.limits(), context.budget());
        let mesh = mesh();
        let topology = Topology::read(&mesh, &budget, context)?;
        let groups = subsets::read(&mesh, std::iter::empty(), &topology, &budget, context)?;
        let points = [0; CHECK_INTERVAL + 1];
        let projection = Projection::new(&topology, &groups[0], &points);
        let domain = AttributeDomain::Vertex;
        let mut values = projection.allocate(domain, &budget)?;
        let pool = context.thread_pool().unwrap();
        assert!(pool.current_thread_index().is_none());
        let cancellation = context.cancellation();
        let assert_host_worker = || {
            assert!(pool.current_thread_index().is_some());
            Ok(())
        };
        let project = || {
            assert_host_worker()?;
            let mut first = true;
            projection.sample(
                domain,
                &mut values,
                |site| {
                    if std::mem::take(&mut first) {
                        cancellation.cancel();
                    }
                    site.point
                },
                cancellation,
            )
        };
        let error =
            project_in_pool(pool, project, assert_host_worker, assert_host_worker).unwrap_err();
        assert_eq!(values.len(), CHECK_INTERVAL);
        assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
        Err(error)
    }));
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(2)
        .build()
        .unwrap();
    let options = case.options().clone().with_thread_pool(Arc::new(pool));
    let error = case
        .read_bytes_with("mesh.usda", b"", &options)
        .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
}
