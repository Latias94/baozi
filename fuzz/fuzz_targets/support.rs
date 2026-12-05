#![forbid(unsafe_code)]

use std::sync::OnceLock;

use baozi::{
    AssetDependency, AssetIo, AssetPath, CustomPropertiesOptions, ImportError, ImportLimits,
    ImportMode, ImportReport, Importer, MemoryAssetIo, Scene, SceneSummary,
    formats::{
        collada::ColladaImporter, fbx::FbxImporter, gltf::GltfImporter, obj::ObjImporter,
        ply::PlyImporter, stl::StlImporter, threemf::ThreeMfImporter, usd::UsdImporter,
    },
    import::{AssetHandle, FormatImporter, FormatRegistry, IoError, PathError},
};

#[path = "model_eval_support.rs"]
mod model_eval_support;

pub use model_eval_support::{fuzz_eval_audit_preview, fuzz_model_recipe_compile};

pub(crate) const MAX_INPUT_BYTES: usize = 16 * 1024;
pub(crate) const PARSER_LIMITS: ImportLimits = ImportLimits::new()
    .with_max_file_bytes(MAX_INPUT_BYTES as u64)
    .with_max_total_bytes(2 * MAX_INPUT_BYTES as u64)
    .with_max_files(4)
    .with_max_asset_observation_bytes((2 * MAX_INPUT_BYTES) as u64)
    .with_max_vertices(1_024)
    .with_max_indices(3_072)
    .with_max_meshes(32)
    .with_max_nodes(128)
    .with_max_depth(32)
    .with_max_image_bytes(MAX_INPUT_BYTES as u64)
    .with_max_custom_properties(128)
    .with_max_custom_property_bytes(8 * 1024)
    .with_max_diagnostics(16);

pub(crate) struct ImportWithDiscovery {
    pub(crate) report: Result<ImportReport, ImportError>,
    pub(crate) scenes: Result<Vec<SceneSummary>, ImportError>,
    pub(crate) dependencies: Result<Vec<AssetDependency>, ImportError>,
}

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
    let importer = for_mode(&IMPORTERS, GltfImporter::default(), mode);
    if data.starts_with(b"glTF") {
        importer.read_bytes("fuzz.glb", data)
    } else {
        read_with_sidecar(importer, "fuzz.gltf", "buffer.bin", data)
    }
}

pub fn read_3mf(data: &[u8], mode: ImportMode) -> Result<ImportReport, ImportError> {
    static IMPORTERS: OnceLock<[Importer; 2]> = OnceLock::new();
    let importers = IMPORTERS.get_or_init(|| {
        let limits = PARSER_LIMITS.with_max_files(5);
        [ImportMode::Lenient, ImportMode::Strict]
            .map(|mode| importer(ThreeMfImporter, limits).with_mode(mode))
    });
    importers[usize::from(mode == ImportMode::Strict)].read_bytes("fuzz.3mf", data)
}

pub fn read_fbx(data: &[u8], mode: ImportMode) -> Result<ImportReport, ImportError> {
    read_fbx_with_discovery(data, mode)?.report
}

pub(crate) fn read_fbx_with_discovery(
    data: &[u8],
    mode: ImportMode,
) -> Result<ImportWithDiscovery, ImportError> {
    static IMPORTERS: OnceLock<[Importer; 2]> = OnceLock::new();
    let importers = IMPORTERS.get_or_init(|| {
        let limits = PARSER_LIMITS.with_max_total_bytes(96 * 1024);
        [ImportMode::Lenient, ImportMode::Strict]
            .map(|mode| importer(FbxImporter, limits).with_mode(mode))
    });
    Ok(read_with_discovery(
        &importers[usize::from(mode == ImportMode::Strict)],
        "fuzz.fbx",
        FramedInput::parse(data, false)?,
    ))
}

pub fn read_collada(data: &[u8], mode: ImportMode) -> Result<ImportReport, ImportError> {
    read_collada_with_discovery(data, mode)?.report
}

pub(crate) fn read_collada_with_discovery(
    data: &[u8],
    mode: ImportMode,
) -> Result<ImportWithDiscovery, ImportError> {
    static IMPORTERS: OnceLock<[Importer; 2]> = OnceLock::new();
    let importers = IMPORTERS.get_or_init(|| {
        let limits = PARSER_LIMITS.with_max_total_bytes(96 * 1024);
        [ImportMode::Lenient, ImportMode::Strict]
            .map(|mode| importer(ColladaImporter, limits).with_mode(mode))
    });
    Ok(read_with_discovery(
        &importers[usize::from(mode == ImportMode::Strict)],
        "fuzz.dae",
        FramedInput::parse(data, false)?,
    ))
}

