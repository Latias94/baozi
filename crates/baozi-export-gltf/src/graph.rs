pub(crate) mod baozi_extras;

use baozi_core::{
    AuthoredTransform, Camera, CameraProjection, Light, LightKind, LocalAxes, Mat4, MeshInstance,
    MetadataMap, MetadataValue, Quat, Scene,
};
use glam::{DMat3, DQuat, DVec3};
use serde_json::{Map, Value, json};

use super::{
    Builder, GltfExtensionTarget as Target, UNIT_LENGTH_TOLERANCE, extension,
    extension_metadata_key, geometry::MeshVariants, metadata_value, object_extras, vector_length,
};
use baozi_export::ExportError;

pub(super) const LIGHTS: &str = "KHR_lights_punctual";
pub(super) const VISIBILITY: &str = "KHR_node_visibility";
pub(super) const VISIBILITY_EXTRAS: &str = "gltf.node_visibility.extras";
const INSTANCING: &str = "EXT_mesh_gpu_instancing";
// Match the Exact glTF reader's length tolerance for node TRS.
const NODE_ROTATION_LENGTH_TOLERANCE: f64 = 8.0 * f32::EPSILON as f64;

pub(super) struct Graph {
    pub nodes: Vec<Map<String, Value>>,
    pub instance_nodes: Vec<Vec<usize>>,
    pub camera_ids: Vec<Option<usize>>,
    pub light_ids: Vec<Option<usize>>,
    roots: Vec<usize>,
}

