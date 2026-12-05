use std::f64::consts::{FRAC_PI_2, FRAC_PI_3, PI, TAU};

use baozi::Scene;
use baozi::model::csg::CsgControl;
use baozi::model::external::NoopAssetResolver;
use baozi::model::recipe::MotionDef;
use baozi::model::{CompileOptions, ModelBudget, Recipe, compile_recipe};
use baozi_core::{
    AnimationExtrapolation, AnimationInterpolation, AnimationTarget, AnimationValues,
};
use baozi_postprocess::{
    NarrowPositionsToF32, PassContext, PostProcessPass, RemoveRedundantMaterials,
};

use crate::{AnimationProbeTruth, OracleCheck, OracleError, SkinnedVertexTruth};

mod material;
pub use material::verify_m4_materials;

const SHOWCASE: &[u8] = include_bytes!("../../../fixtures/m4-showcase.json");

/// Quarter turns, a rotor inter-keyframe sample, and the completed revolution.
pub const M4_FRAME_TIMES: [f64; 6] = [0.0, 0.0625, 0.25, 0.5, 0.75, 1.0];
const ROTOR_KEYS: [f64; 9] = [0.0, 0.125, 0.25, 0.375, 0.5, 0.625, 0.75, 0.875, 1.0];

/// Delivery profiles for the procedural showcase.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum M4Profile {
    /// The shared strict glTF and USD subset with explicit f32 mesh positions.
    Universal,
    /// The original f64 geometry, extended PBR factors, and additional motion channels.
    Full,
}

impl M4Profile {
    /// Expected export loss multiset for every glTF layout.
    pub const fn gltf_losses(self) -> &'static [&'static str] {
        match self {
            Self::Universal => &[],
            Self::Full => &["gltf.position_precision"],
        }
    }

    /// Expected export loss multiset for each USD encoding.
    pub const fn usd_losses(self) -> &'static [&'static str] {
        match self {
            Self::Universal => &[],
            Self::Full => &[
                "usd.position_precision",
                "usd.tangent_frame",
                "usd.clearcoat_normal",
                "usd.material_factors",
            ],
        }
    }
}

