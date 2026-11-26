use std::sync::{Arc, OnceLock};

use baozi::{
    AssetPath, ImportError, ImportLimits, ImportReport, Importer, MemoryAssetIo, Scene,
    formats::{gltf::GltfImporter, obj::ObjImporter, ply::PlyImporter, stl::StlImporter},
    import::{FormatImporter, FormatRegistry},
};

const MAX_INPUT_BYTES: usize = 16 * 1024;
pub(crate) const PARSER_LIMITS: ImportLimits = ImportLimits {
    max_file_bytes: MAX_INPUT_BYTES as u64,
    max_total_bytes: 2 * MAX_INPUT_BYTES as u64,
    max_files: 4,
    max_vertices: 1_024,
    max_indices: 3_072,
    max_meshes: 32,
    max_nodes: 128,
    max_depth: 32,
    max_image_bytes: MAX_INPUT_BYTES as u64,
    max_diagnostics: 16,
};

pub(crate) fn importer(format: impl FormatImporter, limits: ImportLimits) -> Importer {
    let mut importer = Importer::new(FormatRegistry::new()).with_limits(limits);
    importer
        .register(format)
        .expect("register one fuzz importer");
    importer
}

pub fn read_stl(data: &[u8]) -> Result<ImportReport, ImportError> {
    static IMPORTER: OnceLock<Importer> = OnceLock::new();
    IMPORTER
        .get_or_init(|| importer(StlImporter, PARSER_LIMITS))
        .read_bytes("fuzz.stl", data)
}

pub fn read_ply(data: &[u8]) -> Result<ImportReport, ImportError> {
    static IMPORTER: OnceLock<Importer> = OnceLock::new();
    IMPORTER
        .get_or_init(|| importer(PlyImporter, PARSER_LIMITS))
        .read_bytes("fuzz.ply", data)
}

pub fn read_obj(data: &[u8]) -> Result<ImportReport, ImportError> {
    static IMPORTER: OnceLock<Importer> = OnceLock::new();
    read_with_sidecar(
        IMPORTER.get_or_init(|| importer(ObjImporter, PARSER_LIMITS)),
        "fuzz.obj",
        "fuzz.mtl",
        data,
    )
}

pub fn read_gltf(data: &[u8]) -> Result<ImportReport, ImportError> {
    static IMPORTER: OnceLock<Importer> = OnceLock::new();
    let importer = IMPORTER.get_or_init(|| importer(GltfImporter, PARSER_LIMITS));
    if data.starts_with(b"glTF") {
        importer.read_bytes("fuzz.glb", data)
    } else {
        read_with_sidecar(importer, "fuzz.gltf", "buffer.bin", data)
    }
}

pub(crate) fn read_with_sidecar(
    importer: &Importer,
    name: &str,
    sidecar_name: &str,
    data: &[u8],
) -> Result<ImportReport, ImportError> {
    ImportLimits::check_count("fuzz input bytes", data.len(), MAX_INPUT_BYTES)?;
    let mut parts = data.splitn(2, |&byte| byte == 0);
    let path = AssetPath::new(name).expect("valid fuzz asset path");
    let mut io = MemoryAssetIo::new();
    io.insert(path.clone(), Arc::from(parts.next().unwrap_or_default()));
    if let Some(sidecar) = parts.next() {
        let path = AssetPath::new(sidecar_name).expect("valid fuzz sidecar path");
        io.insert(path, Arc::from(sidecar));
    }
    importer.read_asset(&io, &path)
}

/// Exercise indexed and unindexed geometry reads with fixed traversal bounds.
pub fn assert_scene_reads(scene: &Scene) {
    const SAMPLES: usize = 16;
    for primitive in scene
        .meshes
        .iter()
        .flat_map(|mesh| &mesh.primitives)
        .take(SAMPLES)
    {
        if let Some(normals) = &primitive.normals {
            assert_eq!(normals.values.len(), primitive.domain_len(normals.domain));
        }
        let corners = primitive.corner_count();
        let stride = corners.div_ceil(SAMPLES).max(1);
        for corner in (0..corners).step_by(stride) {
            let vertex = primitive.vertex_index(corner);
            assert!(vertex < primitive.positions.len());
            assert!(
                primitive
                    .positions
                    .get_f64(vertex)
                    .into_iter()
                    .all(f64::is_finite)
            );
            if let Some(rows) = &primitive.influences {
                let (joints, weights) = rows.row(vertex).expect("valid vertex influence row");
                assert_eq!(joints.len(), weights.len());
            }
        }
    }
    for &root in scene.roots.iter().take(SAMPLES) {
        assert!(scene.node(root).is_some_and(|node| node.parent.is_none()));
    }
    for instance in scene.mesh_instances.iter().take(SAMPLES) {
        assert!(scene.node(instance.node).is_some());
        assert!(scene.mesh(instance.mesh).is_some());
    }
}

#[cfg(test)]
pub(crate) fn assert_loaded_assets(report: &ImportReport, expected: &[&str]) {
    let paths: Vec<_> = report.loaded_assets.iter().map(AssetPath::as_str).collect();
    assert_eq!(paths.as_slice(), expected);
}

#[cfg(test)]
pub(crate) fn only_primitive(scene: &Scene) -> &baozi::scene::Primitive {
    assert_scene_reads(scene);
    let [mesh] = scene.meshes.as_slice() else {
        panic!("expected one mesh");
    };
    let [primitive] = mesh.primitives.as_slice() else {
        panic!("expected one primitive");
    };
    primitive
}