impl Graph {
    pub fn write<'scene>(
        builder: &mut Builder<'scene, '_>,
        scene: &'scene Scene,
        meshes: &[MeshVariants],
    ) -> Result<Self, ExportError> {
        let mut graph = Self {
            nodes: Vec::with_capacity(scene.nodes.len()),
            roots: scene.roots.iter().map(|root| root.index()).collect(),
            instance_nodes: vec![Vec::new(); scene.mesh_instances.len()],
            camera_ids: Vec::with_capacity(scene.cameras.len()),
            light_ids: Vec::with_capacity(scene.lights.len()),
        };
        for (id, node) in scene.nodes_iter() {
            builder.ctx.check_cancelled()?;
            let mut output = builder.host_object(
                Some(Target::Node(id)),
                node.name.as_deref(),
                &node.metadata,
                "node",
            )?;
            baozi_extras::write_node(&mut output, node.is_site);
            builder.attach_xmp(&mut output, &node.metadata, &format!("node {}", id.index()))?;
            transform(builder, &mut output, node.transform)?;
            let mut visibility = Map::new();
            if !node.visible {
                visibility.insert("visible".into(), Value::Bool(false));
            }
            if let Some(extras) = node.metadata.get(VISIBILITY_EXTRAS) {
                visibility.insert("extras".into(), metadata_value(builder.ctx, extras)?);
            }
            if !visibility.is_empty() {
                builder.extend(VISIBILITY);
                extension(&mut output, VISIBILITY, Value::Object(visibility));
            }
            if !node.children.is_empty() {
                output.insert(
                    "children".into(),
                    Value::Array(node.children.iter().map(|id| json!(id.0)).collect()),
                );
            }
            graph.nodes.push(output);
        }

        let mut cameras = Vec::with_capacity(scene.cameras.len());
        for camera in &scene.cameras {
            builder.ctx.check_cancelled()?;
            let id = cameras.len();
            let payload = write_camera(builder, id, camera)?;
            graph.camera_ids.push(payload.as_ref().map(|_| id));
            if let Some(payload) = payload {
                cameras.push(Value::Object(payload));
            } else {
                builder.omit_extension_host(Target::Camera(id))?;
            }
        }
        builder.array("cameras", cameras);

        let mut lights = Vec::with_capacity(scene.lights.len());
        for light in &scene.lights {
            builder.ctx.check_cancelled()?;
            let id = lights.len();
            let payload = write_light(builder, id, light)?;
            graph.light_ids.push(payload.as_ref().map(|_| id));
            if let Some(payload) = payload {
                lights.push(Value::Object(payload));
            } else {
                builder.omit_extension_host(Target::Light(id))?;
            }
        }
        if !lights.is_empty() {
            builder.root_extension(LIGHTS, json!({"lights": lights}));
        }
        let skins = graph.write_skins(builder, scene)?;
        builder.array("skins", skins);

        for (index, node) in scene.nodes.iter().enumerate() {
            builder.ctx.check_cancelled()?;
            for &instance in &node.mesh_instances {
                builder.ctx.check_cancelled()?;
                let source = &scene[instance];
                if source.collision_role.is_visual()
                    && let Some(mesh) = meshes[source.mesh.index()].index(source.skin.is_some())
                {
                    graph.instance_nodes[instance.index()] =
                        graph.place_mesh(builder, index, mesh, source)?;
                }
            }
            for &camera in &node.cameras {
                let Some(camera_id) = graph.camera_ids[camera.index()] else {
                    continue;
                };
                let local = camera_axes(&scene[camera]);
                let host = graph.attachment_host(
                    builder,
                    index,
                    local,
                    graph.nodes[index].contains_key("camera"),
                )?;
                graph.nodes[host].insert("camera".into(), json!(camera_id));
            }
            for &light in &node.lights {
                let Some(light_id) = graph.light_ids[light.index()] else {
                    continue;
                };
                let light = &scene[light];
                let local = if matches!(light.kind, LightKind::Point { .. }) {
                    LocalAxes::default()
                } else {
                    light.local_axes
                };
                let already = graph.nodes[index]
                    .get("extensions")
                    .is_some_and(|extensions| extensions.get(LIGHTS).is_some());
                let host = graph.attachment_host(builder, index, local, already)?;
                extension(&mut graph.nodes[host], LIGHTS, json!({"light": light_id}));
            }
        }
        for (source, mapping) in scene.meshes.iter().zip(meshes) {
            builder.ctx.check_cancelled()?;
            if !mapping.placed
                && let Some(mesh) = mapping.index(false)
            {
                let index = graph.nodes.len();
                let mut node = Map::new();
                if let Some(name) = &source.name {
                    node.insert("name".into(), json!(name));
                }
                node.insert("mesh".into(), json!(mesh));
                graph.nodes.push(node);
                graph.roots.push(index);
            }
        }
        Ok(graph)
    }

    fn write_skins<'scene>(
        &mut self,
        builder: &mut Builder<'scene, '_>,
        scene: &'scene Scene,
    ) -> Result<Vec<Value>, ExportError> {
        let skin_ids = &builder.resources.skins;
        if skin_ids.iter().all(Option::is_none) {
            return Ok(Vec::new());
        }
        let hierarchy = hierarchy_ranges(scene);
        let mut skins = Vec::with_capacity(scene.skins.len());
        let mut common_root_needed = false;
        for (skin, &index) in scene.skins.iter().zip(skin_ids) {
            builder.ctx.check_cancelled()?;
            let Some(index) = index else {
                continue;
            };
            let mut output = builder.host_object(
                Some(Target::Skin(index)),
                skin.name.as_deref(),
                &skin.metadata,
                "skin",
            )?;
            let joints: Vec<_> = skin.joints.iter().map(|joint| joint.0).collect();
            let root = hierarchy[skin.joints[0].index()].root;
            common_root_needed |= skin
                .joints
                .iter()
                .any(|joint| hierarchy[joint.index()].root != root);
            if let Some(skeleton) = skin.skeleton {
                let subtree = &hierarchy[skeleton.index()].subtree;
                if skin
                    .joints
                    .iter()
                    .all(|joint| subtree.contains(&hierarchy[joint.index()].subtree.start))
                {
                    output.insert("skeleton".into(), json!(skeleton.0));
                } else {
                    builder.ctx.warn_loss(
                        "gltf.skin_skeleton",
                        "omitted skeleton that is not a common ancestor of the skin's joints",
                    )?;
                }
            }
            let matrices: Vec<[f32; 16]> = skin
                .inverse_bind_matrices
                .iter()
                .map(|matrix| flatten(*matrix))
                .collect();
            let accessor = builder.f32_rows(&matrices, "MAT4", None)?;
            output.insert("joints".into(), json!(joints));
            output.insert(
                "inverseBindMatrices".into(),
                json!(builder.accessor(accessor)),
            );
            skins.push(Value::Object(output));
        }
        if common_root_needed {
            let root = self.nodes.len();
            self.nodes
                .push(Map::from_iter([("children".into(), json!(self.roots))]));
            self.roots = vec![root];
        }
        Ok(skins)
    }

    fn place_mesh(
        &mut self,
        builder: &mut Builder<'_, '_>,
        owner: usize,
        mesh: usize,
        instance: &MeshInstance,
    ) -> Result<Vec<usize>, ExportError> {
        let mut metadata = Map::new();
        for (key, value) in &instance.metadata {
            if extension_metadata_key(key) {
                builder.warn_extension_metadata("mesh instance", key)?;
            } else {
                metadata.insert(key.clone(), metadata_value(builder.ctx, value)?);
            }
        }
        let placement = |graph: &mut Self,
                         builder: &mut Builder<'_, '_>,
                         transform_override: Option<AuthoredTransform>|
         -> Result<usize, ExportError> {
            let separate = transform_override.is_some() || graph.nodes[owner].contains_key("mesh");
            let host = if separate {
                let mut child = Map::new();
                if let Some(local) = transform_override {
                    transform(builder, &mut child, local)?;
                }
                graph.child(owner, child)
            } else {
                owner
            };
            let node = &mut graph.nodes[host];
            node.insert("mesh".into(), json!(mesh));
            baozi_extras::write_roles(node, instance.collision_role);
            if let Some(skin) = instance.skin {
                let index = builder.resources.skins[skin.index()].expect("retained instance skin");
                node.insert("skin".into(), json!(index));
            }
            if let Some(weights) = instance
                .morph_weights
                .as_ref()
                .filter(|weights| !weights.is_empty())
            {
                node.insert("weights".into(), json!(weights));
            }
            if !metadata.is_empty() {
                let extras = object_extras(node);
                let value = Value::Object(metadata.clone());
                match extras.entry("baoziInstanceMetadata") {
                    serde_json::map::Entry::Vacant(entry) => {
                        entry.insert(value);
                    }
                    serde_json::map::Entry::Occupied(entry) if entry.get() != &value => {
                        builder.ctx.warn_loss("gltf.instance_metadata", "node extras already use the Baozi instance metadata field; preserved the authored extras")?;
                    }
                    _ => {}
                }
            }
            Ok(host)
        };
        let transforms = match instance.instance_transforms.as_deref() {
            None => return Ok(vec![placement(self, builder, None)?]),
            Some([]) => {
                builder.ctx.warn_loss("gltf.zero_placements", "glTF has no zero-placement mesh instance; retained the mesh definition without drawing it")?;
                return Ok(Vec::new());
            }
            Some(transforms) => transforms,
        };
        if instance.skin.is_none()
            && transforms
                .iter()
                .any(|local| !matches!(local, AuthoredTransform::Trs { .. }))
        {
            return transforms
                .iter()
                .map(|&local| {
                    builder.ctx.check_cancelled()?;
                    placement(self, builder, Some(local))
                })
                .collect();
        }

        let mut translations = Vec::with_capacity(transforms.len());
        let mut rotations = Vec::with_capacity(transforms.len());
        let mut scales = Vec::with_capacity(transforms.len());
        for &local in transforms {
            builder.ctx.check_cancelled()?;
            let Some((translation, rotation, scale)) = instance_trs(local) else {
                builder.ctx.warn_loss("gltf.skinned_matrix_instance", "glTF requires skinned instance matrices to decompose exactly into TRS; exported the base skin placement")?;
                return Ok(vec![placement(self, builder, None)?]);
            };
            translations.push(translation);
            rotations.push(rotation);
            scales.push(scale);
        }
        let host = placement(self, builder, None)?;
        // Keep at least one accessor to carry the count of all-identity instances.
        let translations = builder.f32_rows(&translations, "VEC3", None)?;
        let rotations = builder.f32_rows(&rotations, "VEC4", None)?;
        let scales = builder.f32_rows(&scales, "VEC3", None)?;
        let attributes = json!({
            "TRANSLATION": builder.accessor(translations), "ROTATION": builder.accessor(rotations), "SCALE": builder.accessor(scales),
        });
        builder.require(INSTANCING);
        extension(
            &mut self.nodes[host],
            INSTANCING,
            json!({"attributes": attributes}),
        );
        Ok(vec![host])
    }

    fn child(&mut self, parent: usize, child: Map<String, Value>) -> usize {
        // Generated attachment nodes inherit visibility from their source node.
        let index = self.nodes.len();
        self.nodes.push(child);
        let children = self.nodes[parent]
            .entry("children")
            .or_insert_with(|| Value::Array(Vec::new()));
        children
            .as_array_mut()
            .expect("node children array")
            .push(json!(index));
        index
    }

    fn attachment_host(
        &mut self,
        builder: &mut Builder<'_, '_>,
        owner: usize,
        axes: LocalAxes,
        occupied: bool,
    ) -> Result<usize, ExportError> {
        let local = LocalAxes::default();
        if !occupied && axes == local {
            return Ok(owner);
        }
        let mut child = Map::new();
        if axes != local {
            let up = axes.up.as_vec3();
            let back = -axes.forward.as_vec3();
            let right = up.cross(back);
            if right != axes.right.as_vec3() {
                builder.ctx.warn_loss(
                    "gltf.optics_basis",
                    "glTF camera and light axes require a right-handed basis",
                )?;
            }
            let matrix = Mat4::from_cols_array_2d([
                [right.x, right.y, right.z, 0.0],
                [up.x, up.y, up.z, 0.0],
                [back.x, back.y, back.z, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ]);
            child.insert("matrix".into(), json!(flatten(matrix)));
        }
        Ok(self.child(owner, child))
    }

    pub fn finish<'scene>(
        self,
        builder: &mut Builder<'scene, '_>,
        scene: &'scene Scene,
    ) -> Result<(), ExportError> {
        builder.array("nodes", self.nodes.into_iter().map(Value::Object).collect());
        static EMPTY: MetadataMap = MetadataMap::new();
        let metadata = match scene.metadata.get("gltf.scene") {
            Some(MetadataValue::Map(metadata)) => metadata,
            _ => &EMPTY,
        };
        let mut output = builder.scene_object(scene.name.as_deref(), metadata)?;
        if !self.roots.is_empty() {
            output.insert("nodes".into(), json!(self.roots));
        }
        builder.array("scenes", vec![Value::Object(output)]);
        builder.root.insert("scene".into(), json!(0));
        Ok(())
    }
}

