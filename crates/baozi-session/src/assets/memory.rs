use baozi_core::vrm::{VrmData, VrmExpression, VrmMeta};
use baozi_core::{
    AnimationClip, AnimationTarget, AnimationValues, CustomAttributeData, ImageData, MetadataMap,
    MetadataValue, MorphDelta, Positions, Primitive, Scene, TexcoordValues,
};

use baozi_model::ModelLedger;

use crate::revision::invalid_model;
use crate::{SessionControl, SessionError};

// Bill live owned buffers to the preparation ledger while measuring the smaller
// clone cost. Vec and String clones allocate for their contents and reuse no spare capacity.
pub(super) fn bill_scene(
    scene: &Scene,
    ledger: &mut ModelLedger,
    control: &SessionControl,
) -> Result<usize, SessionError> {
    let mut bill = SceneCost {
        ledger,
        control,
        clone_bytes: 0,
    };
    bill.account(1, 1, size_of::<Scene>())?;
    bill.named(scene.name.as_ref(), &scene.metadata)?;
    bill.rows(&scene.roots)?;
    bill.arena(&scene.nodes, |bill, node| {
        bill.named(node.name.as_ref(), &node.metadata)?;
        bill.rows(&node.children)?;
        bill.rows(&node.mesh_instances)?;
        bill.rows(&node.cameras)?;
        bill.rows(&node.lights)
    })?;
    bill.arena(&scene.meshes, |bill, mesh| {
        bill.named(mesh.name.as_ref(), &mesh.metadata)?;
        bill.arena(&mesh.primitives, SceneCost::primitive)?;
        bill.arena(&mesh.morph_targets, |bill, target| {
            bill.named(target.name.as_ref(), &target.metadata)
        })?;
        bill.rows(&mesh.default_morph_weights)
    })?;
    bill.arena(&scene.mesh_instances, |bill, instance| {
        bill.optional_rows(&instance.instance_transforms)?;
        bill.optional_rows(&instance.morph_weights)?;
        bill.metadata(&instance.metadata)
    })?;
    bill.arena(&scene.materials, |bill, material| {
        bill.named(material.name.as_ref(), &material.metadata)?;
        bill.rows(&material.bindings)
    })?;
    bill.arena(&scene.material_variants, |bill, variant| {
        bill.named(variant.name.as_ref(), &variant.metadata)
    })?;
    bill.arena(&scene.images, |bill, image| {
        bill.named(image.name.as_ref(), &image.metadata)?;
        // SharedBytes retains its backing payload across Scene clones.
        match &image.data {
            ImageData::Encoded {
                bytes,
                media_type,
                uri,
            } => {
                bill.shared(bytes.len())?;
                bill.text(media_type.as_ref())?;
                bill.text(uri.as_ref())
            }
            ImageData::Pixels { bytes, .. } => bill.shared(bytes.len()),
            ImageData::External { uri, media_type } => {
                bill.text(Some(uri))?;
                bill.text(media_type.as_ref())
            }
            _ => Ok(()),
        }
    })?;
    bill.arena(&scene.samplers, |bill, sampler| {
        bill.named(sampler.name.as_ref(), &sampler.metadata)
    })?;
    bill.arena(&scene.textures, |bill, texture| {
        bill.named(texture.name.as_ref(), &texture.metadata)
    })?;
    bill.arena(&scene.skins, |bill, skin| {
        bill.named(skin.name.as_ref(), &skin.metadata)?;
        bill.rows(&skin.joints)?;
        bill.rows(&skin.inverse_bind_matrices)
    })?;
    bill.arena(&scene.cameras, |bill, camera| {
        bill.named(camera.name.as_ref(), &camera.metadata)
    })?;
    bill.arena(&scene.lights, |bill, light| {
        bill.named(light.name.as_ref(), &light.metadata)
    })?;
    bill.arena(&scene.animations, SceneCost::clip)?;
    if let Some(vrm) = &scene.vrm {
        bill.vrm(vrm)?;
    }
    Ok(bill.clone_bytes)
}

