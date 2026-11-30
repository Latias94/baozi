#![cfg(all(feature = "parallel", not(target_family = "wasm")))]

use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use baozi_core::{AttributeDomain, Primitive, Scene, TexcoordValues, TopologyKind};
use baozi_format_usd::UsdImporter;
use baozi_import::{
    FormatImporter, FormatInfo, ImportContext, ImportError, ImportErrorKind, ImportLimits,
    ImportMode, ImportOptions, Importer,
};

const FACE_PAIRS: usize = 2048;

fn mesh_source(normals: bool, extra: &str) -> String {
    let counts = "4,3,".repeat(FACE_PAIRS);
    let corners = "0,1,2,3,2,1,4,".repeat(FACE_PAIRS);
    let st_indices = "0,1,2,3,3,2,1,".repeat(FACE_PAIRS);
    let face_indices = "0,1,".repeat(FACE_PAIRS);
    let paint_faces = (0..FACE_PAIRS)
        .map(|row| (row * 2 + 1).to_string())
        .collect::<Vec<_>>()
        .join(",");
    let normals = if normals {
        format!(
            r#"
    normal3f[] primvars:normals = [(-0.0, 0, -1), (0, -1, 0)] (interpolation = "uniform")
    int[] primvars:normals:indices = [{face_indices}]
"#
        )
    } else {
        String::new()
    };
    format!(
        r#"#usda 1.0
def Material "Paint" {{
    token outputs:surface.connect = </Paint/Preview.outputs:surface>
    def Shader "Preview" {{
        uniform token info:id = "UsdPreviewSurface"
        token outputs:surface
    }}
}}
def Mesh "Mixed" {{
    uniform token subdivisionScheme = "none"
    uniform token orientation = "leftHanded"
    point3f[] points = [(-0.0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0), (1, 1, 2)]
    int[] faceVertexCounts = [{counts}]
    int[] faceVertexIndices = [{corners}]
    int[] holeIndices = [0]
    texCoord3f[] primvars:detail = [(0, 0, -0.0), (1, 1, 4)] (interpolation = "uniform")
    int[] primvars:detail:indices = [{face_indices}]
    texCoord2f[] primvars:st = [(-0.0, 1.401298464324817e-45), (1, 0), (1, 1), (0, 1)] (
        interpolation = "faceVarying"
    )
    int[] primvars:st:indices = [{st_indices}]
    texCoord2f[] primvars:vertexUV = [(0, 0), (1, 0), (1, 1), (0, 1), (0.5, 0.5)] (
        interpolation = "vertex"
    )
    color3f[] primvars:displayColor = [(0.25, 0, 0), (0, 0.5, 0)] (interpolation = "uniform")
    int[] primvars:displayColor:indices = [{face_indices}]
    float[] primvars:displayOpacity = [1, -0.0, 0.5, 0.25, 0.75] (interpolation = "vertex")
    {normals}
    {extra}
    def GeomSubset "Painted" {{
        uniform token familyName = "materialBind"
        int[] indices = [{paint_faces}]
        rel material:binding = </Paint>
    }}
}}
"#
    )
}

fn projected_bits(primitive: &Primitive) -> Vec<u32> {
    fn bits<const N: usize>(values: &[[f32; N]]) -> impl Iterator<Item = u32> + '_ {
        values.iter().flatten().map(|value| value.to_bits())
    }

    let mut result: Vec<_> = bits(primitive.positions.as_f32().unwrap()).collect();
    result.extend(bits(&primitive.normals.as_ref().unwrap().values));
    for channel in &primitive.texcoords {
        match &channel.values {
            TexcoordValues::Vec2(values) => result.extend(bits(values)),
            TexcoordValues::Vec3(values) => result.extend(bits(values)),
            _ => panic!("expected projected 2D or 3D texture coordinates"),
        }
    }
    result.extend(bits(&primitive.colors[0].values));
    result
}

fn with_pool(options: &ImportOptions, threads: usize) -> ImportOptions {
    options.clone().with_thread_pool(Arc::new(
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap(),
    ))
}