#[derive(Clone, Default)]
struct HierarchyRange {
    root: usize,
    subtree: std::ops::Range<usize>,
}

fn hierarchy_ranges(scene: &Scene) -> Vec<HierarchyRange> {
    let mut ranges = vec![HierarchyRange::default(); scene.nodes.len()];
    let mut stack: Vec<_> = scene
        .roots
        .iter()
        .map(|&root| (root, root, false))
        .collect();
    let mut next = 0;
    while let Some((node, root, exit)) = stack.pop() {
        let current = &mut ranges[node.index()];
        if exit {
            current.subtree.end = next;
        } else {
            current.root = root.index();
            current.subtree.start = next;
            next += 1;
            stack.push((node, root, true));
            stack.extend(
                scene[node]
                    .children
                    .iter()
                    .map(|&child| (child, root, false)),
            );
        }
    }
    ranges
}

fn write_camera<'scene>(
    builder: &mut Builder<'scene, '_>,
    index: usize,
    camera: &'scene Camera,
) -> Result<Option<Map<String, Value>>, ExportError> {
    let mut output = builder.host_object(
        Some(Target::Camera(index)),
        camera.name.as_deref(),
        &camera.metadata,
        "camera",
    )?;
    if let Some(optics) = camera.physical_optics {
        object_extras(&mut output).insert("baoziPhysicalOptics".into(), json!({
            "focalLengthMm": optics.focal_length_mm, "sensorWidthMm": optics.sensor_width_mm, "sensorHeightMm": optics.sensor_height_mm,
        }));
    }
    match camera.projection {
        CameraProjection::Perspective {
            yfov,
            aspect_ratio,
            znear,
            zfar,
        } => {
            let mut fields = json!({"yfov": yfov, "znear": znear});
            if let Some(aspect_ratio) = aspect_ratio {
                fields["aspectRatio"] = json!(aspect_ratio);
            }
            if let Some(zfar) = zfar {
                fields["zfar"] = json!(zfar);
            }
            output.insert("type".into(), json!("perspective"));
            output.insert("perspective".into(), fields);
        }
        CameraProjection::Orthographic {
            mut xmag,
            mut ymag,
            znear,
            zfar,
        } => {
            let axes = camera.local_axes;
            if camera_axes(camera) != axes {
                if axes.right == baozi_core::Axis::NegX {
                    xmag = -xmag;
                }
                if axes.up == baozi_core::Axis::NegY {
                    ymag = -ymag;
                }
            }
            output.insert("type".into(), json!("orthographic"));
            output.insert(
                "orthographic".into(),
                json!({"xmag": xmag, "ymag": ymag, "znear": znear, "zfar": zfar}),
            );
        }
        _ => {
            builder.ctx.warn_loss(
                "gltf.camera_projection",
                "glTF omits cameras with unsupported projections",
            )?;
            return Ok(None);
        }
    }
    Ok(Some(output))
}

