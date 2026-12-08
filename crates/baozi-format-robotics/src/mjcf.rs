//! MuJoCo XML Format scene import.

mod actuators;
mod assets;
mod constraints;
mod defaults;
mod document;
mod geometry;
mod joints;
mod physics;
mod visuals;

use baozi_core::{MetadataMap, MetadataValue, Scene};
use baozi_import::{
    AssetDependency, DependencyKind, FormatImporter, FormatInfo, ImportContext, ImportError,
    ImportOption, MatchConfidence, ProbeInput, SourceLocation,
};

use crate::{Build, copy_text, xml::Element};

/// Chooses which MJCF geoms are imported.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum MjcfGeometryMode {
    /// Imports geoms in MuJoCo's default visible groups 0, 1, and 2.
    #[default]
    VisualOnly,
    /// Imports geoms from every group.
    AllGeoms,
    /// Imports geoms whose group appears in the supplied list.
    GroupFilter(Vec<i32>),
}

/// Configures geometry selection and tessellation for [`MjcfImporter`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct MjcfOptions {
    /// Selects geoms to import. Defaults to [`MjcfGeometryMode::VisualOnly`].
    pub geometry_mode: MjcfGeometryMode,
    /// Radial tessellation segments for curved primitives. Defaults to 32.
    pub primitive_segments: u32,
    /// Positive half-extent in meters for each unbounded plane axis. Defaults to 10.
    pub plane_extent: f32,
}

impl Default for MjcfOptions {
    fn default() -> Self {
        Self {
            geometry_mode: MjcfGeometryMode::VisualOnly,
            primitive_segments: 32,
            plane_extent: 10.0,
        }
    }
}

impl MjcfOptions {
    /// Sets the geometry selection mode.
    #[must_use]
    pub fn with_geometry_mode(mut self, mode: MjcfGeometryMode) -> Self {
        self.geometry_mode = mode;
        self
    }

    /// Sets the segment count for curved primitives.
    #[must_use]
    pub fn with_primitive_segments(mut self, segments: u32) -> Self {
        self.primitive_segments = segments;
        self
    }

    /// Sets the half-extent used for an unbounded plane axis.
    #[must_use]
    pub fn with_plane_extent(mut self, half_extent: f32) -> Self {
        self.plane_extent = half_extent;
        self
    }
}

impl ImportOption for MjcfOptions {}

/// Reads the static scene and joint parameters of a MuJoCo XML model.
#[derive(Debug, Clone, Copy, Default)]
pub struct MjcfImporter;

impl FormatImporter for MjcfImporter {
    fn info(&self) -> FormatInfo {
        FormatInfo::new("mjcf", "MuJoCo XML Format (MJCF)", &["mjcf", "xml"])
    }

    fn can_read(&self, probe: &ProbeInput<'_>) -> MatchConfidence {
        if crate::xml::has_root(probe.header, "mujoco") {
            MatchConfidence::High
        } else if probe
            .extension_hint
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mjcf"))
        {
            MatchConfidence::ExtensionOnly
        } else {
            MatchConfidence::None
        }
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        let mut options = ctx.option::<MjcfOptions>().cloned().unwrap_or_default();
        if !options.plane_extent.is_finite() || options.plane_extent <= 0.0 {
            return Err(crate::invalid(
                "MJCF plane extent must be finite and positive",
            ));
        }
        if let MjcfGeometryMode::GroupFilter(groups) = &mut options.geometry_mode {
            groups.sort_unstable();
        }

        let model = document::read(ctx)?;
        let compiler = document::Compiler::read(&model, ctx)?;
        let defaults = defaults::Defaults::read(&model, ctx)?;
        let assets = assets::Assets::read(&model, &defaults, ctx)?;

        let mut build = Build::new(ctx);
        build.scene.name = model
            .attr("model")
            .map(|name| copy_text(name, build.ctx))
            .transpose()?;
        visuals::read(&model, compiler, &defaults, assets, &options, &mut build)?;
        actuators::read(&model, &defaults, &mut build)?;
        Ok(build.scene)
    }

    fn list_dependencies(
        &self,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        let mut includes = Vec::new();
        let model = document::read_with_includes(ctx, Some(&mut includes))?;
        let compiler = document::Compiler::read(&model, ctx)?;
        let defaults = defaults::Defaults::read(&model, ctx)?;
        let assets = assets::Assets::read(&model, &defaults, ctx)?;
        let mut dependencies = Vec::new();
        for include in &includes {
            crate::build::record_dependency(
                &mut dependencies,
                &include.origin,
                &include.reference,
                DependencyKind::ModelPart,
                true,
                ctx,
            )?;
        }
        assets.list_dependencies(compiler, &mut dependencies, ctx)?;
        Ok(dependencies)
    }
}

fn location(element: &Element) -> SourceLocation {
    SourceLocation::default().with_path(Some(element.source.as_ref().clone()))
}

fn at(element: &Element, reason: impl std::fmt::Display) -> ImportError {
    crate::invalid(reason).with_location(location(element))
}

fn metadata(
    entries: &mut MetadataMap,
    key: &str,
    value: MetadataValue,
    build: &Build<'_, '_>,
) -> Result<(), ImportError> {
    entries.insert(metadata_key(key, build)?, value);
    Ok(())
}

fn metadata_key(key: &str, build: &Build<'_, '_>) -> Result<String, ImportError> {
    build
        .budget
        .charge_arrays(&[(1, size_of::<(String, MetadataValue)>())])?;
    copy_text(key, build.ctx)
}
