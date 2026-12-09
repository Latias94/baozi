//! Lowers Baozi skinning and morph deformation to UsdSkel schemas.
//!
//! Skeleton joints use parent-first paths. SkelAnimation carries joint TRS
//! samples and per-placement blend-shape weights.

use std::collections::{BTreeMap, HashMap, btree_map::Entry};

use baozi_core::{LogicalMesh, Mat4, MeshInstanceId, NodeId, Primitive, Scene, Skin, SkinId};
use glam::{DAffine3, DMat4};
use half::f16;

use baozi_export::{ExportContext, ExportError};

use super::{
    animation::{Motion, Trs, check_row, reserve, timestamps},
    geometry,
    layer::{Layer, Value},
    matrix_values,
    project::numbered_name,
};

mod influences;
mod morph;

#[derive(Default)]
pub(super) struct Skeletons<'a> {
    rigs: BTreeMap<SkinId, Option<Rig<'a>>>,
    morph_rigs: Vec<Rig<'a>>,
}

struct Rig<'a> {
    skeleton: usize,
    animation: Option<usize>,
    palette: Vec<i32>,
    meshes: Vec<usize>,
    morphs: Vec<morph::Binding<'a>>,
}

impl<'a> Skeletons<'a> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn bind(
        &mut self,
        layer: &mut Layer,
        root: usize,
        prim: usize,
        scene: &'a Scene,
        instance_id: MeshInstanceId,
        sources: &[(usize, usize)],
        expanded: bool,
        motion: &Motion<'_>,
        ctx: &mut ExportContext<'_>,
    ) -> Result<(), ExportError> {
        let instance = &scene[instance_id];
        let mesh = &scene[instance.mesh];
        let has_morph = !mesh.morph_targets.is_empty();
        let mut bound = None;
        if let Some(skin_id) = instance.skin {
            if expanded {
                ctx.warn_loss(
                    "usd.instanced_skin",
                    "expanded skin placements are written without their skeleton",
                )?;
            } else if let Some(rows) = influences::read(mesh, sources, ctx)? {
                let rig = match self.rigs.entry(skin_id) {
                    Entry::Occupied(entry) => entry.into_mut(),
                    Entry::Vacant(entry) => {
                        entry.insert(Rig::write(layer, root, scene, skin_id, motion, ctx)?)
                    }
                };
                if let Some(rig) = rig {
                    influences::write(&mut layer.prims[prim], rows, &rig.palette, ctx)?;
                    bound = Some(rig);
                }
            }
        } else if surface_primitives(mesh).any(|part| part.influences.is_some()) {
            ctx.warn_loss(
                "usd.unbound_skin",
                "joint influences of an instance without a skin are not exported",
            )?;
        }
        let (rig, instance_scope) = match bound {
            Some(rig) => (rig, Some(instance_id)),
            None if has_morph => {
                self.morph_rigs.push(Rig::morph_only(layer, root, prim));
                (
                    self.morph_rigs.last_mut().expect("morph rig was added"),
                    None,
                )
            }
            None => return Ok(()),
        };
        rig.meshes.push(prim);
        if has_morph {
            let tokens = morph::write(layer, prim, mesh, sources, instance_scope, ctx)?;
            rig.morphs.push(morph::Binding {
                instance: instance_id,
                tokens,
                defaults: instance
                    .morph_weights
                    .as_deref()
                    .unwrap_or(&mesh.default_morph_weights),
            });
        }
        Ok(())
    }

    pub(super) fn finish(
        self,
        layer: &mut Layer,
        root: usize,
        motion: &Motion<'_>,
        ctx: &ExportContext<'_>,
    ) -> Result<(), ExportError> {
        for rig in self.rigs.into_values().flatten().chain(self.morph_rigs) {
            ctx.check_cancelled()?;
            rig.finish(layer, root, motion, ctx)?;
        }
        Ok(())
    }

    pub(super) fn warn_unplaced(
        &self,
        scene: &Scene,
        write_physics: bool,
        ctx: &mut ExportContext<'_>,
    ) -> Result<(), ExportError> {
        let mut accounted_for = vec![false; scene.skins.len()];
        if !write_physics && !accounted_for.is_empty() {
            let mut retained = vec![false; scene.skins.len()];
            for instance in &scene.mesh_instances {
                ctx.check_cancelled()?;
                if let Some(skin) = instance.skin {
                    if instance.collision_role.is_visual() {
                        retained[skin.index()] = true;
                    } else {
                        accounted_for[skin.index()] = true;
                    }
                }
            }
            // A retained placement still needs a binding when it shares a proxy's skin.
            for (excluded, retained) in accounted_for.iter_mut().zip(retained) {
                *excluded &= !retained;
            }
        }
        for (&skin, rig) in &self.rigs {
            ctx.check_cancelled()?;
            if rig.is_some() {
                accounted_for[skin.index()] = true;
            }
        }
        if let Some(index) = accounted_for.iter().position(|&accounted| !accounted) {
            ctx.warn_loss(
                "usd.unplaced_skin",
                format!("OpenUSD export omits skins without a projected mesh binding (starting at ID {index})"),
            )?;
        }
        Ok(())
    }
}