fn camera_axes(camera: &Camera) -> LocalAxes {
    use baozi_core::Axis::*;
    let axes = camera.local_axes;
    if matches!(camera.projection, CameraProjection::Orthographic { .. })
        && axes.forward == NegZ
        && matches!(axes.right, PosX | NegX)
        && matches!(axes.up, PosY | NegY)
    {
        LocalAxes::default()
    } else {
        axes
    }
}

fn write_light<'scene>(
    builder: &mut Builder<'scene, '_>,
    index: usize,
    light: &'scene Light,
) -> Result<Option<Map<String, Value>>, ExportError> {
    let mut output = builder.host_object(
        Some(Target::Light(index)),
        light.name.as_deref(),
        &light.metadata,
        "light",
    )?;
    let (kind, range) = match light.kind {
        LightKind::Directional => ("directional", None),
        LightKind::Point { range } => ("point", range),
        LightKind::Spot {
            range,
            inner_cone_angle,
            outer_cone_angle,
        } => {
            let maximum = std::f32::consts::FRAC_PI_2;
            let outer = outer_cone_angle.min(maximum);
            let inner = inner_cone_angle.min(outer.next_down());
            if outer != outer_cone_angle || inner != inner_cone_angle {
                builder.ctx.warn_loss(
                    "gltf.light_cone",
                    "glTF requires ordered spot cone angles; adjusted the cone",
                )?;
            }
            let emitted_outer = f64::from(outer).min(std::f64::consts::FRAC_PI_2);
            output.insert(
                "spot".into(),
                json!({"innerConeAngle": inner, "outerConeAngle": emitted_outer}),
            );
            ("spot", range)
        }
        LightKind::Ambient | LightKind::Area { .. } => {
            builder.ctx.warn_loss(
                "gltf.light_type",
                "glTF punctual lights cannot represent ambient or area lights",
            )?;
            return Ok(None);
        }
        _ => {
            builder
                .ctx
                .warn_loss("gltf.light_type", "glTF omits unsupported light kinds")?;
            return Ok(None);
        }
    };
    if light.attenuation.is_some() {
        builder.ctx.warn_loss(
            "gltf.light_attenuation",
            "glTF uses its own punctual light attenuation model",
        )?;
    }
    if light.color.iter().any(|&value| value > 1.0) {
        builder.ctx.warn_loss(
            "gltf.light_color",
            "glTF requires light color components in [0, 1]; clamped the color",
        )?;
    }
    output.insert("type".into(), json!(kind));
    output.insert(
        "color".into(),
        json!(light.color.map(|value| value.min(1.0))),
    );
    output.insert("intensity".into(), json!(light.intensity));
    if let Some(range) = range {
        output.insert("range".into(), json!(range));
    }
    Ok(Some(output))
}