pub fn read_usd(data: &[u8], mode: ImportMode) -> Result<ImportReport, ImportError> {
    if let Some(frame) = data.strip_prefix(b"\xffBL") {
        return read_bundle(usd_importer(mode), frame);
    }
    read_usd_with_discovery(data, mode)?.report
}

fn usd_importer(mode: ImportMode) -> &'static Importer {
    static IMPORTERS: OnceLock<[Importer; 2]> = OnceLock::new();
    let importers = IMPORTERS.get_or_init(|| {
        let limits = PARSER_LIMITS
            .with_max_total_bytes(192 * 1024)
            .with_max_vertices(2048)
            .with_max_indices(6144);
        [ImportMode::Lenient, ImportMode::Strict]
            .map(|mode| importer(UsdImporter, limits).with_mode(mode))
    });
    &importers[usize::from(mode == ImportMode::Strict)]
}

pub(crate) fn read_usd_with_discovery(
    data: &[u8],
    mode: ImportMode,
) -> Result<ImportWithDiscovery, ImportError> {
    let input = FramedInput::parse(data, true)?;
    let name = if input.primary.starts_with(b"PK") {
        "fuzz.usdz"
    } else {
        "fuzz.usd"
    };
    Ok(read_with_discovery(usd_importer(mode), name, input))
}

pub(crate) fn read_bundle(
    importer: &Importer,
    mut data: &[u8],
) -> Result<ImportReport, ImportError> {
    ImportLimits::check_count("fuzz bundle bytes", data.len(), MAX_INPUT_BYTES)?;
    let mut assets = MemoryAssetIo::new();
    let mut primary = None;
    let mut count = 0;
    while !data.is_empty() {
        count += 1;
        ImportLimits::check_count("fuzz bundle file slots", count, 8)?;
        let (&length, tail) = data
            .split_first()
            .ok_or_else(|| ImportError::invalid_data("truncated bundle path length"))?;
        let (path, tail) = tail
            .split_at_checked(usize::from(length))
            .ok_or_else(|| ImportError::invalid_data("truncated bundle path"))?;
        let path = str::from_utf8(path)
            .map_err(|_| ImportError::invalid_data("invalid UTF-8 bundle path"))?;
        let path = AssetPath::new(path)?;
        if !within_root(&path) || assets.open(&path).is_ok() {
            return Err(ImportError::invalid_data(
                "fuzz bundle path is outside root or duplicated",
            ));
        }
        let (file, rest) = take_payload(tail, "fuzz bundle file")?;
        primary.get_or_insert_with(|| path.clone());
        assets.insert(path, file);
        data = rest;
    }
    let primary = primary.ok_or_else(|| ImportError::invalid_data("empty fuzz bundle"))?;
    importer.read_asset(&assets, &primary)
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReferencePolicy {
    Memory,
    Deny,
    SameRoot,
}

struct FramedInput<'a> {
    primary: &'a [u8],
    texture: Option<&'a [u8]>,
    layer: Option<&'a [u8]>,
    policy: ReferencePolicy,
    capture_custom: bool,
}

impl<'a> FramedInput<'a> {
    fn parse(data: &'a [u8], has_layer_slot: bool) -> Result<Self, ImportError> {
        ImportLimits::check_count("fuzz input bytes", data.len(), MAX_INPUT_BYTES)?;
        let mut input = Self {
            primary: data,
            texture: None,
            layer: None,
            policy: ReferencePolicy::Memory,
            capture_custom: false,
        };

        if let Some(frame) = data.strip_prefix(b"\xffBS") {
            let (&flags, frame) = frame
                .split_first()
                .ok_or_else(|| ImportError::invalid_data("truncated fuzz sidecar flags"))?;
            input.policy = match flags & 3 {
                0 => ReferencePolicy::Memory,
                1 => ReferencePolicy::Deny,
                _ => ReferencePolicy::SameRoot,
            };
            input.capture_custom = flags & 4 != 0;
            let (primary, tail) = take_payload(frame, "fuzz sidecar primary")?;
            input.primary = primary;
            let texture = if has_layer_slot {
                let (layer, texture) = take_payload(tail, "fuzz sidecar layer")?;
                input.layer = (!layer.is_empty()).then_some(layer);
                texture
            } else {
                tail
            };
            input.texture = (!texture.is_empty()).then_some(texture);
        } else if !has_layer_slot && let Some(frame) = data.strip_prefix(b"\xffBZ") {
            let (primary, texture) = take_payload(frame, "fuzz texture frame")?;
            input.primary = primary;
            input.texture = Some(texture);
        }
        Ok(input)
    }
}