struct SceneCost<'ledger, 'control> {
    ledger: &'ledger mut ModelLedger,
    control: &'control SessionControl,
    clone_bytes: usize,
}

impl SceneCost<'_, '_> {
    fn account(
        &mut self,
        retained: usize,
        cloned: usize,
        stride: usize,
    ) -> Result<(), SessionError> {
        self.ledger
            .charge_buffer(retained, stride)
            .map_err(invalid_model)?;
        // Each clone allocation is at most its corresponding retained allocation.
        self.clone_bytes += cloned * stride;
        Ok(())
    }

    fn shared(&mut self, len: usize) -> Result<(), SessionError> {
        self.account(1, 0, size_of::<Vec<u8>>() + 2 * size_of::<usize>())?;
        self.account(len, 0, 1)
    }

    fn rows<T>(&mut self, rows: &Vec<T>) -> Result<(), SessionError> {
        self.account(rows.capacity(), rows.len(), size_of::<T>())
    }

    fn optional_rows<T>(&mut self, rows: &Option<Vec<T>>) -> Result<(), SessionError> {
        rows.as_ref().map_or(Ok(()), |rows| self.rows(rows))
    }

    fn arena<T>(
        &mut self,
        rows: &Vec<T>,
        mut bill_payload: impl FnMut(&mut Self, &T) -> Result<(), SessionError>,
    ) -> Result<(), SessionError> {
        self.rows(rows)?;
        for row in rows {
            self.control.check()?;
            bill_payload(self, row)?;
        }
        Ok(())
    }

    fn text(&mut self, text: Option<&String>) -> Result<(), SessionError> {
        text.map_or(Ok(()), |text| self.account(text.capacity(), text.len(), 1))
    }

    fn named(&mut self, name: Option<&String>, metadata: &MetadataMap) -> Result<(), SessionError> {
        self.text(name)?;
        self.metadata(metadata)
    }

    fn map_entry<T>(&mut self, key: &String) -> Result<(), SessionError> {
        // Estimate the owned key, value, and B-tree bookkeeping per entry.
        self.account(1, 1, size_of::<(String, T)>() + 2 * size_of::<usize>())?;
        self.text(Some(key))
    }

    fn metadata(&mut self, map: &MetadataMap) -> Result<(), SessionError> {
        for (key, value) in map {
            self.control.check()?;
            self.map_entry::<MetadataValue>(key)?;
            self.metadata_value(value)?;
        }
        Ok(())
    }

    fn metadata_value(&mut self, value: &MetadataValue) -> Result<(), SessionError> {
        match value {
            MetadataValue::String(text) => self.text(Some(text)),
            MetadataValue::Bytes(bytes) => self.rows(bytes),
            MetadataValue::Mat4(_) => self.account(1, 1, size_of::<[[f32; 4]; 4]>()),
            MetadataValue::Array(values) => self.arena(values, Self::metadata_value),
            MetadataValue::Map(map) => self.metadata(map),
            _ => Ok(()),
        }
    }

