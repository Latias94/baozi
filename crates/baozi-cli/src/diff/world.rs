use baozi::eval::{EvalError, EvaluatedPrimitive, SceneEvaluator, ScenePose};
use baozi::scene::{Positions, ScenePlacement};
use baozi::{Mat4, Scene};

pub(super) fn world_positions<'a>(
    evaluator: &SceneEvaluator,
    scene: &'a Scene,
    pose: &ScenePose,
    placement: ScenePlacement,
    placement_index: usize,
    primitive_index: usize,
    scratch: &'a mut EvaluatedPrimitive,
) -> Result<WorldPositions<'a>, EvalError> {
    let primitive = &scene[placement.mesh].primitives[primitive_index];
    if let Some(instance) = placement.instance {
        let skinned = primitive.influences.is_some() && scene[instance].skin.is_some();
        let morphed = pose.morph_weights(instance).is_some_and(|weights| {
            weights
                .iter()
                .zip(&primitive.morph_deltas)
                .any(|(&weight, target)| weight != 0.0 && target.positions.is_some())
        });
        if skinned || morphed {
            evaluator.deform_positions_f64_at(
                scene,
                pose,
                instance,
                placement_index,
                primitive_index,
                scratch,
            )?;
            return Ok(WorldPositions::Deformed(scratch));
        }
    }
    Ok(WorldPositions::Rigid {
        positions: &primitive.positions,
        transform: placement.transform,
        reflected: placement.transform.determinant3x3_f64() < 0.0,
    })
}

pub(super) enum WorldPositions<'a> {
    Deformed(&'a EvaluatedPrimitive),
    Rigid {
        positions: &'a Positions,
        transform: Mat4,
        reflected: bool,
    },
}

impl WorldPositions<'_> {
    pub(super) fn reflected(&self, face: usize) -> bool {
        match self {
            Self::Deformed(primitive) => primitive.is_face_reflected(face),
            Self::Rigid { reflected, .. } => *reflected,
        }
    }

    pub(super) fn get(&self, index: usize) -> [f64; 3] {
        match self {
            Self::Deformed(primitive) => primitive.positions_f64()[index],
            Self::Rigid {
                positions,
                transform,
                ..
            } => transform.transform_point3_f64(positions.get_f64(index)),
        }
    }

    pub(super) fn iter(&self) -> impl ExactSizeIterator<Item = [f64; 3]> + '_ {
        let count = match self {
            Self::Deformed(primitive) => primitive.positions_f64().len(),
            Self::Rigid { positions, .. } => positions.len(),
        };
        (0..count).map(|index| self.get(index))
    }
}