/// Compiles the procedural showcase with the specified signed rotor sweep.
pub fn m4_scene(profile: M4Profile, rotor_degrees: f64) -> Scene {
    let budget = ModelBudget::default();
    let mut recipe = Recipe::from_json_bounded(SHOWCASE, &budget).expect("M4 showcase recipe");
    if profile == M4Profile::Universal {
        recipe
            .motions
            .retain(|motion| matches!(motion, MotionDef::Spin { .. }));
        recipe
            .textures
            .retain(|name, _| matches!(name.as_str(), "albedo" | "orm"));
        let coating = recipe.materials.get_mut("Coated").unwrap();
        coating.normal_texture = None;
        coating.emissive_texture = None;
        coating.emissive = [0.0; 3];
        coating.emissive_strength = None;
        coating.transmission = None;
        coating.clearcoat = None;
        coating.clearcoat_roughness = None;
        recipe.materials.get_mut("Blade").unwrap().normal_texture = None;
    }
    let spin = recipe.motions.iter_mut().find_map(|motion| match motion {
        MotionDef::Spin { angle_deg, .. } => Some(angle_deg),
        _ => None,
    });
    *spin.expect("showcase rotor track") = rotor_degrees;
    let mut scene = compile_recipe(
        &recipe,
        &budget,
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .expect("compile M4 showcase")
    .scene;
    let mut context = PassContext::new();
    RemoveRedundantMaterials::default()
        .run(&mut scene, &mut context)
        .expect("prune unbound compiler default material");
    if profile == M4Profile::Universal {
        NarrowPositionsToF32
            .run(&mut scene, &mut context)
            .expect("narrow M4 positions for strict delivery");
    }
    scene
}

/// Independent world-frame and drawn skin probes for a signed 360-degree showcase.
pub fn m4_animation_probes(profile: M4Profile, rotor_degrees: f64) -> Vec<AnimationProbeTruth> {
    let mut probes = Vec::new();
    for time in ROTOR_KEYS.into_iter().chain([0.0625]) {
        probes.push(probe(
            "Rotor",
            time,
            [0.0, 0.0, 2.0],
            rotor_degrees.to_radians() * time,
            1.0,
        ));
    }
    for time in M4_FRAME_TIMES {
        let (angle, scale) = m4_elbow_pose(profile, time);
        let mut elbow = probe("Elbow", time, [-2.75, 0.0, 0.0], angle, scale);
        elbow.skin_joint = true;
        probes.push(elbow);

        // The outer arm corner blends the base and elbow in equal parts.
        let [x, y, z] = rotate_z([0.75, 0.25, 0.25].map(|v| scale * v), angle);
        let mut arm = probe("Arm", time, [-3.0, 0.0, 0.0], 0.0, 1.0);
        arm.skinned_vertex = Some(SkinnedVertexTruth {
            primitive_index: 0,
            local_position_m: [1.0, 0.25, 0.25],
            world_position_m: [-3.0 + (1.25 + x) * 0.5, (0.25 + y) * 0.5, (0.25 + z) * 0.5],
        });
        probes.push(arm);

        if profile == M4Profile::Full {
            let (sin, cos) = (FRAC_PI_2 * time).sin_cos();
            probes.push(probe("Orbiter", time, [2.0 + cos, 0.0, -sin], 0.0, 1.0));
        }
    }
    probes
}

/// Analytic elbow rotation and scale at the showcase's six sample times.
pub fn m4_elbow_pose(profile: M4Profile, time: f64) -> (f64, f64) {
    let phase = time % 0.5;
    let scale = 1.0 + phase.min(0.5 - phase);
    let angle = if profile == M4Profile::Full {
        FRAC_PI_3 * (TAU * time).sin()
    } else {
        0.0
    };
    (angle, scale)
}

fn probe(name: &str, time: f64, origin: [f64; 3], angle: f64, scale: f64) -> AnimationProbeTruth {
    let frame = [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    AnimationProbeTruth {
        clip_index: 0,
        time_seconds: time,
        node_name: name.into(),
        skin_joint: false,
        world_from_local: frame.map(|point| {
            let rotated = rotate_z(point.map(|v| v * scale), angle);
            std::array::from_fn(|axis| origin[axis] + rotated[axis])
        }),
        skinned_vertex: None,
    }
}

fn rotate_z([x, y, z]: [f64; 3], angle: f64) -> [f64; 3] {
    let (sin, cos) = angle.sin_cos();
    [cos * x - sin * y, sin * x + cos * y, z]
}

/// Checks the complete signed rotor key sequence, including the last segment.
/// USD may choose an equivalent quaternion sign for a rotation key.
pub fn verify_m4_spin(
    scene: &Scene,
    rotor_degrees: f64,
    require_continuous_signs: bool,
) -> Result<(), OracleError> {
    let fail = |detail: &str| OracleError::new(OracleCheck::Animation, detail);
    let [clip] = scene.animations.as_slice() else {
        return Err(fail("expected one showcase clip"));
    };
    if clip.duration != 1.0
        || !clip.channels.iter().all(|channel| {
            channel.extrapolation == AnimationExtrapolation::Clamp
                && channel
                    .timestamps
                    .iter()
                    .all(|&time| f64::from(time as f32) == time)
        })
    {
        return Err(fail(
            "expected a clamped, one-second clip on the f32 key grid",
        ));
    }
    let rotor = scene
        .nodes_iter()
        .find_map(|(id, node)| (node.name.as_deref() == Some("Rotor")).then_some(id))
        .ok_or_else(|| fail("missing Rotor node"))?;
    let channel = clip
        .channels
        .iter()
        .find(|channel| channel.target == AnimationTarget::NodeRotation(rotor))
        .ok_or_else(|| fail("missing Rotor quaternion channel"))?;
    let AnimationValues::Quat(keys) = &channel.values else {
        return Err(fail("expected quaternion keys"));
    };
    if channel.timestamps != ROTOR_KEYS
        || keys.len() != ROTOR_KEYS.len()
        || !matches!(
            channel.interpolation,
            AnimationInterpolation::Linear | AnimationInterpolation::Slerp
        )
    {
        return Err(fail("expected nine interpolated rotor keys, including t=1"));
    }
    let radians = rotor_degrees.to_radians();
    for (index, (&time, &key)) in ROTOR_KEYS.iter().zip(keys).enumerate() {
        let key = key.map(f64::from);
        let (sin, cos) = (radians * time * 0.5).sin_cos();
        let expected = [0.0, 0.0, sin, cos];
        let dot = key
            .into_iter()
            .zip(expected)
            .map(|(a, b)| a * b)
            .sum::<f64>();
        if !key
            .into_iter()
            .zip(expected)
            .all(|(a, b)| (a * dot.signum() - b).abs() <= 2e-6)
        {
            return Err(fail(&format!(
                "rotor key {index} at {time}s: {key:?} != {expected:?}"
            )));
        }
        if index > 0 {
            let [_, _, z, w] = key;
            let [_, _, prev_z, prev_w] = keys[index - 1].map(f64::from);
            // q_previous^-1 * q_current, with its sign canonicalized to a short arc.
            let delta_cos = prev_w * w + prev_z * z;
            let delta_sin = prev_w * z - prev_z * w;
            let delta = (2.0 * delta_sin.atan2(delta_cos) + PI).rem_euclid(TAU) - PI;
            let expected_delta = radians * (time - ROTOR_KEYS[index - 1]);
            if (delta - expected_delta).abs() > 2e-6
                || (require_continuous_signs && delta_cos <= 0.0)
            {
                return Err(fail(&format!(
                    "rotor segment {}->{index}: signed delta {delta} != {expected_delta}",
                    index - 1
                )));
            }
        }
    }
    Ok(())
}
