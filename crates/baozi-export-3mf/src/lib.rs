#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Native 3MF packages with indexed meshes, component placements, and surface properties.

use std::io::Write;

use baozi_core::{MetadataValue, Scene};

use baozi_export::{
    ExportContext, ExportError, ExportFormatInfo, ExportOption, FormatExporter,
    util::warn_node_visibility_loss,
};

mod appearance;
mod geometry;
mod graph;
mod package;
mod space;
mod xml;

use appearance::Appearance;
use geometry::Mesh;
use graph::Graph;
use space::Space;
use xml::Xml;

const CORE: &str = "http://schemas.microsoft.com/3dmanufacturing/core/2015/02";
const MATERIALS: &str = "http://schemas.microsoft.com/3dmanufacturing/material/2015/02";
const MAX_COUNT: usize = i32::MAX as usize;

/// DEFLATE compression level for XML parts of the 3MF package.
///
/// Encoded texture members are stored as supplied at every level.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ThreeMfCompression {
    /// Favor quick compression of XML parts.
    #[default]
    Fast,
    /// Balance compression time and package size.
    Balanced,
    /// Favor smaller compressed XML parts.
    Best,
}

/// Package settings for [`ThreeMfExporter`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct ThreeMfExportOptions {
    /// Compression level for XML parts of the package.
    pub compression: ThreeMfCompression,
}

impl ThreeMfExportOptions {
    /// Creates options with the chosen XML compression level.
    pub const fn new(compression: ThreeMfCompression) -> Self {
        Self { compression }
    }

    /// Sets the compression level for XML parts of the package.
    pub const fn with_compression(mut self, compression: ThreeMfCompression) -> Self {
        self.compression = compression;
        self
    }
}

impl ExportOption for ThreeMfExportOptions {}

/// Exports a self-contained 3D Manufacturing Format package.
#[derive(Debug, Default, Clone, Copy)]
pub struct ThreeMfExporter;

impl FormatExporter for ThreeMfExporter {
    fn info(&self) -> ExportFormatInfo {
        ExportFormatInfo::new("3mf", "3D Manufacturing Format", &["3mf"])
    }

    fn export(
        &self,
        scene: &Scene,
        context: &mut ExportContext<'_>,
        writer: &mut dyn Write,
    ) -> Result<(), ExportError> {
        let bytes = self.export_owned(scene, context)?;
        context.check_cancelled()?;
        writer.write_all(&bytes)?;
        Ok(())
    }

    fn export_owned(
        &self,
        scene: &Scene,
        context: &mut ExportContext<'_>,
    ) -> Result<Vec<u8>, ExportError> {
        let model = Model::plan(scene, context)?;
        package::encode(&model, context)
    }
}

struct Model<'a> {
    space: Space,
    metadata: Vec<(&'a str, &'a str)>,
    appearance: Appearance<'a>,
    meshes: Vec<Mesh<'a>>,
    graph: Graph<'a>,
}

impl<'a> Model<'a> {
    fn plan(scene: &'a Scene, ctx: &mut ExportContext<'_>) -> Result<Self, ExportError> {
        warn_node_visibility_loss(scene, ctx)?;
        if !scene.animations.is_empty() {
            ctx.warn_loss("3mf.animations", "3MF omits animation clips")?;
        }
        if !scene.skins.is_empty() {
            ctx.warn_loss("3mf.skins", "3MF exports the base pose without skins")?;
        }
        if !scene.cameras.is_empty() {
            ctx.warn_loss("3mf.cameras", "3MF omits cameras")?;
        }
        if !scene.lights.is_empty() {
            ctx.warn_loss("3mf.lights", "3MF omits lights")?;
        }
        if !scene.material_variants.is_empty() {
            ctx.warn_loss("3mf.material_variants", "3MF omits material variants")?;
        }
        let metadata = model_metadata(scene, ctx)?;
        let space = Space::plan(scene, ctx)?;
        let mut ids = ResourceIds(3);
        let mut appearance = Appearance::new(scene);
        let mut meshes = Vec::with_capacity(scene.meshes.len());
        let mut manufacture = vec![None; scene.meshes.len()];
        for instance in &scene.mesh_instances {
            ctx.check_cancelled()?;
            *manufacture[instance.mesh.index()].get_or_insert(false) |=
                instance.collision_role.is_manufacturable();
        }
        for (id, mesh) in scene.meshes_iter() {
            ctx.check_cancelled()?;
            meshes.push(if manufacture[id.index()] == Some(false) {
                Mesh::default()
            } else {
                Mesh::plan(id, mesh, &space, &mut appearance, &mut ids, ctx)?
            });
        }
        let graph = Graph::plan(scene, &meshes, &space, &mut ids, ctx)?;
        appearance.finish(ctx)?;
        Ok(Self {
            space,
            metadata,
            appearance,
            meshes,
            graph,
        })
    }

