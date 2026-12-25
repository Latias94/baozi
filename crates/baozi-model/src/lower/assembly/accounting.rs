use baozi_core::vrm::{VrmData, VrmExpression, VrmMeta};
use baozi_core::{
    AnimationClip, AnimationTarget, AnimationValues, CustomAttributeData, ImageData, Material,
    MetadataMap, MetadataValue, MorphDelta, Primitive, Scene, TexcoordValues,
};

use crate::budget::ModelLedger;
use crate::csg::CsgControl;
use crate::error::ModelError;

pub(crate) fn bill_material_clone(
    material: &Material,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    ledger.charge_memory(size_of::<Material>())?;
    let mut bill = CloneCost { ledger, control };
    bill.material(material)
}

pub(crate) fn bill_scene_clone(
    scene: &Scene,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    let mut bill = CloneCost { ledger, control };
    bill.named(scene.name.as_deref(), &scene.metadata)?;
    bill.rows(&scene.roots)?;
    bill.arena(&scene.nodes, |bill, node| {
        bill.named(node.name.as_deref(), &node.metadata)?;
        bill.rows(&node.children)?;
        bill.rows(&node.mesh_instances)?;
        bill.rows(&node.cameras)?;
        bill.rows(&node.lights)
    })?;
    bill.arena(&scene.meshes, |bill, mesh| {
        bill.named(mesh.name.as_deref(), &mesh.metadata)?;
        bill.arena(&mesh.primitives, CloneCost::primitive)?;
        bill.arena(&mesh.morph_targets, |bill, target| {
            bill.named(target.name.as_deref(), &target.metadata)
        })?;
        bill.rows(&mesh.default_morph_weights)
    })?;
    bill.arena(&scene.mesh_instances, |bill, instance| {
        bill.rows(instance.instance_transforms.as_deref().unwrap_or_default())?;
        bill.rows(instance.morph_weights.as_deref().unwrap_or_default())?;
        bill.metadata(&instance.metadata)
    })?;
    bill.arena(&scene.materials, CloneCost::material)?;
    bill.arena(&scene.material_variants, |bill, variant| {
        bill.named(variant.name.as_deref(), &variant.metadata)
    })?;
    bill.arena(&scene.images, |bill, image| {
        bill.named(image.name.as_deref(), &image.metadata)?;
        // Encoded and pixel payloads use SharedBytes. Cloning copies the Arc handle only.
        match &image.data {
            ImageData::Encoded {
                media_type, uri, ..
            } => {
                bill.text(media_type.as_deref())?;
                bill.text(uri.as_deref())
            }
            ImageData::External { uri, media_type } => {
                bill.text(Some(uri))?;
                bill.text(media_type.as_deref())
            }
            _ => Ok(()),
        }
    })?;
    bill.arena(&scene.samplers, |bill, sampler| {
        bill.named(sampler.name.as_deref(), &sampler.metadata)
    })?;
    bill.arena(&scene.textures, |bill, texture| {
        bill.named(texture.name.as_deref(), &texture.metadata)
    })?;
    bill.arena(&scene.skins, |bill, skin| {
        bill.named(skin.name.as_deref(), &skin.metadata)?;
        bill.rows(&skin.joints)?;
        bill.rows(&skin.inverse_bind_matrices)
    })?;
    bill.arena(&scene.cameras, |bill, camera| {
        bill.named(camera.name.as_deref(), &camera.metadata)
    })?;
    bill.arena(&scene.lights, |bill, light| {
        bill.named(light.name.as_deref(), &light.metadata)
    })?;
    bill.arena(&scene.animations, CloneCost::clip)?;
    if let Some(vrm) = &scene.vrm {
        bill.vrm(vrm)?;
    }
    Ok(())
}

struct CloneCost<'ledger, 'control> {
    ledger: &'ledger mut ModelLedger,
    control: CsgControl<'control>,
}

impl CloneCost<'_, '_> {
    fn material(&mut self, material: &Material) -> Result<(), ModelError> {
        self.named(material.name.as_deref(), &material.metadata)?;
        self.rows(&material.bindings)
    }

