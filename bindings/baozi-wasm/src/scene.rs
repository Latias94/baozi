use baozi::eval::{BakeOptions, SceneEvaluator, ScenePose};
use baozi::import::{AssetPath, MemoryAssetIo};
use baozi::postprocess::PostProcessDiagnostic;
use baozi::scene::{AnimationClipId, LogicalMesh, Primitive};
use baozi::{ImportError, ImportLimits, ImportReport, Importer, PassContext, Pipeline, Scene};

use crate::error::Failure;
use crate::options::LoadOptions;

pub(crate) struct SceneState {
    pub scene: Scene,
    pub limits: ImportLimits,
}

pub(crate) fn check_input(bytes: u64, limits: ImportLimits) -> Result<(), Failure> {
    ImportLimits::check_count("files", 1, limits.max_files).map_err(Failure::from)?;
    ImportLimits::check_bytes(
        "input bytes",
        bytes,
        limits.max_file_bytes.min(limits.max_total_bytes),
    )
    .map_err(Failure::from)
}

pub(crate) fn load(
    name: &str,
    bytes: Vec<u8>,
    options: LoadOptions,
    limits: ImportLimits,
) -> Result<ImportReport, Failure> {
    check_input(bytes.len() as u64, limits)?;
    importer(options, limits)
        .read_shared_bytes(name, bytes.into())
        .map_err(Into::into)
}

pub(crate) trait InputBytes {
    fn byte_len(&self) -> usize;
    fn copy_into(&self, output: &mut [u8]) -> Result<(), Failure>;
}

pub(crate) fn copy_input(input: &impl InputBytes, length: usize) -> Result<Vec<u8>, Failure> {
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(length)
        .map_err(|_| allocation("input bytes", length))?;
    bytes.resize(length, 0);
    input.copy_into(&mut bytes)?;
    Ok(bytes)
}

pub(crate) fn load_bundle<T: InputBytes>(
    primary: &str,
    paths: Vec<String>,
    payloads: impl ExactSizeIterator<Item = Result<T, Failure>>,
    options: LoadOptions,
    limits: ImportLimits,
) -> Result<ImportReport, Failure> {
    if paths.len() != payloads.len() {
        return Err(Failure::options(
            "bundle paths and payloads must have the same length",
        ));
    }
    ImportLimits::check_count("files", paths.len(), limits.max_files)?;
    let primary_path = bundle_path(primary)?;
    let mut io = MemoryAssetIo::new();
    let mut total_bytes = 0u64;
    for (path, payload) in paths.into_iter().zip(payloads) {
        let path = bundle_path(&path)?;
        if io.get(&path).is_some() {
            return Err(Failure::new(
                "import",
                "import.path",
                format!("duplicate bundle path {path}"),
            ));
        }
        let payload = payload?;
        let length = payload.byte_len();
        ImportLimits::check_bytes("file bytes", length as u64, limits.max_file_bytes)?;
        total_bytes = total_bytes.checked_add(length as u64).ok_or_else(|| {
            Failure::new(
                "limitExceeded",
                "import.limit_exceeded",
                "bundle byte count overflowed",
            )
        })?;
        ImportLimits::check_bytes("total input bytes", total_bytes, limits.max_total_bytes)?;
        io.insert(path, copy_input(&payload, length)?);
    }
    if io.get(&primary_path).is_none() {
        return Err(Failure::new(
            "import",
            "import.path",
            format!("primary asset {primary_path} is missing from the bundle"),
        ));
    }
    let importer = importer(options, limits);
    importer
        .read_asset_with(&io, &primary_path, importer.options())
        .map_err(Into::into)
}

pub(crate) fn bundle_path(path: &str) -> Result<AssetPath, Failure> {
    AssetPath::new(path).map_err(|error| {
        Failure::new(
            "import",
            "import.path",
            format!("invalid bundle path {path:?}: {error}"),
        )
    })
}

fn importer(options: LoadOptions, limits: ImportLimits) -> Importer {
    let mut importer = Importer::default()
        .with_mode(options.mode.into())
        .with_limits(limits);
    if let Some(pipeline) = options.pipeline.pipeline() {
        importer = importer.with_postprocess(pipeline);
    }
    options.on_progress.importer(importer)
}

