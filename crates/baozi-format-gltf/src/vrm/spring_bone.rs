//! Decode `VRMC_springBone` colliders and explicit, ordered joint chains.
//! Local collider and group indices are checked here. Node-space and ancestry
//! constraints are checked against the scene after node projection.

use std::{fmt, mem::size_of};

use baozi_core::{MetadataMap, MetadataValue, NodeId};
use baozi_import::{ImportError, util::alloc::try_reserve};
use serde::{Deserialize, Deserializer, de};

use super::{
    Reader, VrmCapsule, VrmCollider, VrmColliderGroup, VrmColliderShape, VrmPlane, VrmSphere,
    VrmSpring, VrmSpringBone, VrmSpringJoint, check_spec_version,
    value::{PayloadScratch, finite_array, nonnegative_f32, remove_keys, take_object, unit_f32},
};
use crate::integer;

pub(super) const NAME: &str = "VRMC_springBone";
pub(super) const EXTENDED_COLLIDER: &str = "VRMC_springBone_extended_collider";

pub(super) fn read(reader: &Reader<'_, '_>) -> Result<Option<VrmSpringBone>, ImportError> {
    reader
        .payload::<RawSpringBone>(reader.doc.extensions.as_ref(), NAME)?
        .map(|(raw, metadata, mut scratch)| raw.convert(metadata, reader, &mut scratch))
        .transpose()
}

#[derive(Deserialize)]
#[serde(rename = "VrmSpringBone", rename_all = "camelCase")]
struct RawSpringBone {
    spec_version: String,
    #[serde(default, deserialize_with = "nonempty_vec")]
    colliders: Vec<RawCollider>,
    #[serde(default)]
    collider_groups: Vec<RawColliderGroup>,
    #[serde(default)]
    springs: Vec<RawSpring>,
}

