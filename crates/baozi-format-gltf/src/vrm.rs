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
pub(crate) use value::{
    FiniteF32, optional_f64_array, optional_nonnegative_f32, optional_unit_f32, read_payload,
};

use std::{cell::RefCell, mem::size_of};

use baozi_core::{ImageId, MaterialId, MetadataMap, NodeId, Scene};
use baozi_import::{Diagnostic, ImportContext, ImportError, ImportMode};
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
    let v0_payload = doc
        .extensions
        .as_ref()
        .and_then(|extensions| extensions.get(v0::NAME));
    let has_v1_avatar = v0::has_v1_avatar(doc);
    if v0_payload.is_some() && has_v1_avatar {
        let message = "glTF document declares both VRM 0.x (VRM) and VRM 1.0 (VRMC_vrm) avatars";
        if ctx.mode() == baozi_import::ImportMode::Strict {
            return Err(ImportError::invalid_data(message));
        }
        ctx.warn(Diagnostic::warning(
            "gltf-vrm-hybrid",
            format!("{message}; preferring VRM 1.0"),
        ));
    }
    let (mut data, mut thumbnail_source) = if let Some(raw) = v0_payload.filter(|_| !has_v1_avatar)
    {
        v0::read(raw.get(), doc, ctx)?
    } else {
        let reader = Reader::new(doc, budget, ctx);
        let (profile, thumbnail_source) = avatar::read(&reader)?;
        let warnings = reader.into_warnings();
        for warning in warnings {
            ctx.warn(warning);
        }
        let mut data = VrmData::new(VrmSpecVersion::V1);
        data.avatar = profile;
        (data, thumbnail_source)
    };
    let reader = Reader::new(doc, budget, ctx);
    let avatar_extension = if data.spec_version == VrmSpecVersion::V0 {
        v0::NAME
    } else {
        avatar::NAME
    };
    let mut dropped_avatar = false;
    let mut dropped_spring = false;
    if let Some(avatar) = &data.avatar {
        dropped_avatar = reader.check_references(
            avatar.referenced_nodes().map(|id| id.0),
            nodes,
            "VRM node",
            avatar_extension,
        )?;
        dropped_avatar |= reader.check_references(
            avatar.referenced_materials().map(|id| id.0),
            materials,
            "VRM material",
            avatar_extension,
        )?;
        if avatar::loses_required_bone(avatar, nodes) {
            data.avatar = None;
            thumbnail_source = None;
        }
    }
    // The standalone extension supplies spring data when it coexists with a legacy avatar.
    let spring_extension = if let Some(spring_bone) = spring_bone::read(&reader)? {
        data.spring_bone = Some(spring_bone);
        spring_bone::NAME
    } else {
        v0::NAME
    };
    if let Some(spring_bone) = &mut data.spring_bone {
        dropped_spring = reader.check_references(
            spring_bone.referenced_nodes().map(|id| id.0),
            nodes,
            "VRM node",
            spring_extension,
        )?;
        // Also enforce extensionsRequired when VRMC_springBone_extended_collider is required
        // independently of its parent VRMC_springBone extension.
        dropped_spring |= reader.check_references(
            spring_bone
                .colliders
                .iter()
                .filter(|collider| collider.uses_extended_collider())
                .map(|collider| collider.node.0),
            nodes,
            "VRM extended collider node",
            spring_bone::EXTENDED_COLLIDER,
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
    let reader_warnings = reader.into_warnings();
    for warning in reader_warnings {
        ctx.warn(warning);
    }

    // All references above still belong to the source-document index space. Map them
    // into the destination arenas before making the VRM data available on the scene.
    ctx.check_cancelled()?;
    data.remap_references(
        |source| nodes.get(source.index()).copied().flatten(),
        |source| materials.get(source.index()).copied().flatten(),
        Some,
    )?;
    ctx.check_cancelled()?;
    if dropped_avatar {
        ctx.warn(Diagnostic::warning(
            "gltf.vrm_avatar_reference",
            format!("omitted {avatar_extension} avatar data that references nodes or materials outside the selected scene"),
        ));
    }
    if dropped_spring {
        ctx.warn(Diagnostic::warning(
            "gltf.vrm_spring",
            format!("omitted {spring_extension} spring data that references nodes outside the selected scene"),
        ));
    }
    if dropped_constraint {
        ctx.warn(Diagnostic::warning(
            "gltf.vrm_constraint",
            "omitted a VRM constraint that references a driver outside the selected scene",
        ));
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
    warnings: RefCell<Vec<Diagnostic>>,
}

impl<'a, 'ctx> Reader<'a, 'ctx> {
    fn new(doc: &'a Document, budget: &'a DecodeBudget, ctx: &'a ImportContext<'ctx>) -> Self {
        Self {
            doc,
            budget,
            ctx,
            warnings: RefCell::new(Vec::new()),
        }
    }

    fn into_warnings(self) -> Vec<Diagnostic> {
        self.warnings.into_inner()
    }

    fn recover(&self, code: &'static str, message: impl Into<String>) -> Result<(), ImportError> {
        let message = message.into();
        if self.ctx.mode() == ImportMode::Strict {
            return Err(ImportError::invalid_data(message));
        }
        self.warnings
            .borrow_mut()
            .push(Diagnostic::warning(code, message));
        Ok(())
    }

    fn check_nonempty_opt<T>(
        &self,
        values: Option<Vec<T>>,
        code: &'static str,
        label: &str,
    ) -> Result<Vec<T>, ImportError> {
        match values {
            None => Ok(Vec::new()),
            Some(list) if !list.is_empty() => Ok(list),
            Some(_) => {
                self.recover(code, format!("{label} must not be empty when present"))?;
                Ok(Vec::new())
            }
        }
    }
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
