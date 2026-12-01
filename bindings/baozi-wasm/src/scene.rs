use baozi::eval::{BakeOptions, SceneEvaluator, ScenePose};
use baozi::postprocess::PostProcessDiagnostic;
use baozi::scene::{AnimationClipId, Primitive};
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
    let mut importer = Importer::default()
        .with_mode(options.mode.into())
        .with_limits(limits);
    let flags = options.pipeline.flags();
    if !flags.is_empty() {
        importer = importer.with_flags(flags);
    }
    importer
        .read_shared_bytes(name, bytes.into())
        .map_err(Into::into)
}

impl SceneState {
    pub fn primitive(&self, mesh: f64, primitive: f64) -> Result<&Primitive, Failure> {
        let mesh = self
            .scene
            .meshes
            .get(index("mesh", mesh)?)
            .ok_or_else(|| Failure::index("mesh", mesh))?;
        mesh.primitives
            .get(index("primitive", primitive)?)
            .ok_or_else(|| Failure::index("primitive", primitive))
    }

    pub fn condition(&mut self, pipeline: Pipeline) -> Result<Vec<PostProcessDiagnostic>, Failure> {
        let mut scene = self.scene.clone();
        let mut context = PassContext::new().with_max_diagnostics(self.limits.max_diagnostics);
        pipeline.run_with(&mut scene, &mut context)?;
        self.limits.validate_scene(&scene)?;
        self.scene = scene;
        Ok(context.into_diagnostics())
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
        let mut placements_by_mesh = Vec::<usize>::new();
        placements_by_mesh
            .try_reserve_exact(mesh_count)
            .map_err(|_| allocation("mesh placement counts", mesh_count))?;
        placements_by_mesh.resize(mesh_count, 0);
        for instance in &self.scene.mesh_instances {
            let placements = instance.instance_transforms.as_ref().map_or(1, Vec::len);
            let count = &mut placements_by_mesh[instance.mesh.index()];
            *count = count.saturating_add(placements);
        }

        let mut vertices = 0usize;
        let mut indices = 0usize;
        for (mesh, placements) in self.scene.meshes.iter().zip(placements_by_mesh) {
            let placements = placements.max(1);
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
    use baozi::postprocess::NormalizeScene;

    use super::*;

    const OBJ: &[u8] = include_bytes!("../../../fuzz/corpus/obj_import/triangle.obj");
    const BVH: &[u8] = include_bytes!("../../../fuzz/corpus/bvh_import/motion.bvh");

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
}