fn transform(
    builder: &mut Builder<'_, '_>,
    node: &mut Map<String, Value>,
    local: AuthoredTransform,
) -> Result<(), ExportError> {
    match local {
        AuthoredTransform::Trs {
            translation,
            rotation,
            scale,
        } => {
            if translation != baozi_core::Vec3::ZERO {
                node.insert("translation".into(), json!(translation.to_array()));
            }
            if rotation != Quat::IDENTITY {
                node.insert(
                    "rotation".into(),
                    json!(rotation_array(rotation, NODE_ROTATION_LENGTH_TOLERANCE)),
                );
            }
            if scale != baozi_core::Vec3::ONE {
                node.insert("scale".into(), json!(scale.to_array()));
            }
        }
        AuthoredTransform::Matrix(matrix) => {
            let shear = !matrix.is_trs_decomposable();
            if shear {
                builder.ctx.warn_loss(
                    "gltf.node_shear",
                    "glTF node transforms cannot represent shear; removed shear",
                )?;
            }
            if shear || matrix.columns[..3].contains(&[0.0; 4]) {
                return transform(builder, node, decompose(matrix)?);
            }
            node.insert("matrix".into(), json!(flatten(matrix)));
        }
        _ => {
            builder.ctx.warn_loss(
                "gltf.node_transform",
                "glTF converts unsupported authored transform representations to matrices",
            )?;
            return transform(builder, node, AuthoredTransform::Matrix(local.to_matrix()));
        }
    }
    Ok(())
}