fn surface_primitives(mesh: &LogicalMesh) -> impl Iterator<Item = &Primitive> {
    mesh.primitives
        .iter()
        .filter(|part| geometry::is_surface(part))
}

impl Rig<'_> {
    fn write(
        layer: &mut Layer,
        root: usize,
        scene: &Scene,
        skin_id: SkinId,
        motion: &Motion<'_>,
        ctx: &mut ExportContext<'_>,
    ) -> Result<Option<Self>, ExportError> {
        let skin = &scene[skin_id];
        if !skin.metadata.is_empty() {
            ctx.warn_loss(
                "usd.skin_metadata",
                "skin metadata has no mapping in the OpenUSD export profile",
            )?;
        }
        let rig = JointOrder::new(scene, skin, ctx)?;
        // UsdSkel stores forward bind transforms. The palette remaps each source
        // influence index into the parent-first order of the exported skeleton.
        let mut bind = vec![matrix_values(Mat4::IDENTITY); rig.joints.len()];
        let mut palette = Vec::with_capacity(skin.joints.len());
        for (ordinal, (&node, &inverse_bind)) in skin
            .joints
            .iter()
            .zip(&skin.inverse_bind_matrices)
            .enumerate()
        {
            check_row(ordinal, ctx)?;
            let slot = rig.indices[&node];
            let affine = DAffine3::from_mat4(DMat4::from_cols_array(&matrix_values(inverse_bind)));
            if affine.matrix3.determinant() == 0.0 {
                ctx.warn_loss(
                    "usd.singular_bind",
                    "OpenUSD requires invertible bind matrices; omitting this skin",
                )?;
                return Ok(None);
            }
            let inverted = DMat4::from(affine.inverse());
            if !inverted.is_finite() {
                ctx.warn_loss(
                    "usd.singular_bind",
                    "inverting a bind matrix exceeds the OpenUSD finite range; omitting this skin",
                )?;
                return Ok(None);
            }
            bind[slot] = inverted.to_cols_array();
            palette.push(
                i32::try_from(slot)
                    .map_err(|_| ExportError::invalid_data("OpenUSD joint index exceeds i32"))?,
            );
        }
        let name = numbered_name("Skin", skin_id.index(), skin.name.as_deref());
        let skeleton = layer.add_prim(Some(root), name, "Skeleton");
        let skeleton_prim = &mut layer.prims[skeleton];
        skeleton_prim.display_name(skin.name.as_deref());
        skeleton_prim.uniform("joints", "token[]", Value::Tokens(rig.paths.clone()));
        skeleton_prim.uniform("jointNames", "token[]", Value::Tokens(rig.labels(scene)));
        skeleton_prim.uniform("bindTransforms", "matrix4d[]", Value::Matrices(bind));
        let rest = rig
            .joints
            .iter()
            .map(|&id| {
                DMat4::from_cols_array_2d(&scene[id].local_transform_f64().to_matrix_f64())
                    .to_cols_array()
            })
            .collect();
        skeleton_prim.uniform("restTransforms", "matrix4d[]", Value::Matrices(rest));
        // Animation can name a subset of joints by path. Missing TRS tracks fall back to rest values.
        let animated = rig
            .joints
            .iter()
            .zip(&rig.paths)
            .filter_map(|(&id, path)| motion.node_tracks(id).map(|motion| (id, path, motion)))
            .collect::<Vec<_>>();
        let animation = if animated.is_empty() {
            None
        } else {
            let animation = add_animation(layer, root, skeleton);
            let prim = &mut layer.prims[animation];
            prim.uniform(
                "joints",
                "token[]",
                Value::Tokens(
                    animated
                        .iter()
                        .map(|(_, path, _)| (*path).clone())
                        .collect(),
                ),
            );
            let rest = animated
                .iter()
                .map(|(id, _, _)| Trs::from_transform(scene[*id].transform))
                .collect::<Result<Vec<_>, _>>()?;
            let times = |lane| {
                timestamps(
                    animated
                        .iter()
                        .filter_map(|(_, _, tracks)| tracks.timestamps(lane)),
                    ctx,
                )
            };
            let translations = joint_track(
                rest.len(),
                times(0)?,
                |row, time| animated[row].2.vector(0, time, rest[row].translation),
                Value::Vec3s,
                ctx,
            )?;
            let rotations = joint_track(
                rest.len(),
                times(1)?,
                |row, time| animated[row].2.rotation(time, rest[row].rotation),
                Value::Quats,
                ctx,
            )?;
            let mut rounded_scales = false;
            let scales = joint_track(
                rest.len(),
                times(2)?,
                |row, time| {
                    animated[row]
                        .2
                        .vector(2, time, rest[row].scale)
                        .map(|scale| {
                            let half = f16::from_f32(scale.clamp(-65504.0, 65504.0));
                            rounded_scales |= half.to_f32() != scale;
                            half.to_bits()
                        })
                },
                Value::Half3s,
                ctx,
            )?;
            if rounded_scales {
                ctx.warn_loss(
                    "usd.skel_scale_precision",
                    "OpenUSD SkelAnimation stores joint scales as half precision",
                )?;
            }
            for (name, kind, (value, samples)) in [
                ("translations", "float3[]", translations),
                ("rotations", "quatf[]", rotations),
                ("scales", "half3[]", scales),
            ] {
                prim.sampled(name, kind, value, samples);
            }
            Some(animation)
        };
        Ok(Some(Self {
            skeleton,
            animation,
            palette,
            meshes: Vec::new(),
            morphs: Vec::new(),
        }))
    }

    fn morph_only(layer: &mut Layer, root: usize, mesh: usize) -> Self {
        let skeleton = layer.add_prim(Some(root), format!("MorphRig{mesh}"), "Skeleton");
        let prim = &mut layer.prims[skeleton];
        prim.uniform("joints", "token[]", Value::Tokens(vec!["Root".into()]));
        for attr in ["bindTransforms", "restTransforms"] {
            prim.uniform(
                attr,
                "matrix4d[]",
                Value::Matrices(vec![matrix_values(Mat4::IDENTITY)]),
            );
        }
        Self {
            skeleton,
            animation: None,
            palette: Vec::new(),
            meshes: Vec::new(),
            morphs: Vec::new(),
        }
    }

    fn finish(
        self,
        layer: &mut Layer,
        root: usize,
        motion: &Motion<'_>,
        ctx: &ExportContext<'_>,
    ) -> Result<(), ExportError> {
        let mut animation = self.animation;
        if !self.morphs.is_empty() {
            let source =
                *animation.get_or_insert_with(|| add_animation(layer, root, self.skeleton));
            morph::finish(layer, source, self.morphs, motion, ctx)?;
        }
        // A morph on a later mesh can supply the only animation on the rig.
        let skeleton = layer.path(self.skeleton);
        let animation = animation.map(|prim| layer.path(prim));
        for prim in self.meshes {
            ctx.check_cancelled()?;
            let mesh = &mut layer.prims[prim];
            mesh.apply_schema("SkelBindingAPI");
            mesh.relationship("skel:skeleton", vec![skeleton.clone()]);
            if let Some(path) = &animation {
                mesh.relationship("skel:animationSource", vec![path.clone()]);
            }
        }
        Ok(())
    }
}

