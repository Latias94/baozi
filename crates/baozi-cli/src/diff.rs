use std::error::Error;
use std::fmt::Display;
use std::io::{self, Write};

use baozi::eval::{EvalError, EvaluatedPrimitive, SceneEvaluator, ScenePose};
use baozi::scene::{AnimationClip, AnimationValues, Material, Primitive};
use baozi::{CancellationToken, Scene};
use serde_json::{Value, json};

mod connectivity;
mod world;
use world::world_positions;

const MAX_DIFFERENCES: usize = 64;
const MAX_VALUE_CHARS: usize = 120;
type Extrema = ([f64; 3], [f64; 3]);

macro_rules! compare_fields {
    ($diff:expr, $path:expr, $left:ident, $right:ident, $($field:ident),+ $(,)?) => {
        $(if $left.$field != $right.$field {
            $diff.value(
                &format!("{}.{}", $path, stringify!($field)),
                json!($left.$field),
                json!($right.$field),
            );
        })+
    };
}

pub(crate) fn write_diff(
    left: &Scene,
    right: &Scene,
    pose_at: Option<f64>,
    tolerance: f32,
    json: bool,
    cancellation: &CancellationToken,
    out: &mut impl Write,
) -> Result<bool, Box<dyn Error>> {
    let mut diff = Diff {
        tolerance: f64::from(tolerance),
        cancellation,
        differences: Vec::new(),
        omitted: 0,
    };
    diff.compare_scenes(left, right)?;
    if let Some(seconds) = pose_at {
        diff.compare_pose(left, right, seconds)?;
    }
    diff.check_cancelled()?;
    Ok(diff.write(json, pose_at.is_some(), out)?)
}

struct Diff<'a> {
    tolerance: f64,
    cancellation: &'a CancellationToken,
    differences: Vec<Difference>,
    omitted: usize,
}

#[derive(serde::Serialize)]
struct Difference {
    path: String,
    left: Value,
    right: Value,
}