fn take_payload<'a>(data: &'a [u8], resource: &str) -> Result<(&'a [u8], &'a [u8]), ImportError> {
    let (length, tail) = data
        .split_first_chunk::<2>()
        .ok_or_else(|| ImportError::invalid_data(format!("truncated {resource} length")))?;
    tail.split_at_checked(usize::from(u16::from_le_bytes(*length)))
        .ok_or_else(|| ImportError::invalid_data(format!("truncated {resource} payload")))
}

struct PolicyIo<'a> {
    assets: MemoryAssetIo,
    primary: &'a AssetPath,
    policy: ReferencePolicy,
}

impl AssetIo for PolicyIo<'_> {
    fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
        if self.policy == ReferencePolicy::Deny && path != self.primary {
            return Err(IoError::ExternalDenied);
        }
        self.assets.open(path)
    }

    fn resolve(&self, origin: &AssetPath, reference: &str) -> Result<AssetPath, IoError> {
        if self.policy == ReferencePolicy::Deny {
            return Err(IoError::ExternalDenied);
        }
        let resolved = self.assets.resolve(origin, reference);
        if self.policy == ReferencePolicy::SameRoot {
            match resolved {
                Err(IoError::Path(PathError::Escape)) => return Err(IoError::OutsideRoot),
                Ok(ref path) if !within_root(path) => return Err(IoError::OutsideRoot),
                _ => {}
            }
        }
        resolved
    }
}

fn within_root(path: &AssetPath) -> bool {
    !path.as_str().starts_with('/') && !path.as_str().contains(':')
}

fn read_with_discovery(
    importer: &Importer,
    name: &str,
    input: FramedInput<'_>,
) -> ImportWithDiscovery {
    let path = AssetPath::new(name).expect("valid fuzz asset path");
    let mut assets = MemoryAssetIo::new();
    assets.insert(path.clone(), input.primary);
    for (name, bytes) in [
        ("textures/pixel.png", input.texture),
        ("parts/panel.usda", input.layer),
    ] {
        if let Some(bytes) = bytes {
            assets.insert(
                AssetPath::new(name).expect("valid fuzz sidecar path"),
                bytes,
            );
        }
    }
    let io = PolicyIo {
        assets,
        primary: &path,
        policy: input.policy,
    };

    // Each discovery attempt has its own result and budget.
    let result = ImportWithDiscovery {
        scenes: importer.list_scenes_asset(&io, &path),
        dependencies: importer.list_dependencies_asset(&io, &path),
        report: if input.capture_custom {
            let options = importer
                .options()
                .clone()
                .with_option(CustomPropertiesOptions::CaptureAll);
            importer.read_asset_with(&io, &path, &options)
        } else {
            importer.read_asset(&io, &path)
        },
    };
    if let Ok(scenes) = &result.scenes {
        assert!(
            scenes
                .iter()
                .enumerate()
                .all(|(index, scene)| scene.index == index)
        );
        assert!(
            scenes
                .iter()
                .filter(|scene| scene.is_default)
                .nth(1)
                .is_none()
        );
    }
    if input.policy != ReferencePolicy::Memory
        && let Ok(dependencies) = &result.dependencies
    {
        for path in dependencies
            .iter()
            .filter_map(|entry| entry.resolved.as_ref())
        {
            assert!(input.policy == ReferencePolicy::SameRoot && within_root(path));
        }
    }
    if let Ok(report) = &result.report {
        assert_eq!(report.loaded_assets().next(), Some(&path));
        if input.policy == ReferencePolicy::Deny {
            assert_eq!(report.loaded_assets().count(), 1);
        }
    }
    result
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
    if scene
        .vrm
        .as_deref()
        .is_some_and(|vrm| vrm.spring_bone.is_some())
        && let Ok(mut pose) = baozi::eval::ScenePose::from_rest(scene)
        && let Ok(mut solver) = baozi::eval::VrmSpringBoneSolver::new(scene, &pose)
    {
        let _ = solver.step(scene, &mut pose, 1.0 / 60.0);
        let _ = solver.reset(scene, &pose);
    }
}

#[cfg(test)]
pub(crate) fn assert_loaded_assets(report: &ImportReport, expected: &[&str]) {
    let paths: Vec<_> = report.loaded_assets().map(AssetPath::as_str).collect();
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