fn add_animation(layer: &mut Layer, root: usize, skeleton: usize) -> usize {
    let animation = layer.add_prim(Some(root), format!("Motion{skeleton}"), "SkelAnimation");
    let animation_path = layer.path(animation);
    let prim = &mut layer.prims[skeleton];
    prim.apply_schema("SkelBindingAPI");
    prim.relationship("skel:animationSource", vec![animation_path]);
    animation
}

struct JointOrder {
    joints: Vec<NodeId>,
    paths: Vec<String>,
    indices: HashMap<NodeId, usize>,
}

impl JointOrder {
    fn new(scene: &Scene, skin: &Skin, ctx: &ExportContext<'_>) -> Result<Self, ExportError> {
        let mut order = Self {
            joints: Vec::new(),
            paths: Vec::new(),
            indices: HashMap::new(),
        };
        let mut parents = Vec::new();
        for &joint in &skin.joints {
            ctx.check_cancelled()?;
            // Include ancestors outside the influence palette to preserve local rest transforms.
            let mut current = Some(joint);
            while let Some(node) = current.filter(|node| !order.indices.contains_key(node)) {
                check_row(parents.len(), ctx)?;
                parents.push(node);
                current = scene[node].parent;
            }
            while let Some(node) = parents.pop() {
                check_row(order.joints.len(), ctx)?;
                let name = format!("Joint{}", node.0);
                let path = scene[node].parent.map_or_else(
                    || name.clone(),
                    |parent| format!("{}/{}", order.paths[order.indices[&parent]], name),
                );
                order.indices.insert(node, order.joints.len());
                order.joints.push(node);
                order.paths.push(path);
            }
        }
        Ok(order)
    }

    fn labels(&self, scene: &Scene) -> Vec<String> {
        self.joints
            .iter()
            .map(|&id| {
                scene[id]
                    .name
                    .as_deref()
                    .map_or_else(|| format!("Joint{}", id.0), str::to_owned)
            })
            .collect()
    }
}

fn joint_track<T>(
    joints: usize,
    times: Vec<f64>,
    mut sample: impl FnMut(usize, Option<f64>) -> T,
    encode: impl Fn(Vec<T>) -> Value,
    ctx: &ExportContext<'_>,
) -> Result<(Value, Vec<(f64, Value)>), ExportError> {
    let mut collect = |time| {
        let mut output = Vec::new();
        reserve(&mut output, joints)?;
        for row in 0..joints {
            check_row(row, ctx)?;
            output.push(sample(row, time));
        }
        Ok::<_, ExportError>(encode(output))
    };
    let default = collect(None)?;
    let mut samples = Vec::new();
    reserve(&mut samples, times.len())?;
    for time in times {
        samples.push((time, collect(Some(time))?));
    }
    Ok((default, samples))
}