impl Diff<'_> {
    fn check_cancelled(&self) -> io::Result<()> {
        if self.cancellation.is_cancelled() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "diff cancelled"));
        }
        Ok(())
    }

    fn record(&mut self, path: impl Display, left: impl Into<Value>, right: impl Into<Value>) {
        if self.differences.len() == MAX_DIFFERENCES {
            self.omitted = self.omitted.saturating_add(1);
            return;
        }
        self.differences.push(Difference {
            path: path.to_string(),
            left: bounded_value(left.into()),
            right: bounded_value(right.into()),
        });
    }

    fn count(&mut self, path: impl Display, left: usize, right: usize) {
        if left != right {
            self.record(path, left, right);
        }
    }

    fn compare_scenes(&mut self, left: &Scene, right: &Scene) -> io::Result<()> {
        self.check_cancelled()?;
        for ((name, left), (_, right)) in scene_counts(left).into_iter().zip(scene_counts(right)) {
            self.count(format_args!("counts.{name}"), left, right);
        }
        if left.space != right.space {
            self.value("scene_space", json!(left.space), json!(right.space));
        }
        compare_fields!(self, "scene", left, right, vrm);

        let left_bounds = left.compute_bounds_f64();
        self.check_cancelled()?;
        self.bounds("bounds", left_bounds, right.compute_bounds_f64());
        for (index, (left, right)) in left.nodes.iter().zip(&right.nodes).enumerate() {
            self.check_cancelled()?;
            compare_fields!(self, format_args!("nodes[{index}]"), left, right, visible);
        }
        if !left.mesh_instances.is_empty() && !right.mesh_instances.is_empty() {
            self.compare_instance_visibility(
                left,
                right,
                &left.compute_effective_visibility(),
                &right.compute_effective_visibility(),
                "",
            )?;
        }
        for (mesh, (left, right)) in left.meshes.iter().zip(&right.meshes).enumerate() {
            self.check_cancelled()?;
            self.count(
                format_args!("meshes[{mesh}].primitives.count"),
                left.primitives.len(),
                right.primitives.len(),
            );
            for (primitive, (left, right)) in
                left.primitives.iter().zip(&right.primitives).enumerate()
            {
                self.check_cancelled()?;
                let path = format!("meshes[{mesh}].primitives[{primitive}]");
                compare_fields!(self, path, left, right, topology);
                self.count(
                    format_args!("{path}.vertex_count"),
                    left.positions.len(),
                    right.positions.len(),
                );
                self.count(
                    format_args!("{path}.face_count"),
                    left.face_count(),
                    right.face_count(),
                );
                self.compare_face_corners(
                    &path,
                    (left, |_| false, |corner| left.vertex_index(corner)),
                    (right, |_| false, |corner| right.vertex_index(corner)),
                    |left, right, _| left == right,
                )?;
                compare_fields!(self, path, left, right, material);
                self.compare_variant_mappings(&path, left, right)?;
            }
        }
        for (index, (left, right)) in left.materials.iter().zip(&right.materials).enumerate() {
            self.compare_material(&format!("materials[{index}]"), left, right)?;
        }
        for (index, (left, right)) in left
            .material_variants
            .iter()
            .zip(&right.material_variants)
            .enumerate()
        {
            self.check_cancelled()?;
            compare_fields!(
                self,
                format_args!("material_variants[{index}]"),
                left,
                right,
                name
            );
        }
        for (index, (left, right)) in left.animations.iter().zip(&right.animations).enumerate() {
            self.compare_animation(&format!("animations[{index}]"), left, right)?;
        }
        Ok(())
    }

    fn compare_instance_visibility(
        &mut self,
        left: &Scene,
        right: &Scene,
        left_visible: &[bool],
        right_visible: &[bool],
        path_prefix: &str,
    ) -> io::Result<()> {
        for ((id, left), (_, right)) in left.mesh_instances_iter().zip(right.mesh_instances_iter())
        {
            self.check_cancelled()?;
            let left = left_visible[left.node.index()];
            let right = right_visible[right.node.index()];
            if left != right {
                self.record(
                    format_args!("{path_prefix}mesh_instances[{id}].effective_visibility"),
                    left,
                    right,
                );
            }
        }
        Ok(())
    }

    fn bounds(&mut self, path: &str, left: Option<Extrema>, right: Option<Extrema>) {
        let equal = match (left, right) {
            (Some((left_min, left_max)), Some((right_min, right_max))) => {
                components_close(left_min, right_min, self.tolerance)
                    && components_close(left_max, right_max, self.tolerance)
            }
            _ => left == right,
        };
        if !equal {
            let corners = |(min, max): Extrema| json!({"min": min, "max": max});
            self.record(path, left.map(corners), right.map(corners));
        }
    }

    fn compare_variant_mappings(
        &mut self,
        path: &str,
        left: &Primitive,
        right: &Primitive,
    ) -> io::Result<()> {
        if left.material_variants == right.material_variants {
            return Ok(());
        }
        let mut left = left.material_variants.clone();
        let mut right = right.material_variants.clone();
        left.sort_unstable_by_key(|&(variant, _)| variant);
        right.sort_unstable_by_key(|&(variant, _)| variant);
        self.count(
            format_args!("{path}.material_variants.count"),
            left.len(),
            right.len(),
        );
        for (index, (left, right)) in left.into_iter().zip(right).enumerate() {
            if index.is_multiple_of(1024) {
                self.check_cancelled()?;
            }
            if left != right {
                self.record(
                    format_args!("{path}.material_variants[{index}]"),
                    json!(left),
                    json!(right),
                );
            }
        }
        Ok(())
    }

    fn compare_material(
        &mut self,
        path: &str,
        left: &Material,
        right: &Material,
    ) -> io::Result<()> {
        self.check_cancelled()?;
        // Compare modeled appearance data without materializing arbitrary source metadata.
        compare_fields!(
            self,
            path,
            left,
            right,
            name,
            shading_model,
            alpha_mode,
            double_sided,
            pbr_metallic_roughness,
            pbr_specular_glossiness,
            legacy,
            emissive,
            emissive_strength,
            ior,
            dispersion,
            specular,
            clearcoat,
            transmission,
            diffuse_transmission,
            volume,
            sheen,
            anisotropy,
            iridescence,
            toon,
        );
        self.count(
            format_args!("{path}.bindings.count"),
            left.bindings.len(),
            right.bindings.len(),
        );
        for (index, (left, right)) in left.bindings.iter().zip(&right.bindings).enumerate() {
            self.check_cancelled()?;
            if left != right {
                self.value(
                    &format!("{path}.bindings[{index}]"),
                    json!(left),
                    json!(right),
                );
            }
        }
        Ok(())
    }

    fn value(&mut self, path: &str, left: Value, right: Value) {
        if left == right {
            return;
        }
        match (left, right) {
            (Value::Object(left), Value::Object(right)) if left.keys().eq(right.keys()) => {
                for ((key, left), (_, right)) in left.into_iter().zip(right) {
                    self.value(&format!("{path}.{key}"), left, right);
                }
            }
            (Value::Array(left), Value::Array(right)) => {
                self.count(format_args!("{path}.count"), left.len(), right.len());
                for (index, (left, right)) in left.into_iter().zip(right).enumerate() {
                    self.value(&format!("{path}[{index}]"), left, right);
                }
            }
            (Value::Number(left), Value::Number(right)) if left.is_f64() && right.is_f64() => {
                self.number(path, left.as_f64().unwrap(), right.as_f64().unwrap());
            }
            (left, right) => self.record(path, left, right),
        }
    }

    fn number(&mut self, path: impl Display, left: f64, right: f64) {
        if !numbers_close(left, right, self.tolerance) {
            self.record(path, left, right);
        }
    }

    fn samples<T: Copy + Into<Value>>(
        &mut self,
        path: &str,
        left: impl ExactSizeIterator<Item = T>,
        right: impl ExactSizeIterator<Item = T>,
        close: impl Fn(T, T, f64) -> bool,
    ) -> io::Result<()> {
        self.count(format_args!("{path}.count"), left.len(), right.len());
        for (index, (left, right)) in left.zip(right).enumerate() {
            if index.is_multiple_of(1024) {
                self.check_cancelled()?;
            }
            if !close(left, right, self.tolerance) {
                self.record(format_args!("{path}[{index}]"), left, right);
            }
        }
        Ok(())
    }

    fn compare_animation(
        &mut self,
        path: &str,
        left: &AnimationClip,
        right: &AnimationClip,
    ) -> io::Result<()> {
        self.check_cancelled()?;
        compare_fields!(self, path, left, right, name, duration);
        self.count(
            format_args!("{path}.channels.count"),
            left.channels.len(),
            right.channels.len(),
        );
        for (index, (left, right)) in left.channels.iter().zip(&right.channels).enumerate() {
            self.check_cancelled()?;
            let path = format!("{path}.channels[{index}]");
            compare_fields!(
                self,
                path,
                left,
                right,
                target,
                interpolation,
                extrapolation
            );
            self.samples(
                &format!("{path}.timestamps"),
                left.timestamps.iter().copied(),
                right.timestamps.iter().copied(),
                numbers_close,
            )?;
            self.animation_values(&format!("{path}.values"), &left.values, &right.values)?;
        }
        Ok(())
    }

    fn animation_values(
        &mut self,
        path: &str,
        left: &AnimationValues,
        right: &AnimationValues,
    ) -> io::Result<()> {
        use AnimationValues::{Bool, MorphWeights, Quat, Scalar, Vec2, Vec3, Vec4};

        macro_rules! samples {
            ($left:ident, $right:ident, $close:ident) => {
                self.samples(path, $left.iter().copied(), $right.iter().copied(), $close)
            };
        }
        match (left, right) {
            (Bool(left), Bool(right)) => self.samples(
                path,
                left.iter().copied(),
                right.iter().copied(),
                |left, right, _| left == right,
            ),
            (Scalar(left), Scalar(right)) => samples!(left, right, numbers_close),
            (Vec2(left), Vec2(right)) => samples!(left, right, components_close),
            (Vec3(left), Vec3(right)) => samples!(left, right, components_close),
            (Vec4(left), Vec4(right)) | (Quat(left), Quat(right)) => {
                samples!(left, right, components_close)
            }
            (
                MorphWeights {
                    target_count: left_count,
                    values: left,
                },
                MorphWeights {
                    target_count: right_count,
                    values: right,
                },
            ) => {
                self.count(
                    format_args!("{path}.target_count"),
                    *left_count,
                    *right_count,
                );
                samples!(left, right, numbers_close)
            }
            _ => {
                if left != right {
                    self.record(
                        format_args!("{path}.kind"),
                        animation_value_kind(left),
                        animation_value_kind(right),
                    );
                }
                Ok(())
            }
        }
    }

    fn compare_pose(
        &mut self,
        left: &Scene,
        right: &Scene,
        seconds: f64,
    ) -> Result<(), Box<dyn Error>> {
        self.check_cancelled()?;
        let left_eval = SceneEvaluator::with_vrm_constraints(left)
            .map_err(|error| format!("prepare left pose constraints: {error}"))?;
        let left_pose = sample_pose(&left_eval, left, seconds)
            .map_err(|error| format!("sample left pose: {error}"))?;
        self.check_cancelled()?;
        let right_eval = SceneEvaluator::with_vrm_constraints(right)
            .map_err(|error| format!("prepare right pose constraints: {error}"))?;
        let right_pose = sample_pose(&right_eval, right, seconds)
            .map_err(|error| format!("sample right pose: {error}"))?;
        if !left.mesh_instances.is_empty() && !right.mesh_instances.is_empty() {
            self.compare_instance_visibility(
                left,
                right,
                &left.compute_effective_visibility_with(|id| {
                    left_pose.local_visibility()[id.index()]
                }),
                &right.compute_effective_visibility_with(|id| {
                    right_pose.local_visibility()[id.index()]
                }),
                "pose.",
            )?;
        }

        let mut left_scratch = EvaluatedPrimitive::default();
        let mut right_scratch = EvaluatedPrimitive::default();
        self.check_cancelled()?;
        let left_bounds = left_eval
            .compute_animated_bounds_f64_with_scratch(left, &left_pose, &mut left_scratch)
            .map_err(|error| format!("compute left pose bounds: {error}"))?;
        self.check_cancelled()?;
        let right_bounds = right_eval
            .compute_animated_bounds_f64_with_scratch(right, &right_pose, &mut right_scratch)
            .map_err(|error| format!("compute right pose bounds: {error}"))?;
        self.bounds("pose.bounds", left_bounds, right_bounds);

        if left.mesh_instances.is_empty() && right.mesh_instances.is_empty() {
            let left_reverse = connectivity::reversed(left.space, false);
            let right_reverse = connectivity::reversed(right.space, false);
            for (mesh, (left, right)) in left.meshes.iter().zip(&right.meshes).enumerate() {
                self.check_cancelled()?;
                for (primitive, (left, right)) in
                    left.primitives.iter().zip(&right.primitives).enumerate()
                {
                    let path = format!("pose.meshes[{mesh}].primitives[{primitive}]");
                    self.samples(
                        &format!("{path}.positions"),
                        (0..left.positions.len()).map(|index| left.positions.get_f64(index)),
                        (0..right.positions.len()).map(|index| right.positions.get_f64(index)),
                        components_close,
                    )?;
                    if connectivity::surface(left.topology) {
                        self.compare_face_corners(
                            &path,
                            (
                                left,
                                |_| left_reverse,
                                |corner| left.positions.get_f64(left.vertex_index(corner)),
                            ),
                            (
                                right,
                                |_| right_reverse,
                                |corner| right.positions.get_f64(right.vertex_index(corner)),
                            ),
                            components_close,
                        )?;
                    }
                }
            }
        }
        for ((left_id, left_instance), (right_id, right_instance)) in
            left.mesh_instances_iter().zip(right.mesh_instances_iter())
        {
            self.check_cancelled()?;
            let instance = left_id.index();
            self.count(
                format_args!("pose.mesh_instances[{instance}].placements.count"),
                left_instance
                    .instance_transforms
                    .as_ref()
                    .map_or(1, Vec::len),
                right_instance
                    .instance_transforms
                    .as_ref()
                    .map_or(1, Vec::len),
            );
            let placements = left
                .instance_placements(left_id, left_pose.worlds())
                .zip(right.instance_placements(right_id, right_pose.worlds()));
            for (placement, (left_placement, right_placement)) in placements.enumerate() {
                self.check_cancelled()?;
                let path = format!("pose.mesh_instances[{instance}].placements[{placement}]");
                let left_count = left[left_placement.mesh].primitives.len();
                let right_count = right[right_placement.mesh].primitives.len();
                self.count(
                    format_args!("{path}.primitives.count"),
                    left_count,
                    right_count,
                );
                for primitive in 0..left_count.min(right_count) {
                    self.check_cancelled()?;
                    let path = format!("{path}.primitives[{primitive}]");
                    let left_part = &left[left_placement.mesh].primitives[primitive];
                    let right_part = &right[right_placement.mesh].primitives[primitive];
                    compare_fields!(self, path, left_part, right_part, topology);
                    self.count(
                        format_args!("{path}.face_count"),
                        left_part.face_count(),
                        right_part.face_count(),
                    );
                    let left_positions = world_positions(
                        &left_eval,
                        left,
                        &left_pose,
                        left_placement,
                        placement,
                        primitive,
                        &mut left_scratch,
                    )
                    .map_err(|error| format!("evaluate left {path}.positions: {error}"))?;
                    self.check_cancelled()?;
                    let right_positions = world_positions(
                        &right_eval,
                        right,
                        &right_pose,
                        right_placement,
                        placement,
                        primitive,
                        &mut right_scratch,
                    )
                    .map_err(|error| format!("evaluate right {path}.positions: {error}"))?;
                    self.samples(
                        &format!("{path}.positions"),
                        left_positions.iter(),
                        right_positions.iter(),
                        components_close,
                    )?;
                    if connectivity::surface(left_part.topology) {
                        self.compare_face_corners(
                            &path,
                            (
                                left_part,
                                |face| {
                                    connectivity::reversed(
                                        left.space,
                                        left_positions.reflected(face),
                                    )
                                },
                                |corner| left_positions.get(left_part.vertex_index(corner)),
                            ),
                            (
                                right_part,
                                |face| {
                                    connectivity::reversed(
                                        right.space,
                                        right_positions.reflected(face),
                                    )
                                },
                                |corner| right_positions.get(right_part.vertex_index(corner)),
                            ),
                            components_close,
                        )?;
                    }
                }
            }
        }
        Ok(())
    }

    fn write(self, json: bool, posed: bool, out: &mut impl Write) -> io::Result<bool> {
        let equal = self.differences.is_empty();
        if json {
            let scope = if posed {
                &["summary", "connectivity", "pose_at"][..]
            } else {
                &["summary", "connectivity"][..]
            };
            let mut report =
                json!({"equal": equal, "scope": scope, "differences": self.differences});
            if self.omitted != 0 {
                report["omitted_differences"] = self.omitted.into();
            }
            serde_json::to_writer_pretty(&mut *out, &report)?;
            writeln!(out)?;
        } else if equal {
            writeln!(out, "Scenes match.")?;
        } else {
            writeln!(out, "Scenes differ.")?;
            for Difference { path, left, right } in self.differences {
                writeln!(out, "  {path}: {left} -> {right}")?;
            }
            if self.omitted != 0 {
                writeln!(out, "  … {} more differences", self.omitted)?;
            }
        }
        Ok(equal)
    }
}