fn instance_trs(local: AuthoredTransform) -> Option<([f32; 3], [f32; 4], [f32; 3])> {
    let trs = match local {
        AuthoredTransform::Matrix(matrix) => decompose(matrix).ok()?,
        _ => local,
    };
    let AuthoredTransform::Trs {
        translation,
        rotation,
        scale,
    } = trs
    else {
        return None;
    };
    let rotation = rotation_array(rotation, UNIT_LENGTH_TOLERANCE);
    // Check the matrix using the same quaternion components that will be written.
    if let AuthoredTransform::Matrix(matrix) = local
        && Mat4::from_trs(translation, rotation.into(), scale) != matrix
    {
        return None;
    }
    Some((translation.to_array(), rotation, scale.to_array()))
}

fn decompose(matrix: Mat4) -> Result<AuthoredTransform, ExportError> {
    let [x, y, z, [tx, ty, tz, _]] = matrix.columns;
    let columns = [x, y, z].map(|[x, y, z, _]| DVec3::new(x.into(), y.into(), z.into()));
    let mut axes = [DVec3::ZERO; 3];
    let mut lengths = [0.0; 3];
    for (i, column) in columns.into_iter().enumerate() {
        let mut orthogonal = column;
        for &prior in &axes[..i] {
            orthogonal -= prior * orthogonal.dot(prior);
        }
        let length = orthogonal.length();
        if length > column.length() * (8.0 * f64::EPSILON) {
            lengths[i] = length;
            axes[i] = orthogonal / length;
        }
    }
    let rotation = match axes.iter().filter(|&&axis| axis != DVec3::ZERO).count() {
        0 => Quat::IDENTITY,
        count => {
            if count == 1 {
                let present = axes
                    .iter()
                    .position(|&axis| axis != DVec3::ZERO)
                    .expect("one nonzero axis");
                let next = (present + 1) % 3;
                axes[next] = axes[present].any_orthonormal_vector();
                axes[(present + 2) % 3] = axes[present].cross(axes[next]);
            } else if count == 2 {
                let absent = axes
                    .iter()
                    .position(|&axis| axis == DVec3::ZERO)
                    .expect("one zero axis");
                axes[absent] = axes[(absent + 1) % 3]
                    .cross(axes[(absent + 2) % 3])
                    .normalize();
            } else {
                let back = axes[0].cross(axes[1]).normalize();
                lengths[2] = lengths[2].copysign(back.dot(axes[2]));
                axes[2] = back;
            }
            let rotation =
                DQuat::from_mat3(&DMat3::from_cols(axes[0], axes[1], axes[2])).normalize();
            Quat::from(rotation.to_array().map(|value| value as f32))
        }
    };
    let scale = lengths.map(|length| length as f32);
    if scale.iter().any(|length| !length.is_finite()) {
        return Err(super::invalid(
            "glTF node matrix has an axis outside the 32-bit scale range",
        ));
    }
    Ok(AuthoredTransform::Trs {
        translation: [tx, ty, tz].into(),
        rotation,
        scale: scale.into(),
    })
}

pub(super) fn rotation_array(rotation: Quat, length_tolerance: f64) -> [f32; 4] {
    let value = rotation.to_array();
    if (vector_length(value) - 1.0).abs() <= length_tolerance
        && value.iter().all(|part| (-1.0..=1.0).contains(part))
    {
        value
    } else {
        rotation.normalize_or_identity().to_array()
    }
}

fn flatten(matrix: Mat4) -> [f32; 16] {
    std::array::from_fn(|index| matrix.columns[index / 4][index % 4])
}
