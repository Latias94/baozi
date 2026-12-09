use super::{RecipeBuilder, insert_named, normalize_numbers, normalize_transform};
use crate::error::ModelError;
use crate::ops::subdivide::{CreaseRule, SubdivisionScheme};
use crate::recipe::{
    AttachToParent, AxisAlign, CollisionProxyKind, ExternalCleanupStep, InstanceNode,
    JointAuthoringDef, MotionDef, NodeDef, OscillationChannel, Recipe, RigidBodyDef, TransformDef,
};
use crate::rig::{SkeletonDef, SkinBindDef, WeightStrategy};
use crate::selector::{FaceSelector, SelectorAssertion};
use crate::socket::SocketRef;
use crate::texture::TextureDef;

impl RecipeBuilder {
    /// Assigns one face provenance name to a definition or group.
    pub fn as_origin(
        self,
        name: impl Into<String>,
        source: impl Into<String>,
        origin: impl Into<String>,
    ) -> Self {
        self.define(
            name,
            NodeDef::AsOrigin {
                source: source.into(),
                origin: origin.into(),
            },
        )
    }

    /// Defines an inset with setback and signed cap depth in meters.
    #[allow(
        clippy::too_many_arguments,
        reason = "matches the recipe operation fields"
    )]
    pub fn inset_faces(
        self,
        name: impl Into<String>,
        source: impl Into<String>,
        selector: FaceSelector,
        distance: f64,
        depth: f64,
        individual: bool,
        assertion: SelectorAssertion,
    ) -> Self {
        self.define(
            name,
            NodeDef::InsetFaces {
                source: source.into(),
                selector,
                distance,
                depth,
                individual,
                assertion,
            },
        )
    }

    /// Defines an extrusion with signed distance in meters and a cap scale.
    #[allow(
        clippy::too_many_arguments,
        reason = "matches the recipe operation fields"
    )]
    pub fn extrude_faces(
        self,
        name: impl Into<String>,
        source: impl Into<String>,
        selector: FaceSelector,
        distance: f64,
        scale: f64,
        individual: bool,
        assertion: SelectorAssertion,
    ) -> Self {
        self.define(
            name,
            NodeDef::ExtrudeFaces {
                source: source.into(),
                selector,
                distance,
                scale,
                individual,
                assertion,
            },
        )
    }

    /// Aligns a source's bounds to a target on one or more specified axes.
    pub fn align(
        self,
        name: impl Into<String>,
        source: impl Into<String>,
        target: impl Into<String>,
        x: Option<AxisAlign>,
        y: Option<AxisAlign>,
        z: Option<AxisAlign>,
    ) -> Self {
        self.define(
            name,
            NodeDef::Align {
                source: source.into(),
                target: target.into(),
                x,
                y,
                z,
            },
        )
    }

    /// Defines an external scene with ordered host cleanup steps.
    pub fn condition_external(
        self,
        name: impl Into<String>,
        source: impl Into<String>,
        steps: Vec<ExternalCleanupStep>,
    ) -> Self {
        self.define(
            name,
            NodeDef::ConditionExternal {
                source: source.into(),
                steps,
            },
        )
    }

    /// Fits a definition to a longest extent or a box in meters. Supply exactly one.
    pub fn fit_bounds(
        self,
        name: impl Into<String>,
        source: impl Into<String>,
        target_extent_m: Option<f64>,
        fit_box_m: Option<[f64; 3]>,
        center_xz: bool,
        ground_y: bool,
    ) -> Self {
        self.define(
            name,
            NodeDef::FitBounds {
                source: source.into(),
                target_extent_m,
                fit_box_m,
                center_xz,
                ground_y,
            },
        )
    }

    /// Defines a closed proxy around the source bounds and a margin in meters.
    pub fn collision_proxy(
        self,
        name: impl Into<String>,
        source: impl Into<String>,
        kind: CollisionProxyKind,
        margin_m: f64,
        segments: u32,
    ) -> Self {
        self.define(
            name,
            NodeDef::CollisionProxy {
                source: source.into(),
                kind,
                margin_m,
                segments,
            },
        )
    }

    /// Defines a subdivided surface with optional semi-sharp creases.
    pub fn subdivide(
        self,
        name: impl Into<String>,
        source: impl Into<String>,
        levels: u32,
        scheme: SubdivisionScheme,
        creases: Vec<CreaseRule>,
        smooth_normals: bool,
    ) -> Self {
        self.define(
            name,
            NodeDef::Subdivide {
                source: source.into(),
                levels,
                scheme,
                creases,
                smooth_normals,
            },
        )
    }

    /// Defines a stack, with optional names enabling hierarchical animation.
    pub fn place_on_top(
        self,
        name: impl Into<String>,
        target: impl Into<String>,
        child: impl Into<String>,
        gap: f64,
        names: [Option<String>; 2],
    ) -> Self {
        let [target_name, child_name] = names;
        self.define(
            name,
            NodeDef::PlaceOnTop {
                target: target.into(),
                child: child.into(),
                gap,
                center_xy: None,
                target_name,
                child_name,
            },
        )
    }

    /// Defines a socket assembly, with optional names enabling hierarchical animation.
    pub fn attach_socket(
        self,
        name: impl Into<String>,
        target: impl Into<String>,
        child: impl Into<String>,
        sockets: [SocketRef; 2],
        names: [Option<String>; 2],
    ) -> Self {
        let [target_name, child_name] = names;
        let [target_socket, child_socket] = sockets;
        self.define(
            name,
            NodeDef::AttachSocket {
                target: target.into(),
                target_socket,
                child: child.into(),
                child_socket,
                target_name,
                child_name,
            },
        )
    }

    /// Registers a named procedural texture used by material bindings.
    pub fn texture(
        mut self,
        name: impl Into<String>,
        texture: impl Into<crate::recipe::TextureDef>,
    ) -> Self {
        insert_named(
            &mut self.recipe.textures,
            &mut self.error,
            name.into(),
            texture.into(),
        );
        self
    }

    /// Registers a named joint forest for reuse by skinned placements.
    pub fn skeleton(mut self, name: impl Into<String>, skeleton: SkeletonDef) -> Self {
        insert_named(
            &mut self.recipe.skeletons,
            &mut self.error,
            name.into(),
            skeleton,
        );
        self
    }

    /// Appends a procedural animation motion.
    pub fn motion(mut self, motion: MotionDef) -> Self {
        self.recipe.motions.push(motion);
        self
    }
}