impl SceneState {
    pub fn mesh(&self, mesh: f64) -> Result<&LogicalMesh, Failure> {
        self.scene
            .meshes
            .get(index("mesh", mesh)?)
            .ok_or_else(|| Failure::index("mesh", mesh))
    }

    pub fn primitive(&self, mesh: f64, primitive: f64) -> Result<&Primitive, Failure> {
        self.mesh(mesh)?
            .primitives
            .get(index("primitive", primitive)?)
            .ok_or_else(|| Failure::index("primitive", primitive))
    }

    pub fn condition(&mut self, pipeline: Pipeline) -> Result<Vec<PostProcessDiagnostic>, Failure> {
        let mut scene = self.scene.clone();
        let mut context = PassContext::new().with_max_diagnostics(self.limits.max_diagnostics);
        let result = pipeline.run_with(&mut scene, &mut context);
        let rows = context.into_diagnostics();
        let result = result
            .map_err(Failure::from)
            .and_then(|()| self.limits.validate_scene(&scene).map_err(Failure::from));
        if let Err(error) = result {
            return Err(error.with_postprocess_diagnostics(rows));
        }
        self.scene = scene;
        Ok(rows)
    }

    pub fn bake(&self, clip: f64, time_seconds: f64) -> Result<Self, Failure> {
        let index = index("animation clip", clip)?;
        let clip = AnimationClipId::try_from(index)
            .ok()
            .filter(|_| index < self.scene.animations.len())
            .ok_or_else(|| Failure::index("animation clip", clip))?;

        let evaluator = SceneEvaluator::with_vrm_constraints(&self.scene)?;
        let mut pose = ScenePose::default();
        evaluator.evaluate_clip(&self.scene, clip, time_seconds, &mut pose)?;
        let mut options = BakeOptions::default();
        options.max_meshes = self.limits.max_meshes;
        options.max_vertices = self.limits.max_vertices;
        options.max_indices = self.limits.max_indices;
        let scene = evaluator.bake_pose_with(&self.scene, &pose, &options)?;
        self.limits.validate_scene(&scene)?;
        Ok(Self {
            scene,
            limits: self.limits,
        })
    }

    // Bounds and fitting visit the geometry of each placement, which can exceed the size
    // of the stored mesh arena when a file authors many instances of the same mesh.
    pub fn check_placement_work(&self, bake_geometry: bool) -> Result<(), Failure> {
        let mesh_count = self.scene.meshes.len();
        let mut placements_by_mesh = Vec::<Option<usize>>::new();
        placements_by_mesh
            .try_reserve_exact(mesh_count)
            .map_err(|_| allocation("mesh placement counts", mesh_count))?;
        placements_by_mesh.resize(mesh_count, None);
        for instance in &self.scene.mesh_instances {
            let placements = instance.instance_transforms.as_ref().map_or(1, Vec::len);
            let count = placements_by_mesh
                .get_mut(instance.mesh.index())
                .ok_or_else(|| {
                    Failure::new(
                        "validation",
                        "scene.validation",
                        "mesh placement references a missing mesh",
                    )
                })?;
            *count = Some(count.unwrap_or_default().saturating_add(placements));
        }

        let mut placed_meshes = 0usize;
        let mut vertices = 0usize;
        let mut indices = 0usize;
        for (mesh, placements) in self.scene.meshes.iter().zip(placements_by_mesh) {
            let placements = placements.unwrap_or(1);
            if bake_geometry {
                placed_meshes = placed_meshes.saturating_add(placements);
                ImportLimits::check_count("placed meshes", placed_meshes, self.limits.max_meshes)?;
            }
            for primitive in &mesh.primitives {
                vertices =
                    vertices.saturating_add(primitive.positions.len().saturating_mul(placements));
                if bake_geometry {
                    let corners = primitive.indices.as_ref().map_or(0, Vec::len);
                    indices = indices.saturating_add(corners.saturating_mul(placements));
                }
            }
            ImportLimits::check_count("placed vertices", vertices, self.limits.max_vertices)?;
            ImportLimits::check_count("placed indices", indices, self.limits.max_indices)?;
        }
        Ok(())
    }
}

