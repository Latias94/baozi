use std::sync::OnceLock;

use baozi::{
    AssetDependency, AssetPath, ImportError, ImportLimits, ImportMode, ImportReport, Importer,
    MemoryAssetIo, Scene, SceneSummary,
    formats::{
        collada::ColladaImporter, fbx::FbxImporter, gltf::GltfImporter, obj::ObjImporter,
        ply::PlyImporter, stl::StlImporter, threemf::ThreeMfImporter, usd::UsdImporter,
    },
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

pub(crate) type ImportWithDiscovery = (
    ImportReport,
    Result<Vec<SceneSummary>, ImportError>,
    Result<Vec<AssetDependency>, ImportError>,
);

pub(crate) fn importer(format: impl FormatImporter, limits: ImportLimits) -> Importer {
    let mut importer = Importer::new(FormatRegistry::new()).with_limits(limits);
    importer
        .register(format)
        .expect("register one fuzz importer");
    importer
}

fn for_mode(
    importers: &OnceLock<[Importer; 2]>,
    format: impl FormatImporter + Copy,
    mode: ImportMode,
) -> &Importer {
    let importers = importers.get_or_init(|| {
        [ImportMode::Lenient, ImportMode::Strict]
            .map(|mode| importer(format, PARSER_LIMITS).with_mode(mode))
    });
    &importers[usize::from(mode == ImportMode::Strict)]
}

pub fn read_stl(data: &[u8], mode: ImportMode) -> Result<ImportReport, ImportError> {
    static IMPORTERS: OnceLock<[Importer; 2]> = OnceLock::new();
    for_mode(&IMPORTERS, StlImporter, mode).read_bytes("fuzz.stl", data)
}

pub fn read_ply(data: &[u8], mode: ImportMode) -> Result<ImportReport, ImportError> {
    static IMPORTERS: OnceLock<[Importer; 2]> = OnceLock::new();
    for_mode(&IMPORTERS, PlyImporter, mode).read_bytes("fuzz.ply", data)
}

pub fn read_obj(data: &[u8], mode: ImportMode) -> Result<ImportReport, ImportError> {
    static IMPORTERS: OnceLock<[Importer; 2]> = OnceLock::new();
    read_with_sidecar(
        for_mode(&IMPORTERS, ObjImporter, mode),
        "fuzz.obj",
        "fuzz.mtl",
        data,
    )
}

pub fn read_gltf(data: &[u8], mode: ImportMode) -> Result<ImportReport, ImportError> {
    static IMPORTERS: OnceLock<[Importer; 2]> = OnceLock::new();
    let importer = for_mode(&IMPORTERS, GltfImporter, mode);
    if data.starts_with(b"glTF") {
        importer.read_bytes("fuzz.glb", data)
    } else {
        read_with_sidecar(importer, "fuzz.gltf", "buffer.bin", data)
    }
}

pub fn read_3mf(data: &[u8], mode: ImportMode) -> Result<ImportReport, ImportError> {
    static IMPORTERS: OnceLock<[Importer; 2]> = OnceLock::new();
    let importers = IMPORTERS.get_or_init(|| {
        let limits = ImportLimits {
            max_files: 5,
            ..PARSER_LIMITS
        };
        [ImportMode::Lenient, ImportMode::Strict]
            .map(|mode| importer(ThreeMfImporter, limits).with_mode(mode))
    });
    importers[usize::from(mode == ImportMode::Strict)].read_bytes("fuzz.3mf", data)
}

pub fn read_fbx(data: &[u8], mode: ImportMode) -> Result<ImportReport, ImportError> {
    read_fbx_with_discovery(data, mode).map(|(report, _, _)| report)
}

pub(crate) fn read_fbx_with_discovery(
    data: &[u8],
    mode: ImportMode,
) -> Result<ImportWithDiscovery, ImportError> {
    static IMPORTERS: OnceLock<[Importer; 2]> = OnceLock::new();
    read_with_texture(for_mode(&IMPORTERS, FbxImporter, mode), "fuzz.fbx", data)
}

pub fn read_collada(data: &[u8], mode: ImportMode) -> Result<ImportReport, ImportError> {
    read_collada_with_discovery(data, mode).map(|(report, _, _)| report)
}

pub(crate) fn read_collada_with_discovery(
    data: &[u8],
    mode: ImportMode,
) -> Result<ImportWithDiscovery, ImportError> {
    static IMPORTERS: OnceLock<[Importer; 2]> = OnceLock::new();
    let importers = IMPORTERS.get_or_init(|| {
        let limits = ImportLimits {
            max_total_bytes: 96 * 1024,
            ..PARSER_LIMITS
        };
        [ImportMode::Lenient, ImportMode::Strict]
            .map(|mode| importer(ColladaImporter, limits).with_mode(mode))
    });
    read_with_texture(
        &importers[usize::from(mode == ImportMode::Strict)],
        "fuzz.dae",
        data,
    )
}

pub fn read_usd(data: &[u8], mode: ImportMode) -> Result<ImportReport, ImportError> {
    static IMPORTERS: OnceLock<[Importer; 2]> = OnceLock::new();
    let importers = IMPORTERS.get_or_init(|| {
        let limits = ImportLimits {
            max_total_bytes: 192 * 1024,
            ..PARSER_LIMITS
        };
        [ImportMode::Lenient, ImportMode::Strict]
            .map(|mode| importer(UsdImporter, limits).with_mode(mode))
    });
    let name = if data.starts_with(b"PK") {
        "fuzz.usdz"
    } else {
        "fuzz.usd"
    };
    importers[usize::from(mode == ImportMode::Strict)].read_bytes(name, data)
}

/// Wraps a raw model XML input in the minimal 3MF package used by the fuzzer.
#[cfg(any(test, feature = "fuzzing"))]
pub fn package_xml(xml: &[u8]) -> Vec<u8> {
    use std::io::Write as _;

    const RELATIONSHIPS: &[u8] = br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel" Target="/3D/3dmodel.model"/></Relationships>"#;
    const CONTENT_TYPES: &[u8] = br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/></Types>"#;

    let mut archive = rawzip::ZipArchiveWriter::new(Vec::new());
    for (path, bytes) in [
        ("_rels/.rels", RELATIONSHIPS),
        ("3D/3dmodel.model", xml),
        ("[Content_Types].xml", CONTENT_TYPES),
    ] {
        let (mut entry, config) = archive.new_file(path).start().unwrap();
        let mut data = config.wrap(&mut entry);
        data.write_all(bytes).unwrap();
        let descriptor = data.finish().unwrap().1;
        entry.finish(descriptor).unwrap();
    }
    archive.finish().unwrap()
}

/// Runs both parser modes and checks that Lenient accepts every Strict success.
pub fn check_modes(
    data: &[u8],
    read: impl Fn(&[u8], ImportMode) -> Result<ImportReport, ImportError>,
) {
    let strict = read(data, ImportMode::Strict);
    let lenient = read(data, ImportMode::Lenient);
    if let Ok(report) = strict {
        assert_scene_reads(&report.scene);
        assert!(
            lenient.is_ok(),
            "Strict {} import accepted an input rejected by Lenient: {:?}",
            report.format.id,
            lenient.err()
        );
    }
    if let Ok(report) = lenient {
        assert_scene_reads(&report.scene);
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
    io.insert(path.clone(), parts.next().unwrap_or_default());
    if let Some(sidecar) = parts.next() {
        let path = AssetPath::new(sidecar_name).expect("valid fuzz sidecar path");
        io.insert(path, sidecar);
    }
    importer.read_asset(&io, &path)
}

fn read_with_texture(
    importer: &Importer,
    name: &str,
    data: &[u8],
) -> Result<ImportWithDiscovery, ImportError> {
    ImportLimits::check_count("fuzz input bytes", data.len(), MAX_INPUT_BYTES)?;
    // The marker cannot start UTF-8 text or a raw FBX binary header.
    let (primary, sidecar) = if let Some(frame) = data.strip_prefix(b"\xffBZ") {
        let (length, payload) = frame
            .split_first_chunk::<2>()
            .ok_or_else(|| ImportError::invalid_data("truncated fuzz texture frame header"))?;
        let (primary, sidecar) = payload
            .split_at_checked(usize::from(u16::from_le_bytes(*length)))
            .ok_or_else(|| ImportError::invalid_data("truncated primary in fuzz texture frame"))?;
        (primary, Some(sidecar))
    } else {
        (data, None)
    };

    let path = AssetPath::new(name).expect("valid fuzz asset path");
    let mut io = MemoryAssetIo::new();
    io.insert(path.clone(), primary);
    if let Some(sidecar) = sidecar {
        let path = AssetPath::new("textures/pixel.png").expect("valid fuzz texture path");
        io.insert(path, sidecar);
    }

    // Each discovery attempt has its own result and budget.
    let scenes = importer.list_scenes_asset(&io, &path);
    let dependencies = importer.list_dependencies_asset(&io, &path);
    let report = importer.read_asset(&io, &path)?;
    Ok((report, scenes, dependencies))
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