impl InstanceNode {
    /// Names the placement so an animation track can target it.
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Sets the transform relative to the placement's parent.
    pub fn transformed(mut self, transform: TransformDef) -> Self {
        self.transform = transform;
        self
    }

    /// Grounds the transformed placement on its parent's `Y = 0` plane.
    pub fn grounded(mut self) -> Self {
        self.ground = true;
        self
    }

    /// Overrides the placement's material with a named recipe material.
    pub fn with_material(mut self, material: impl Into<String>) -> Self {
        self.material = Some(material.into());
        self
    }

    /// Appends a child placement relative to this placement's frame.
    pub fn with_child(mut self, child: Self) -> Self {
        self.children.push(child);
        self
    }

    /// Assigns a rigid body to this placement.
    pub fn with_rigid_body(mut self, body: RigidBodyDef) -> Self {
        self.rigid_body = Some(body);
        self
    }

    /// Connects this placement to its parent link by a joint.
    pub fn with_joint(mut self, joint: JointAuthoringDef) -> Self {
        self.joint = Some(joint);
        self
    }

    /// Assigns collision-only geometry from a named definition.
    pub fn with_collision(mut self, source: impl Into<String>) -> Self {
        self.collision = Some(source.into());
        self
    }

    /// Attaches this placement to its parent's source geometry.
    pub fn attached(mut self, attach: AttachToParent) -> Self {
        self.attach = Some(attach);
        self
    }

    /// Binds this placement's mesh to a recipe skeleton or a live external skin.
    pub fn skinned(mut self, skin: SkinBindDef) -> Self {
        self.skin = Some(skin);
        self
    }
}

pub(super) fn normalize_assets(recipe: &mut Recipe) -> Result<(), ModelError> {
    for (name, texture) in recipe.textures.iter_mut() {
        texture.validate().map_err(|error| error.at_node(name))?;
        match texture {
            crate::recipe::TextureDef::Procedural(
                TextureDef::PerlinFbm {
                    color_a, color_b, ..
                }
                | TextureDef::WorleyCells {
                    color_a, color_b, ..
                },
            ) => normalize_numbers(color_a.iter_mut().chain(color_b))?,
            crate::recipe::TextureDef::ExternalSvg { background, .. } => {
                normalize_numbers(background.iter_mut().flatten())?;
            }
            _ => {}
        }
    }
    for skeleton in recipe.skeletons.values_mut() {
        for joint in &mut skeleton.joints {
            normalize_transform(&mut joint.transform)?;
        }
    }
    for motion in &mut recipe.motions {
        match motion {
            MotionDef::Spin {
                axis,
                start_time,
                duration,
                start_angle_deg,
                angle_deg,
                max_step_deg,
                ..
            } => {
                normalize_numbers(axis.iter_mut().chain([
                    start_time,
                    duration,
                    start_angle_deg,
                    angle_deg,
                    max_step_deg,
                ]))?;
            }
            MotionDef::Oscillate {
                channel,
                start_time,
                duration,
                amplitude,
                cycles,
                phase_deg,
                ..
            } => {
                let axis = match channel {
                    OscillationChannel::Rotate { axis }
                    | OscillationChannel::Translate { axis }
                    | OscillationChannel::Scale { axis } => axis,
                };
                normalize_numbers(
                    axis.iter_mut()
                        .chain([start_time, duration, amplitude, cycles, phase_deg]),
                )?;
            }
            MotionDef::Orbit {
                center,
                axis,
                start_time,
                duration,
                angle_deg,
                ..
            } => {
                normalize_numbers(
                    center
                        .iter_mut()
                        .chain(axis)
                        .chain([start_time, duration, angle_deg]),
                )?;
            }
        }
    }
    Ok(())
}

pub(super) fn normalize_skin(skin: &mut SkinBindDef) -> Result<(), ModelError> {
    skin.validate_source()?;
    match &mut skin.weights {
        WeightStrategy::AxisGradient { axis, stops, .. } => normalize_numbers(
            axis.iter_mut()
                .chain(stops.iter_mut().map(|stop| &mut stop.coord)),
        ),
        WeightStrategy::BoneProximity { falloff, .. } => normalize_numbers([falloff]),
        _ => Ok(()),
    }
}