    fn rows<T>(&mut self, rows: &[T]) -> Result<(), ModelError> {
        self.ledger.charge_buffer(rows.len(), size_of::<T>())
    }

    fn arena<T>(
        &mut self,
        rows: &[T],
        mut bill_payload: impl FnMut(&mut Self, &T) -> Result<(), ModelError>,
    ) -> Result<(), ModelError> {
        self.rows(rows)?;
        for row in rows {
            self.control.check()?;
            bill_payload(self, row)?;
        }
        Ok(())
    }

    fn text(&mut self, text: Option<&str>) -> Result<(), ModelError> {
        self.ledger.charge_memory(text.map_or(0, str::len))
    }

    fn named(&mut self, name: Option<&str>, metadata: &MetadataMap) -> Result<(), ModelError> {
        self.text(name)?;
        self.metadata(metadata)
    }

    fn map_entry<T>(&mut self, key: &str) -> Result<(), ModelError> {
        // Estimate the owned key, value, and B-tree bookkeeping per entry.
        self.ledger
            .charge_memory(size_of::<(String, T)>() + 2 * size_of::<usize>())?;
        self.text(Some(key))
    }

    fn metadata(&mut self, map: &MetadataMap) -> Result<(), ModelError> {
        for (key, value) in map {
            self.control.check()?;
            self.map_entry::<MetadataValue>(key)?;
            self.metadata_value(value)?;
        }
        Ok(())
    }

    fn metadata_value(&mut self, value: &MetadataValue) -> Result<(), ModelError> {
        match value {
            MetadataValue::String(text) => self.text(Some(text)),
            MetadataValue::Bytes(bytes) => self.rows(bytes),
            MetadataValue::Mat4(_) => self.ledger.charge_memory(size_of::<[[f32; 4]; 4]>()),
            MetadataValue::Array(values) => self.arena(values, Self::metadata_value),
            MetadataValue::Map(map) => self.metadata(map),
            _ => Ok(()),
        }
    }

    fn primitive(&mut self, primitive: &Primitive) -> Result<(), ModelError> {
        if let Some(rows) = primitive.positions.as_f32() {
            self.rows(rows)?;
        } else if let Some(rows) = primitive.positions.as_f64() {
            self.rows(rows)?;
        }
        self.rows(&primitive.material_variants)?;
        self.rows(primitive.indices.as_deref().unwrap_or_default())?;
        self.rows(primitive.polygon_face_sizes.as_deref().unwrap_or_default())?;
        self.rows(primitive.smoothing_groups.as_deref().unwrap_or_default())?;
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
            bill.text(uv.name.as_deref())?;
            match &uv.values {
                TexcoordValues::Vec2(rows) => bill.rows(rows),
                TexcoordValues::Vec3(rows) => bill.rows(rows),
                _ => Ok(()),
            }
        })?;
        self.arena(&primitive.colors, |bill, color| {
            bill.text(color.name.as_deref())?;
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

    fn clip(&mut self, clip: &AnimationClip) -> Result<(), ModelError> {
        self.named(clip.name.as_deref(), &clip.metadata)?;
        self.text(clip.unique_source_name.as_deref())?;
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

    fn vrm(&mut self, vrm: &VrmData) -> Result<(), ModelError> {
        self.ledger.charge_memory(size_of::<VrmData>())?;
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
                bill.named(group.name.as_deref(), &group.metadata)?;
                bill.rows(&group.colliders)
            })?;
            self.arena(&spring_bone.springs, |bill, spring| {
                bill.named(spring.name.as_deref(), &spring.metadata)?;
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

    fn avatar_meta(&mut self, meta: &VrmMeta) -> Result<(), ModelError> {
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
            self.text(text.as_deref())?;
        }
        self.arena(&meta.authors, |bill, text| bill.text(Some(text)))?;
        self.arena(&meta.references, |bill, text| bill.text(Some(text)))
    }

    fn expression(&mut self, key: &str, expression: &VrmExpression) -> Result<(), ModelError> {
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