#[test]
fn independent_primvars_match_serial_bits_and_subset_order() {
    let importer = Importer::default().with_format(UsdImporter);
    let serial = ImportOptions::new().with_mode(ImportMode::Strict);
    for authored_normals in [true, false] {
        let source = mesh_source(authored_normals, "");
        let baseline = importer
            .read_bytes_with("primvars.usda", source.as_bytes(), &serial)
            .unwrap();
        let [quads, triangles] = baseline.scene.meshes[0].primitives.as_slice() else {
            panic!("expected one base and one painted primitive");
        };
        assert_eq!(quads.topology, TopologyKind::Polygons);
        assert_eq!(triangles.topology, TopologyKind::Triangles);
        assert_eq!(quads.indices.as_ref().unwrap().len(), (FACE_PAIRS - 1) * 4);
        assert_eq!(triangles.indices.as_ref().unwrap().len(), FACE_PAIRS * 3);
        assert_ne!(quads.material, triangles.material);
        assert_eq!(
            quads.normals.as_ref().unwrap().domain,
            AttributeDomain::Face
        );
        assert_eq!(quads.texcoords[0].name.as_deref(), Some("st"));
        assert_eq!(quads.texcoords[1].name.as_deref(), Some("detail"));
        assert_eq!(quads.texcoords[2].name.as_deref(), Some("vertexUV"));
        assert_eq!(quads.texcoords[2].domain, AttributeDomain::Vertex);
        assert_eq!(
            quads.texcoords[2].values,
            TexcoordValues::Vec2(vec![[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]])
        );
        let TexcoordValues::Vec2(st) = &quads.texcoords[0].values else {
            panic!("expected 2D texture coordinates");
        };
        assert_eq!(st[0].map(f32::to_bits), [(-0.0_f32).to_bits(), 1]);
        assert_eq!(&st[1..4], &[[0.0, 1.0], [1.0, 1.0], [1.0, 0.0]]);
        assert_eq!(quads.colors[0].domain, AttributeDomain::Corner);
        assert_eq!(
            quads.colors[0].values[3].map(f32::to_bits),
            [0.25_f32, 0.0, 0.0, -0.0].map(f32::to_bits)
        );
        for threads in [1, 2, 4] {
            let actual = importer
                .read_bytes_with(
                    "primvars.usda",
                    source.as_bytes(),
                    &with_pool(&serial, threads),
                )
                .unwrap();
            assert_eq!(actual, baseline);
            for (actual, expected) in actual.scene.meshes[0]
                .primitives
                .iter()
                .zip(&baseline.scene.meshes[0].primitives)
            {
                assert_eq!(projected_bits(actual), projected_bits(expected));
            }
        }
    }
}

#[test]
fn primvar_diagnostics_and_first_strict_error_match_serial() {
    let source = mesh_source(
        true,
        r#"
    texCoord2f[] primvars:badFirst = [(1, 2)] (interpolation = "vertex")
    texCoord2f[] primvars:badSecond = [(3, 4)] (interpolation = "uniform")
"#,
    );
    let importer = Importer::default().with_format(UsdImporter);
    let serial = ImportOptions::new().with_mode(ImportMode::Lenient);
    let parallel = with_pool(&serial, 4);
    let read = |options: &ImportOptions| {
        importer.read_bytes_with("invalid-primvars.usda", source.as_bytes(), options)
    };
    let baseline = read(&serial).unwrap();
    let actual = read(&parallel).unwrap();
    let [first, second] = actual.diagnostics.as_slice() else {
        panic!("expected two diagnostics, got {:?}", actual.diagnostics);
    };
    assert_eq!(first.code, "usd.primvar");
    assert_eq!(second.code, "usd.primvar");
    assert!(first.message.contains("primvars:badFirst"));
    assert!(second.message.contains("primvars:badSecond"));
    assert_eq!(actual, baseline);
    let serial_error = read(&serial.with_mode(ImportMode::Strict)).unwrap_err();
    let parallel_error = read(&parallel.with_mode(ImportMode::Strict)).unwrap_err();
    assert!(
        matches!(parallel_error.kind(), ImportErrorKind::InvalidData { message, .. }
        if message.contains("primvars:badFirst"))
    );
    assert_eq!(parallel_error.to_string(), serial_error.to_string());
    assert_eq!(parallel_error.location(), serial_error.location());
    assert_eq!(parallel_error.diagnostics(), serial_error.diagnostics());
}

#[test]
fn parallel_projection_keeps_the_serial_byte_budget_boundary() {
    struct MeteredUsd(Arc<AtomicU64>);

    impl FormatImporter for MeteredUsd {
        fn info(&self) -> FormatInfo {
            UsdImporter.info()
        }

        fn import(&self, context: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
            let scene = UsdImporter.import(context)?;
            self.0.store(context.budget().used(), Ordering::Relaxed);
            Ok(scene)
        }
    }

    let used = Arc::new(AtomicU64::new(0));
    let importer = Importer::default().with_format(MeteredUsd(used.clone()));
    let source = mesh_source(true, "");
    let read = |options: &ImportOptions| {
        importer.read_bytes_with("budget.usda", source.as_bytes(), options)
    };
    let serial = ImportOptions::new().with_mode(ImportMode::Strict);
    let baseline = read(&serial).unwrap();
    let exact = used.load(Ordering::Relaxed);
    let limits = |max_total_bytes| ImportLimits {
        max_total_bytes,
        ..*serial.limits()
    };
    let parallel = with_pool(&serial, 4);
    assert_eq!(
        read(&parallel.clone().with_limits(limits(exact))).unwrap(),
        baseline
    );
    assert_eq!(used.load(Ordering::Relaxed), exact);
    let under = limits(exact - 1);
    let expected = read(&serial.with_limits(under)).unwrap_err();
    let actual = read(&parallel.with_limits(under)).unwrap_err();
    let details = |error: &ImportError| match error.kind() {
        ImportErrorKind::LimitExceeded {
            resource,
            actual,
            maximum,
        } => (*resource, *actual, *maximum),
        _ => panic!("expected a structured byte limit error, got {error}"),
    };
    assert_eq!(details(&actual), details(&expected));
}