    fn primitive(&mut self, primitive: &Primitive) -> Result<(), SessionError> {
        match &primitive.positions {
            Positions::F32(rows) => self.rows(rows)?,
            Positions::F64(rows) => self.rows(rows)?,
            _ => {}
        }
        self.rows(&primitive.material_variants)?;
        self.optional_rows(&primitive.indices)?;
        self.optional_rows(&primitive.polygon_face_sizes)?;
        self.optional_rows(&primitive.smoothing_groups)?;
        for attr in [&primitive.normals, &primitive.bitangents]
            .into_iter()
            .flatten()
        {
            self.rows(&attr.values)?;
        }
        if let Some(attr) = &primitive.tangents {
            self.rows(&attr.values)?;
        }
        self.arena(&primitive.texcoords, |bill, uv| {
            bill.text(uv.name.as_ref())?;
            match &uv.values {
                TexcoordValues::Vec2(rows) => bill.rows(rows),
                TexcoordValues::Vec3(rows) => bill.rows(rows),
                _ => Ok(()),
            }
        })?;
        self.arena(&primitive.colors, |bill, color| {
            bill.text(color.name.as_ref())?;
            bill.rows(&color.values)
        })?;
        self.arena(&primitive.custom_attributes, |bill, attr| {
            bill.text(Some(&attr.name))?;
            match &attr.data {
                CustomAttributeData::F32(rows) => bill.rows(rows),
                CustomAttributeData::F64(rows) => bill.rows(rows),
                CustomAttributeData::I32(rows) => bill.rows(rows),
                CustomAttributeData::U32(rows) => bill.rows(rows),
                _ => Ok(()),
            }
        })?;
        if let Some(influences) = &primitive.influences {
            self.rows(&influences.offsets)?;
            self.rows(&influences.joints)?;
            self.rows(&influences.weights)?;
        }
        self.arena(&primitive.morph_deltas, |bill, target| {
            for delta in [&target.positions, &target.normals, &target.tangents]
                .into_iter()
                .flatten()
            {
                match delta {
                    MorphDelta::Dense(rows) => bill.rows(rows)?,
                    MorphDelta::Sparse { indices, values } => {
                        bill.rows(indices)?;
                        bill.rows(values)?;
                    }
                    _ => {}
                }
            }
            Ok(())
        })?;
        self.metadata(&primitive.metadata)
    }

    fn clip(&mut self, clip: &AnimationClip) -> Result<(), SessionError> {
        self.named(clip.name.as_ref(), &clip.metadata)?;
        if let Some(name) = &clip.unique_source_name {
            self.account(name.len(), name.len(), 1)?;
        }
        self.arena(&clip.markers, |bill, marker| {
            bill.named(Some(&marker.name), &marker.metadata)
        })?;
        self.arena(&clip.channels, |bill, channel| {
            if let AnimationTarget::Pointer(path) = &channel.target {
                bill.text(Some(path))?;
            }
            bill.rows(&channel.timestamps)?;
            match &channel.values {
                AnimationValues::Scalar(rows)
                | AnimationValues::MorphWeights { values: rows, .. } => bill.rows(rows),
                AnimationValues::Vec2(rows) => bill.rows(rows),
                AnimationValues::Vec3(rows) => bill.rows(rows),
                AnimationValues::Vec4(rows) | AnimationValues::Quat(rows) => bill.rows(rows),
                AnimationValues::Bool(rows) => bill.rows(rows),
                _ => Ok(()),
            }
        })
    }

    fn vrm(&mut self, vrm: &VrmData) -> Result<(), SessionError> {
        self.account(1, 1, size_of::<VrmData>())?;
        if let Some(avatar) = &vrm.avatar {
            self.named(Some(&avatar.spec_version), &avatar.metadata)?;
            if let Some(meta) = &avatar.meta {
                self.avatar_meta(meta)?;
            }
            if let Some(humanoid) = &avatar.humanoid {
                self.metadata(&humanoid.metadata)?;
                for (key, bone) in &humanoid.human_bones {
                    self.control.check()?;
                    self.map_entry::<baozi_core::vrm::VrmHumanBone>(key)?;
                    self.metadata(&bone.metadata)?;
                }
            }
            if let Some(person) = &avatar.first_person {
                self.metadata(&person.metadata)?;
                self.arena(&person.mesh_annotations, |bill, annotation| {
                    bill.metadata(&annotation.metadata)
                })?;
            }
            if let Some(gaze) = &avatar.look_at {
                self.metadata(&gaze.metadata)?;
                for range in [
                    &gaze.range_map_horizontal_inner,
                    &gaze.range_map_horizontal_outer,
                    &gaze.range_map_vertical_down,
                    &gaze.range_map_vertical_up,
                ]
                .into_iter()
                .flatten()
                {
                    self.metadata(&range.metadata)?;
                }
            }
            if let Some(expressions) = &avatar.expressions {
                self.metadata(&expressions.metadata)?;
                for (key, expression) in expressions.preset.iter().chain(&expressions.custom) {
                    self.control.check()?;
                    self.expression(key, expression)?;
                }
            }
        }
        if let Some(spring_bone) = &vrm.spring_bone {
            self.named(Some(&spring_bone.spec_version), &spring_bone.metadata)?;
            self.arena(&spring_bone.colliders, |bill, collider| {
                bill.metadata(&collider.metadata)?;
                bill.metadata(&collider.shape.metadata)?;
                if let Some(sphere) = &collider.shape.sphere {
                    bill.metadata(&sphere.metadata)?;
                }
                if let Some(capsule) = &collider.shape.capsule {
                    bill.metadata(&capsule.metadata)?;
                }
                Ok(())
            })?;
            self.arena(&spring_bone.collider_groups, |bill, group| {
                bill.named(group.name.as_ref(), &group.metadata)?;
                bill.rows(&group.colliders)
            })?;
            self.arena(&spring_bone.springs, |bill, spring| {
                bill.named(spring.name.as_ref(), &spring.metadata)?;
                bill.rows(&spring.collider_groups)?;
                bill.arena(&spring.joints, |bill, joint| bill.metadata(&joint.metadata))
            })?;
        }
        self.arena(&vrm.node_constraints, |bill, binding| {
            bill.metadata(&binding.metadata)?;
            bill.metadata(&binding.choice_metadata)?;
            bill.metadata(&binding.constraint.metadata)
        })
    }