fn scene_counts(scene: &Scene) -> [(&'static str, usize); 13] {
    [
        ("roots", scene.roots.len()),
        ("nodes", scene.nodes.len()),
        ("meshes", scene.meshes.len()),
        ("mesh_instances", scene.mesh_instances.len()),
        ("materials", scene.materials.len()),
        ("material_variants", scene.material_variants.len()),
        ("images", scene.images.len()),
        ("samplers", scene.samplers.len()),
        ("textures", scene.textures.len()),
        ("skins", scene.skins.len()),
        ("cameras", scene.cameras.len()),
        ("lights", scene.lights.len()),
        ("animations", scene.animations.len()),
    ]
}

fn animation_value_kind(values: &AnimationValues) -> &'static str {
    match values {
        AnimationValues::Bool(_) => "Bool",
        AnimationValues::Scalar(_) => "Scalar",
        AnimationValues::Vec2(_) => "Vec2",
        AnimationValues::Vec3(_) => "Vec3",
        AnimationValues::Vec4(_) => "Vec4",
        AnimationValues::Quat(_) => "Quat",
        AnimationValues::MorphWeights { .. } => "MorphWeights",
        _ => "Unknown",
    }
}

fn numbers_close<T: Into<f64>>(left: T, right: T, tolerance: f64) -> bool {
    let (left, right) = (left.into(), right.into());
    left == right || (left - right).abs() <= tolerance
}

fn components_close<T: Into<f64>, const N: usize>(
    left: [T; N],
    right: [T; N],
    tolerance: f64,
) -> bool {
    left.into_iter()
        .zip(right)
        .all(|(left, right)| numbers_close(left, right, tolerance))
}

fn bounded_value(value: Value) -> Value {
    match value {
        Value::String(value) => match value.char_indices().nth(MAX_VALUE_CHARS) {
            Some((end, _)) => format!("{}…", &value[..end]).into(),
            None => value.into(),
        },
        Value::Array(values) => values.into_iter().map(bounded_value).collect(),
        Value::Object(values) => values
            .into_iter()
            .map(|(key, value)| (key, bounded_value(value)))
            .collect(),
        _ => value,
    }
}

fn sample_pose(
    evaluator: &SceneEvaluator,
    scene: &Scene,
    seconds: f64,
) -> Result<ScenePose, EvalError> {
    let mut pose = ScenePose::default();
    if let Some((clip, _)) = scene.animations_iter().next() {
        evaluator.evaluate_clip(scene, clip, seconds, &mut pose)?;
    } else {
        evaluator.evaluate_rest(scene, &mut pose)?;
    }
    Ok(pose)
}
