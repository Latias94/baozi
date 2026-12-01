//! Typed avatar, SpringBone, and node constraint data in [`Scene::vrm`].
//!
//! Available with the `vrm` feature.

mod avatar;
mod constraints;
mod spring_bone;
mod v0;
pub(crate) mod v0_materials;
mod value;

pub use baozi_core::vrm::*;
pub(crate) use value::{FiniteF32, read_payload};

use std::mem::size_of;

use baozi_core::{ImageId, MaterialId, MetadataMap, NodeId, Scene};
use baozi_import::{Diagnostic, ImportContext, ImportError};
use serde::de::DeserializeOwned;

use crate::{
    budget::DecodeBudget,
    schema::{Document, Extensions, item},
};
use value::PayloadScratch;

pub(crate) struct ImportedVrm {
    pub(crate) thumbnail_source: Option<usize>,
    data: VrmData,
}

impl ImportedVrm {
    pub(crate) fn attach(mut self, images: &[Option<u32>], scene: &mut Scene) {
        if let Some(meta) = self
            .data
            .avatar
            .as_mut()
            .and_then(|avatar| avatar.meta.as_mut())
        {
            meta.thumbnail_image = self
                .thumbnail_source
                .and_then(|source| images.get(source).copied().flatten())
                .map(ImageId);
        }
        scene.vrm = Some(Box::new(self.data));
    }
}

pub(crate) fn read(
    doc: &Document,
    nodes: &[Option<NodeId>],
    materials: &[Option<MaterialId>],
    budget: &DecodeBudget,
    ctx: &mut ImportContext<'_>,
) -> Result<Option<ImportedVrm>, ImportError> {
    let has_v0 = v0::has_v0(doc);
    let has_v1 = v0::has_v1(doc);
    if has_v0 && has_v1 {
        let message = "glTF document declares both VRM 0.x (VRM) and VRM 1.0 (VRMC_*) extensions";
        if ctx.mode() == baozi_import::ImportMode::Strict {
            return Err(ImportError::invalid_data(message));
        }
        ctx.warn(Diagnostic::warning(
            "gltf-vrm-hybrid",
            format!("{message}; preferring VRM 1.0"),
        ));
    } else if has_v0 {
        return v0::read(doc, nodes, materials, budget, ctx);
    }
    let reader = Reader { doc, budget, ctx };
    let mut data = VrmData::new(VrmSpecVersion::V1);
    let mut dropped_avatar = false;
    let mut dropped_spring = false;
    let (mut profile, mut thumbnail_source) = avatar::read(&reader)?;
    if let Some(avatar) = &profile {
        dropped_avatar = reader.check_references(
            avatar.referenced_nodes().map(|id| id.0),
            nodes,
            "VRM node",
            avatar::NAME,
        )?;
        dropped_avatar |= reader.check_references(
            avatar.referenced_materials().map(|id| id.0),
            materials,
            "VRM material",
            avatar::NAME,
        )?;
        if avatar::loses_required_bone(avatar, nodes) {
            profile = None;
            thumbnail_source = None;
        }
    }
    data.avatar = profile;
    if let Some(mut spring_bone) = spring_bone::read(&reader)? {
        dropped_spring = reader.check_references(
            spring_bone.referenced_nodes().map(|id| id.0),
            nodes,
            "VRM node",
            spring_bone::NAME,
        )?;
        // A centered spring cannot use its authored simulation space without its center.
        spring_bone.springs.retain(|spring| {
            spring
                .center
                .is_none_or(|center| nodes.get(center.index()).is_some_and(Option::is_some))
        });
        budget.charge_arrays(&[
            (spring_bone.colliders.len(), size_of::<Option<u32>>()),
            (spring_bone.collider_groups.len(), size_of::<Option<u32>>()),
        ])?;
        data.spring_bone = Some(spring_bone);
    }
    data.node_constraints = constraints::read(&reader, nodes)?;
    let dropped_constraint = reader.check_references(
        data.node_constraints
            .iter()
            .map(|binding| binding.constraint.source.0),
        nodes,
        "VRM constraint source node",
        constraints::NAME,
    )?;

    // All references above still belong to the source-document index space. Map them
    // into the destination arenas before making the VRM data available on the scene.
    ctx.check_cancelled()?;
    data.remap_references(
        |source| nodes.get(source.index()).copied().flatten(),
        |source| materials.get(source.index()).copied().flatten(),
        Some,
    )?;
    ctx.check_cancelled()?;
    for (dropped, code, message) in [
        (
            dropped_avatar,
            "gltf.vrm_avatar_reference",
            "omitted VRM avatar data that references nodes or materials outside the selected scene",
        ),
        (
            dropped_spring,
            "gltf.vrm_spring",
            "omitted VRM spring data that references nodes outside the selected scene",
        ),
        (
            dropped_constraint,
            "gltf.vrm_constraint",
            "omitted a VRM constraint that references a driver outside the selected scene",
        ),
    ] {
        if dropped {
            ctx.warn(Diagnostic::warning(code, message));
        }
    }
    if data.is_empty() {
        return Ok(None);
    }
    budget.charge_arrays(&[(1, size_of::<VrmData>())])?;
    Ok(Some(ImportedVrm {
        thumbnail_source,
        data,
    }))
}

struct Reader<'a, 'ctx> {
    doc: &'a Document,
    budget: &'a DecodeBudget,
    ctx: &'a ImportContext<'ctx>,
}

impl Reader<'_, '_> {
    fn payload<T: DeserializeOwned>(
        &self,
        extensions: Option<&Extensions>,
        name: &str,
    ) -> Result<Option<(T, MetadataMap, PayloadScratch)>, ImportError> {
        read_payload(extensions, name, &self.doc.registered_extensions, self.ctx).map(|payload| {
            payload.map(|(raw, value, scratch)| (raw, value::object(value), scratch))
        })
    }

    fn rows<T, U>(
        &self,
        source: Vec<T>,
        metadata: &mut MetadataMap,
        field: &'static str,
        mut convert: impl FnMut(T, MetadataMap) -> Result<U, ImportError>,
    ) -> Result<Vec<U>, ImportError> {
        let mut result = self.budget.array(source.len(), field)?;
        let mut objects = value::take_array(metadata, field);
        for row in source {
            self.ctx.check_cancelled()?;
            let object = objects.next().map(value::object).unwrap_or_default();
            result.push(convert(row, object)?);
        }
        Ok(result)
    }

    fn check_references<T>(
        &self,
        sources: impl Iterator<Item = u32>,
        ids: &[Option<T>],
        kind: &'static str,
        extension: &str,
    ) -> Result<bool, ImportError> {
        let required = self
            .doc
            .extensions_required
            .iter()
            .flatten()
            .any(|name| name == extension);
        let mut dropped = false;
        for source in sources {
            self.ctx.check_cancelled()?;
            if item(ids, source as usize, kind)?.is_none() {
                if required {
                    return Err(ImportError::invalid_data(format!(
                        "required {extension} references {kind} {source} outside the selected scene"
                    )));
                }
                dropped = true;
            }
        }
        Ok(dropped)
    }
}

pub(crate) fn check_spec_version(name: &str, version: &str) -> Result<(), ImportError> {
    if version != "1.0" {
        return Err(ImportError::invalid_data(format!(
            "{name}: unsupported specVersion {version:?}"
        )));
    }
    Ok(())
}