    fn avatar_meta(&mut self, meta: &VrmMeta) -> Result<(), SessionError> {
        self.metadata(&meta.metadata)?;
        for text in [
            &meta.name,
            &meta.version,
            &meta.copyright_information,
            &meta.contact_information,
            &meta.third_party_licenses,
            &meta.license_url,
            &meta.avatar_permission,
            &meta.commercial_usage,
            &meta.credit_notation,
            &meta.modification,
            &meta.other_license_url,
        ] {
            self.text(text.as_ref())?;
        }
        self.arena(&meta.authors, |bill, text| bill.text(Some(text)))?;
        self.arena(&meta.references, |bill, text| bill.text(Some(text)))
    }

    fn expression(&mut self, key: &String, expression: &VrmExpression) -> Result<(), SessionError> {
        self.map_entry::<VrmExpression>(key)?;
        self.metadata(&expression.metadata)?;
        self.arena(&expression.morph_target_binds, |bill, bind| {
            bill.metadata(&bind.metadata)
        })?;
        self.arena(&expression.material_color_binds, |bill, bind| {
            bill.metadata(&bind.metadata)
        })?;
        self.arena(&expression.texture_transform_binds, |bill, bind| {
            bill.metadata(&bind.metadata)
        })
    }
}

#[cfg(test)]
mod tests {
    use baozi_core::{Image, LogicalMesh, TopologyKind};
    use baozi_model::ModelBudget;

    use super::*;

    #[test]
    fn scene_retention_counts_spare_geometry_capacity_and_shared_image_bytes() {
        let mut positions = Vec::with_capacity(1024);
        positions.extend([[0.0_f32, 0.0, 0.0]; 3]);
        let spare_geometry = (positions.capacity() - positions.len()) * size_of::<[f32; 3]>();
        let mut scene = Scene::new();
        scene.add_mesh(LogicalMesh::new(vec![Primitive::new(
            TopologyKind::Triangles,
            positions.into(),
        )]));
        let mut ledger = ModelLedger::new(&ModelBudget::default());
        let geometry_clone = bill_scene(&scene, &mut ledger, &SessionControl::default()).unwrap();
        assert!(ledger.usage().memory_bytes >= geometry_clone + spare_geometry);

        let image_bytes = 32 * 1024;
        scene.add_image(Image::new(ImageData::Encoded {
            bytes: vec![0; image_bytes].into(),
            media_type: None,
            uri: None,
        }));
        let mut ledger = ModelLedger::new(&ModelBudget::default());
        let clone = bill_scene(&scene, &mut ledger, &SessionControl::default()).unwrap();
        assert!(clone - geometry_clone < image_bytes);
        assert!(ledger.usage().memory_bytes >= clone + spare_geometry + image_bytes);
    }
}