pub(crate) fn index(label: &str, value: f64) -> Result<usize, Failure> {
    if (0.0..=f64::from(u32::MAX)).contains(&value) && value.fract() == 0.0 {
        Ok(value as usize)
    } else {
        Err(Failure::index(label, value))
    }
}

pub(crate) fn allocation(resource: &'static str, elements: usize) -> Failure {
    Failure::from(ImportError::allocation(resource, elements))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use baozi::postprocess::NormalizeScene;
    use baozi::scene::{AuthoredTransform, MeshId};

    use super::*;

    const OBJ: &[u8] = include_bytes!("../../../fuzz/corpus/obj_import/triangle.obj");
    const BVH: &[u8] = include_bytes!("../../../fuzz/corpus/bvh_import/motion.bvh");
    const TEXTURED_ROBOT: [(&str, &[u8]); 4] = [
        (
            "meshes/part.obj",
            include_bytes!("../../../web/demo/app/public/samples/textured-robot/meshes/part.obj"),
        ),
        (
            "meshes/part.mtl",
            include_bytes!("../../../web/demo/app/public/samples/textured-robot/meshes/part.mtl"),
        ),
        (
            "meshes/textures/albedo.png",
            include_bytes!(
                "../../../web/demo/app/public/samples/textured-robot/meshes/textures/albedo.png"
            ),
        ),
        (
            "robot.urdf",
            include_bytes!("../../../web/demo/app/public/samples/textured-robot/robot.urdf"),
        ),
    ];

    struct TestInput<'a> {
        bytes: &'a [u8],
        copies: &'a Cell<usize>,
    }

    impl InputBytes for TestInput<'_> {
        fn byte_len(&self) -> usize {
            self.bytes.len()
        }

        fn copy_into(&self, output: &mut [u8]) -> Result<(), Failure> {
            self.copies.set(self.copies.get() + 1);
            output.copy_from_slice(self.bytes);
            Ok(())
        }
    }

    fn import_bundle(
        primary: &str,
        files: &[(&str, &[u8])],
        limits: ImportLimits,
        copies: &Cell<usize>,
    ) -> Result<ImportReport, Failure> {
        let paths = files.iter().map(|&(path, _)| path.to_owned()).collect();
        let payloads = files
            .iter()
            .map(|&(_, bytes)| Ok(TestInput { bytes, copies }));
        let options = LoadOptions {
            mode: crate::options::Mode::Strict,
            ..LoadOptions::default()
        };
        load_bundle(primary, paths, payloads, options, limits)
    }

    fn imported(name: &str, bytes: &[u8]) -> SceneState {
        let options = LoadOptions::default();
        let limits = options.limits.into();
        let scene = load(name, bytes.to_vec(), options, limits)
            .unwrap()
            .into_scene();
        SceneState { scene, limits }
    }

    #[test]
    fn browser_import_limits_apply_before_and_during_decode() {
        let options = LoadOptions::default();
        let limits = ImportLimits::from(options.limits);
        assert_eq!(limits.max_file_bytes, 32 * 1024 * 1024);
        assert!(check_input(limits.max_file_bytes + 1, limits).is_err());
        assert!(check_input(1, limits.with_max_files(0)).is_err());
        assert!(
            load(
                "triangle.obj",
                OBJ.to_vec(),
                options,
                limits.with_max_vertices(2)
            )
            .is_err()
        );
    }

    #[test]
    fn bundle_byte_limits_apply_before_the_offending_payload_is_copied() {
        let files = [("triangle.obj", OBJ), ("unused.bin", b"x".as_slice())];
        let limits = ImportLimits::default();
        for (limits, copied, message) in [
            (limits.with_max_files(1), 0, "files limit exceeded"),
            (
                limits.with_max_file_bytes(OBJ.len() as u64 - 1),
                0,
                "file bytes limit exceeded",
            ),
            (
                limits.with_max_total_bytes(OBJ.len() as u64),
                1,
                "total input bytes limit exceeded",
            ),
        ] {
            let copies = Cell::new(0);
            let error = import_bundle("triangle.obj", &files, limits, &copies).unwrap_err();
            assert!(error.message().contains(message), "{error:?}");
            assert_eq!(copies.get(), copied);
        }
    }

    #[test]
    fn bundle_paths_and_payload_lengths_are_checked() {
        let options = LoadOptions::default();
        let limits = options.limits.into();
        let error = load_bundle(
            "triangle.obj",
            vec!["triangle.obj".into()],
            std::iter::empty::<Result<TestInput<'_>, Failure>>(),
            options,
            limits,
        )
        .unwrap_err();
        assert!(error.message().contains("same length"));
        for (primary, files, expected_error, expected_copies) in [
            (
                "triangle.obj",
                [("triangle.obj", OBJ), ("./triangle.obj", OBJ)],
                "duplicate bundle path",
                1,
            ),
            (
                "triangle.obj",
                [("triangle.obj", OBJ), ("../sidecar", OBJ)],
                "invalid bundle path",
                1,
            ),
            (
                "missing.obj",
                [("triangle.obj", OBJ), ("unused.bin", OBJ)],
                "missing from the bundle",
                2,
            ),
        ] {
            let copies = Cell::new(0);
            let error = import_bundle(primary, &files, limits, &copies).unwrap_err();
            assert!(error.message().contains(expected_error), "{error:?}");
            assert_eq!(copies.get(), expected_copies);
        }
    }

    #[test]
    fn bundle_import_preserves_textured_obj_and_nested_urdf_sidecars() {
        let limits = ImportLimits::from(LoadOptions::default().limits);
        for (primary, format, files) in [
            ("./meshes/part.obj", "obj", &TEXTURED_ROBOT[..3]),
            ("robot.urdf", "urdf", &TEXTURED_ROBOT[..]),
        ] {
            let copies = Cell::new(0);
            let report = import_bundle(primary, files, limits, &copies).unwrap();
            assert_eq!(copies.get(), files.len());
            assert_eq!(report.format.id, format);
            assert_eq!(report.scene.meshes.len(), 1);
            assert_eq!(report.scene.materials.len(), 1);
            assert_eq!(report.scene.images.len(), 1);
            let mut loaded: Vec<_> = report.loaded_assets().map(AssetPath::as_str).collect();
            loaded.sort_unstable();
            let mut expected: Vec<_> = files.iter().map(|&(path, _)| path).collect();
            expected.sort_unstable();
            assert_eq!(loaded, expected);
        }
    }

    #[test]
    fn rejected_conditioning_preserves_the_previous_scene() {
        let mut state = imported("triangle.obj", OBJ);
        let previous = state.scene.clone();
        let pipeline = Pipeline::new()
            .with_normalization(NormalizeScene::center().with_target_extent(f32::NAN));
        assert!(state.condition(pipeline).is_err());
        assert_eq!(state.scene, previous);
        state
            .condition(Pipeline::new().with_normalization(NormalizeScene::unit_box()))
            .unwrap();
        assert!(state.scene.compute_bounds().unwrap().center().length() < 1e-6);
    }

    #[test]
    fn baking_returns_a_static_scene_and_preserves_the_clip() {
        let state = imported("motion.bvh", BVH);
        assert_eq!(state.scene.animations.len(), 1);
        assert!(state.bake(0.0, 0.0).unwrap().scene.animations.is_empty());
        assert_eq!(state.scene.animations.len(), 1);
        assert!(state.bake(0.5, 0.0).is_err());
        assert!(state.bake(0.0, f64::INFINITY).is_err());
    }

    #[test]
    fn placement_limits_count_meshes_only_when_expanding_geometry() {
        let mut state = imported("triangle.obj", OBJ);
        assert_eq!(state.scene.mesh_instances.len(), 1);
        state.limits = state.limits.with_max_meshes(1);
        let instance = &mut state.scene.mesh_instances[0];
        instance.instance_transforms = Some(vec![AuthoredTransform::default(); 2]);
        assert!(state.check_placement_work(false).is_ok());
        assert!(state.check_placement_work(true).is_err());

        state.scene.mesh_instances[0].instance_transforms = Some(Vec::new());
        assert!(state.check_placement_work(true).is_ok());
        state.scene.mesh_instances[0].mesh = MeshId(u32::MAX);
        assert!(state.check_placement_work(true).is_err());
    }
}