impl RawSpringBone {
    fn convert(
        self,
        mut metadata: MetadataMap,
        reader: &Reader<'_, '_>,
        scratch: &mut PayloadScratch,
    ) -> Result<VrmSpringBone, ImportError> {
        check_spec_version(NAME, &self.spec_version)?;
        // Spring links address the group table, and group links address the
        // collider table. Neither is indexed by the node that owns a collider.
        let collider_count = self.colliders.len();
        let group_count = self.collider_groups.len();
        scratch.retain(&[(self.spec_version.capacity(), 1)])?;
        let mut spring_bone = VrmSpringBone::new(self.spec_version);
        spring_bone.colliders = reader.rows(
            self.colliders,
            &mut metadata,
            "colliders",
            |raw, metadata| raw.convert(metadata, reader, scratch),
        )?;
        spring_bone.collider_groups = reader.rows(
            self.collider_groups,
            &mut metadata,
            "colliderGroups",
            |raw, metadata| raw.convert(metadata, collider_count, reader, scratch),
        )?;
        spring_bone.springs =
            reader.rows(self.springs, &mut metadata, "springs", |raw, metadata| {
                raw.convert(metadata, group_count, reader, scratch)
            })?;
        metadata.remove("specVersion");
        scratch.retain_metadata(&metadata, reader.ctx)?;
        spring_bone.metadata = metadata;
        Ok(spring_bone)
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmCollider")]
struct RawCollider {
    #[serde(deserialize_with = "integer::deserialize")]
    node: u32,
    #[serde(default)]
    shape: Option<RawColliderShape>,
    #[serde(default)]
    extensions: Option<RawColliderExtensions>,
}

#[derive(Deserialize)]
#[serde(rename = "VrmColliderExtensions")]
struct RawColliderExtensions {
    #[serde(rename = "VRMC_springBone_extended_collider")]
    extended_collider: Option<RawExtendedCollider>,
}

#[derive(Deserialize)]
#[serde(rename = "VrmExtendedCollider", rename_all = "camelCase")]
struct RawExtendedCollider {
    spec_version: String,
    shape: RawExtendedColliderShape,
}

#[derive(Deserialize)]
#[serde(rename = "VrmExtendedColliderShape")]
struct RawExtendedColliderShape {
    sphere: Option<RawExtendedSphere>,
    capsule: Option<RawExtendedCapsule>,
    plane: Option<RawPlane>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename = "VrmExtendedSphere")]
struct RawExtendedSphere {
    #[serde(deserialize_with = "finite_array")]
    offset: [f32; 3],
    #[serde(deserialize_with = "nonnegative_f32")]
    radius: f32,
    inside: bool,
}

#[derive(Default, Deserialize)]
#[serde(default, rename = "VrmExtendedCapsule")]
struct RawExtendedCapsule {
    #[serde(deserialize_with = "finite_array")]
    offset: [f32; 3],
    #[serde(deserialize_with = "nonnegative_f32")]
    radius: f32,
    #[serde(deserialize_with = "finite_array")]
    tail: [f32; 3],
    inside: bool,
}

#[derive(Deserialize)]
#[serde(default, rename = "VrmPlane")]
struct RawPlane {
    #[serde(deserialize_with = "finite_array")]
    offset: [f32; 3],
    #[serde(deserialize_with = "finite_array")]
    normal: [f32; 3],
}

impl Default for RawPlane {
    fn default() -> Self {
        Self {
            offset: [0.0; 3],
            normal: [0.0, 0.0, 1.0],
        }
    }
}

fn take_checked_object(
    map: &mut MetadataMap,
    key: &str,
    label: &str,
) -> Result<Option<MetadataMap>, ImportError> {
    match map.remove(key) {
        None => Ok(None),
        Some(MetadataValue::Map(object)) => Ok(Some(object)),
        Some(_) => Err(ImportError::invalid_data(format!(
            "{label} must be a JSON object"
        ))),
    }
}

impl RawCollider {
    fn convert(
        self,
        mut metadata: MetadataMap,
        reader: &Reader<'_, '_>,
        scratch: &mut PayloadScratch,
    ) -> Result<VrmCollider, ImportError> {
        let fallback_meta =
            take_checked_object(&mut metadata, "shape", "VRMC_springBone collider shape")?;
        let mut extensions_meta = take_checked_object(
            &mut metadata,
            "extensions",
            "VRMC_springBone collider extensions",
        )?
        .unwrap_or_default();
        let extended_meta =
            take_checked_object(&mut extensions_meta, EXTENDED_COLLIDER, EXTENDED_COLLIDER)?;
        if !extensions_meta.is_empty() {
            metadata.insert("extensions".into(), MetadataValue::Map(extensions_meta));
        }

        let (shape, extended_fallback, extended_metadata) = if let Some(extended) = self
            .extensions
            .and_then(|extensions| extensions.extended_collider)
        {
            let ext_meta = extended_meta.ok_or_else(|| {
                ImportError::invalid_data(format!("{EXTENDED_COLLIDER} must be a JSON object"))
            })?;
            let fallback = match self.shape {
                Some(fallback) if fallback.sphere.is_some() || fallback.capsule.is_some() => {
                    let fb_meta = fallback_meta.unwrap_or_default();
                    Some(fallback.convert(fb_meta, reader, scratch)?)
                }
                _ => None,
            };
            let (shape, retained_ext_meta) = extended.convert(ext_meta, reader, scratch)?;
            (shape, fallback, Some(retained_ext_meta))
        } else {
            let fallback = self.shape.ok_or_else(|| {
                ImportError::invalid_data("VRMC_springBone collider requires a shape")
            })?;
            let fb_meta = fallback_meta.ok_or_else(|| {
                ImportError::invalid_data("VRMC_springBone collider shape must be a JSON object")
            })?;
            (fallback.convert(fb_meta, reader, scratch)?, None, None)
        };
        metadata.remove("node");
        scratch.retain_metadata(&metadata, reader.ctx)?;
        let mut collider = VrmCollider::new(NodeId(self.node), shape);
        collider.extended_fallback = extended_fallback;
        collider.extended_metadata = extended_metadata;
        collider.metadata = metadata;
        Ok(collider)
    }
}

impl RawExtendedCollider {
    fn convert(
        self,
        mut metadata: MetadataMap,
        reader: &Reader<'_, '_>,
        scratch: &mut PayloadScratch,
    ) -> Result<(VrmColliderShape, MetadataMap), ImportError> {
        check_spec_version(EXTENDED_COLLIDER, &self.spec_version)?;
        let shape_meta = take_checked_object(
            &mut metadata,
            "shape",
            "VRMC_springBone_extended_collider shape",
        )?
        .ok_or_else(|| {
            ImportError::invalid_data(
                "VRMC_springBone_extended_collider shape must be a JSON object",
            )
        })?;
        metadata.remove("specVersion");
        let shape = self.shape.convert(shape_meta, reader, scratch)?;
        scratch.retain_metadata(&metadata, reader.ctx)?;
        Ok((shape, metadata))
    }
}

impl RawExtendedColliderShape {
    fn convert(
        self,
        mut metadata: MetadataMap,
        reader: &Reader<'_, '_>,
        scratch: &mut PayloadScratch,
    ) -> Result<VrmColliderShape, ImportError> {
        let count = usize::from(self.sphere.is_some())
            + usize::from(self.capsule.is_some())
            + usize::from(self.plane.is_some());
        if count != 1 {
            return Err(ImportError::invalid_data(
                "VRMC_springBone_extended_collider shape must specify exactly one sphere, capsule, or plane",
            ));
        }
        let sphere_meta = take_checked_object(
            &mut metadata,
            "sphere",
            "VRMC_springBone_extended_collider sphere",
        )?;
        let capsule_meta = take_checked_object(
            &mut metadata,
            "capsule",
            "VRMC_springBone_extended_collider capsule",
        )?;
        let plane_meta = take_checked_object(
            &mut metadata,
            "plane",
            "VRMC_springBone_extended_collider plane",
        )?;
        let sphere = self
            .sphere
            .map(|raw| {
                let mut m = sphere_meta.ok_or_else(|| {
                    ImportError::invalid_data(
                        "VRMC_springBone_extended_collider sphere must be a JSON object",
                    )
                })?;
                remove_keys(&mut m, &["offset", "radius", "inside"]);
                let mut out = VrmSphere::new(raw.offset, raw.radius).with_inside(raw.inside);
                out.metadata = m;
                Ok::<_, ImportError>(out)
            })
            .transpose()?;
        let capsule = self
            .capsule
            .map(|raw| {
                let mut m = capsule_meta.ok_or_else(|| {
                    ImportError::invalid_data(
                        "VRMC_springBone_extended_collider capsule must be a JSON object",
                    )
                })?;
                remove_keys(&mut m, &["offset", "radius", "tail", "inside"]);
                let mut out =
                    VrmCapsule::new(raw.offset, raw.radius, raw.tail).with_inside(raw.inside);
                out.metadata = m;
                Ok::<_, ImportError>(out)
            })
            .transpose()?;
        let plane = self
            .plane
            .map(|raw| {
                let mut m = plane_meta.ok_or_else(|| {
                    ImportError::invalid_data(
                        "VRMC_springBone_extended_collider plane must be a JSON object",
                    )
                })?;
                let peak = raw
                    .normal
                    .into_iter()
                    .map(|v| f64::from(v).abs())
                    .fold(0.0_f64, f64::max);
                if peak == 0.0 || !peak.is_finite() {
                    return Err(ImportError::invalid_data(
                        "VRMC_springBone_extended_collider plane normal must be nonzero",
                    ));
                }
                remove_keys(&mut m, &["offset", "normal"]);
                let mut out = VrmPlane::new(raw.offset, raw.normal);
                out.metadata = m;
                Ok::<_, ImportError>(out)
            })
            .transpose()?;
        if let Some(sphere) = &sphere {
            scratch.retain_metadata(&sphere.metadata, reader.ctx)?;
        }
        if let Some(capsule) = &capsule {
            scratch.retain_metadata(&capsule.metadata, reader.ctx)?;
        }
        if let Some(plane) = &plane {
            scratch.retain_metadata(&plane.metadata, reader.ctx)?;
        }
        scratch.retain_metadata(&metadata, reader.ctx)?;
        let mut shape = if let Some(plane) = plane {
            VrmColliderShape::from_plane(plane)
        } else {
            VrmColliderShape::new(sphere, capsule)
        };
        shape.metadata = metadata;
        Ok(shape)
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmColliderShape")]
struct RawColliderShape {
    sphere: Option<RawSphere>,
    capsule: Option<RawCapsule>,
}

impl RawColliderShape {
    fn convert(
        self,
        mut metadata: MetadataMap,
        reader: &Reader<'_, '_>,
        scratch: &mut PayloadScratch,
    ) -> Result<VrmColliderShape, ImportError> {
        if self.sphere.is_some() == self.capsule.is_some() {
            return Err(ImportError::invalid_data(
                "VRMC_springBone collider shape must specify exactly one sphere or capsule",
            ));
        }
        let sphere = take_object(&mut metadata, "sphere");
        let capsule = take_object(&mut metadata, "capsule");
        let sphere = self.sphere.map(|raw| raw.convert(sphere));
        let capsule = self.capsule.map(|raw| raw.convert(capsule));
        if let Some(sphere) = &sphere {
            scratch.retain_metadata(&sphere.metadata, reader.ctx)?;
        }
        if let Some(capsule) = &capsule {
            scratch.retain_metadata(&capsule.metadata, reader.ctx)?;
        }
        scratch.retain_metadata(&metadata, reader.ctx)?;
        let mut shape = VrmColliderShape::new(sphere, capsule);
        shape.metadata = metadata;
        Ok(shape)
    }
}

#[derive(Default, Deserialize)]
#[serde(default, rename = "VrmSphere")]
struct RawSphere {
    #[serde(deserialize_with = "finite_array")]
    offset: [f32; 3],
    #[serde(deserialize_with = "nonnegative_f32")]
    radius: f32,
}

impl RawSphere {
    fn convert(self, mut metadata: MetadataMap) -> VrmSphere {
        remove_keys(&mut metadata, &["offset", "radius"]);
        let mut sphere = VrmSphere::new(self.offset, self.radius);
        sphere.metadata = metadata;
        sphere
    }
}

#[derive(Default, Deserialize)]
#[serde(default, rename = "VrmCapsule")]
struct RawCapsule {
    #[serde(deserialize_with = "finite_array")]
    offset: [f32; 3],
    #[serde(deserialize_with = "nonnegative_f32")]
    radius: f32,
    #[serde(deserialize_with = "finite_array")]
    tail: [f32; 3],
}

impl RawCapsule {
    fn convert(self, mut metadata: MetadataMap) -> VrmCapsule {
        remove_keys(&mut metadata, &["offset", "radius", "tail"]);
        let mut capsule = VrmCapsule::new(self.offset, self.radius, self.tail);
        capsule.metadata = metadata;
        capsule
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmColliderGroup")]
struct RawColliderGroup {
    name: Option<String>,
    #[serde(deserialize_with = "nonempty_indices")]
    colliders: Vec<u32>,
}

impl RawColliderGroup {
    fn convert(
        self,
        mut metadata: MetadataMap,
        collider_count: usize,
        reader: &Reader<'_, '_>,
        scratch: &mut PayloadScratch,
    ) -> Result<VrmColliderGroup, ImportError> {
        check_links(
            reader,
            &self.colliders,
            collider_count,
            "VRM spring collider",
        )?;
        scratch.retain(&[
            (self.name.as_ref().map_or(0, String::capacity), 1),
            (self.colliders.capacity(), size_of::<u32>()),
        ])?;
        remove_keys(&mut metadata, &["name", "colliders"]);
        scratch.retain_metadata(&metadata, reader.ctx)?;
        let mut group = VrmColliderGroup::new(self.colliders);
        group.name = self.name;
        group.metadata = metadata;
        Ok(group)
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmSpring", rename_all = "camelCase")]
struct RawSpring {
    name: Option<String>,
    #[serde(deserialize_with = "nonempty_vec")]
    joints: Vec<RawSpringJoint>,
    #[serde(default, deserialize_with = "indices")]
    collider_groups: Vec<u32>,
    #[serde(default, deserialize_with = "integer::optional")]
    center: Option<u32>,
}

impl RawSpring {
    fn convert(
        self,
        mut metadata: MetadataMap,
        group_count: usize,
        reader: &Reader<'_, '_>,
        scratch: &mut PayloadScratch,
    ) -> Result<VrmSpring, ImportError> {
        check_links(
            reader,
            &self.collider_groups,
            group_count,
            "VRM spring collider group",
        )?;
        let joints = reader.rows(self.joints, &mut metadata, "joints", |raw, metadata| {
            let joint = raw.convert(metadata);
            scratch.retain_metadata(&joint.metadata, reader.ctx)?;
            Ok(joint)
        })?;
        scratch.retain(&[
            (self.name.as_ref().map_or(0, String::capacity), 1),
            (self.collider_groups.capacity(), size_of::<u32>()),
        ])?;
        remove_keys(&mut metadata, &["name", "colliderGroups", "center"]);
        scratch.retain_metadata(&metadata, reader.ctx)?;
        let mut spring = VrmSpring::new(joints);
        spring.name = self.name;
        spring.collider_groups = self.collider_groups;
        // VRM 1.0 omits center instead of using the legacy -1 sentinel.
        // It must be the first joint or an ancestor, not on or below another chain.
        spring.center = self.center.map(NodeId);
        spring.metadata = metadata;
        Ok(spring)
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmSpringJoint", rename_all = "camelCase")]
struct RawSpringJoint {
    #[serde(deserialize_with = "integer::deserialize")]
    node: u32,
    #[serde(default, deserialize_with = "nonnegative_f32")]
    hit_radius: f32,
    #[serde(default = "unit_stiffness", deserialize_with = "nonnegative_f32")]
    stiffness: f32,
    #[serde(default, deserialize_with = "nonnegative_f32")]
    gravity_power: f32,
    #[serde(default = "down_gravity", deserialize_with = "finite_array")]
    gravity_dir: [f32; 3],
    #[serde(default = "default_drag_force", deserialize_with = "unit_f32")]
    drag_force: f32,
}

impl RawSpringJoint {
    fn convert(self, mut metadata: MetadataMap) -> VrmSpringJoint {
        remove_keys(
            &mut metadata,
            &[
                "node",
                "hitRadius",
                "stiffness",
                "gravityPower",
                "gravityDir",
                "dragForce",
            ],
        );
        let mut joint = VrmSpringJoint::new(NodeId(self.node));
        joint.hit_radius = self.hit_radius;
        joint.stiffness = self.stiffness;
        joint.gravity_power = self.gravity_power;
        joint.gravity_dir = self.gravity_dir;
        joint.drag_force = self.drag_force;
        joint.metadata = metadata;
        joint
    }
}

fn check_links(
    reader: &Reader<'_, '_>,
    links: &[u32],
    count: usize,
    kind: &str,
) -> Result<(), ImportError> {
    for &index in links {
        reader.ctx.check_cancelled()?;
        if index as usize >= count {
            return Err(ImportError::invalid_data(format!(
                "{kind} index {index} is out of range"
            )));
        }
    }
    Ok(())
}

fn unit_stiffness() -> f32 {
    1.0
}

fn down_gravity() -> [f32; 3] {
    [0.0, -1.0, 0.0]
}

fn default_drag_force() -> f32 {
    0.5
}

fn nonempty_vec<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    input: D,
) -> Result<Vec<T>, D::Error> {
    require_nonempty(Vec::deserialize(input)?)
}

fn nonempty_indices<'de, D: Deserializer<'de>>(input: D) -> Result<Vec<u32>, D::Error> {
    require_nonempty(indices(input)?)
}

fn indices<'de, D: Deserializer<'de>>(input: D) -> Result<Vec<u32>, D::Error> {
    struct Indices;

    impl<'de> de::Visitor<'de> for Indices {
        type Value = Vec<u32>;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("a sequence")
        }

        fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut values = Vec::new();
            while let Some(integer::Integer(index)) = seq.next_element::<integer::Integer<u32>>()? {
                try_reserve(&mut values, 1, "VRM spring collider indices")
                    .map_err(de::Error::custom)?;
                values.push(index);
            }
            Ok(values)
        }
    }

    input.deserialize_seq(Indices)
}

fn require_nonempty<T, E: de::Error>(values: Vec<T>) -> Result<Vec<T>, E> {
    if values.is_empty() {
        return Err(E::invalid_length(0, &"a non-empty VRM array"));
    }
    Ok(values)
}