    fn write(&self, writer: impl Write, ctx: &ExportContext<'_>) -> Result<(), ExportError> {
        let mut xml = Xml::new(writer)?;
        let mut attrs = vec![
            ("xmlns", CORE),
            ("unit", self.space.unit),
            ("xml:lang", "und"),
        ];
        if self.appearance.uses_extension() {
            attrs.extend([("xmlns:m", MATERIALS), ("requiredextensions", "m")]);
        }
        xml.start("model", &attrs)?;
        for &(name, value) in &self.metadata {
            ctx.check_cancelled()?;
            xml.start("metadata", &[("name", name)])?;
            xml.text(value)?;
            xml.end("metadata")?;
        }
        xml.start("resources", &[])?;
        self.appearance.write(&mut xml, ctx)?;
        self.graph
            .write_objects(&self.meshes, &self.space, &mut xml, ctx)?;
        xml.end("resources")?;
        self.graph.write_build(&mut xml, ctx)?;
        xml.end("model")
    }
}

fn model_metadata<'a>(
    scene: &'a Scene,
    ctx: &mut ExportContext<'_>,
) -> Result<Vec<(&'a str, &'a str)>, ExportError> {
    const NAMES: &[&str] = &[
        "Title",
        "Designer",
        "Description",
        "Copyright",
        "LicenseTerms",
        "Rating",
        "CreationDate",
        "ModificationDate",
        "Application",
    ];
    if scene.vrm.as_deref().is_some_and(|vrm| !vrm.is_empty()) {
        ctx.warn_loss("3mf.metadata", "3MF omits VRM avatar and simulation data")?;
    }
    let mut entries = Vec::new();
    let mut bytes = 0_usize;
    let mut add = |name: &'a str, value: &'a str, ctx: &mut ExportContext<'_>| {
        let total = bytes.saturating_add(name.len()).saturating_add(value.len());
        if !xml::is_text(value) || total > 1024 * 1024 {
            return ctx.warn_loss(
                "3mf.metadata",
                format!("model metadata {name:?} exceeds the supported XML text limits"),
            );
        }
        bytes = total;
        entries.push((name, value));
        Ok(())
    };
    for (name, value) in &scene.metadata {
        ctx.check_cancelled()?;
        match value {
            MetadataValue::String(value) if NAMES.contains(&name.as_str()) => {
                add(name, value, ctx)?
            }
            _ => ctx.warn_loss(
                "3mf.metadata",
                format!("3MF cannot represent model metadata {name:?} in this profile"),
            )?,
        }
    }
    if let Some(name) = scene.name.as_deref() {
        match scene.metadata.get("Title") {
            None => add("Title", name, ctx)?,
            Some(MetadataValue::String(title)) if title == name => (),
            Some(_) => ctx.warn_loss("3mf.names", "scene name conflicts with model Title")?,
        }
    }
    Ok(entries)
}

struct ResourceIds(u32);

impl ResourceIds {
    fn take(&mut self) -> Result<u32, ExportError> {
        let id = self.0;
        if id as usize > MAX_COUNT {
            return Err(ExportError::invalid_data("3MF resource ID limit exceeded"));
        }
        self.0 += 1;
        Ok(id)
    }
}
