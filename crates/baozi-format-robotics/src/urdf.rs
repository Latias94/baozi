#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Imports URDF robots as link hierarchies with placed geometry and joint metadata.

use std::{collections::BTreeMap, mem::size_of};

use baozi_core::{AuthoredTransform64, MetadataValue, Node, Scene};
use baozi_import::{
    AssetDependency, DecodeBudget, FormatImporter, FormatInfo, ImportContext, ImportError,
    ImportOption, MatchConfidence, ProbeInput,
};

use crate::{Build, copy_text, invalid, numbers::floats64, orientation, xml};

mod geometry;
mod kinematics;

/// Selects which geometry is added to the imported link hierarchy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum UrdfGeometryMode {
    /// Import each link's visual geometry.
    #[default]
    VisualOnly,
    /// Import each link's collision geometry.
    CollisionOnly,
    /// Import visual and collision geometry in authored order.
    VisualAndCollision,
}

/// Options for [`UrdfImporter`], set through [`baozi_import::ImportOptions::with_option`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct UrdfOptions {
    /// Geometry to add to the link hierarchy. Defaults to visual geometry only.
    pub geometry_mode: UrdfGeometryMode,
    /// Backend directory references for `package://` asset URLs, keyed by ROS package name.
    /// The asset backend resolves relative directory references from the URDF file.
    pub package_roots: BTreeMap<String, String>,
    /// Number of radial segments requested for round primitives. Defaults to 32.
    pub primitive_segments: u32,
}

impl Default for UrdfOptions {
    fn default() -> Self {
        Self {
            geometry_mode: UrdfGeometryMode::VisualOnly,
            package_roots: BTreeMap::new(),
            primitive_segments: 32,
        }
    }
}

impl UrdfOptions {
    /// Sets which link geometry elements are imported.
    #[must_use]
    pub fn with_geometry_mode(mut self, mode: UrdfGeometryMode) -> Self {
        self.geometry_mode = mode;
        self
    }

    /// Maps a ROS package name to its backend directory reference.
    #[must_use]
    pub fn with_package_root(
        mut self,
        package: impl Into<String>,
        root: impl Into<String>,
    ) -> Self {
        self.package_roots.insert(package.into(), root.into());
        self
    }

    /// Replaces the ROS `package://` root mapping.
    #[must_use]
    pub fn with_package_roots(mut self, roots: BTreeMap<String, String>) -> Self {
        self.package_roots = roots;
        self
    }

    /// Sets the radial segment count used for curved primitives.
    #[must_use]
    pub fn with_primitive_segments(mut self, segments: u32) -> Self {
        self.primitive_segments = segments;
        self
    }
}

impl ImportOption for UrdfOptions {}

/// Reads Unified Robot Description Format (URDF) geometry and kinematics.
#[derive(Debug, Clone, Copy, Default)]
pub struct UrdfImporter;

impl FormatImporter for UrdfImporter {
    fn info(&self) -> FormatInfo {
        FormatInfo::new("urdf", "Unified Robot Description Format (URDF)", &["urdf"])
    }

    fn can_read(&self, probe: &ProbeInput<'_>) -> MatchConfidence {
        if xml::has_root(probe.header, "robot") {
            MatchConfidence::High
        } else if probe
            .extension_hint
            .is_some_and(|ext| ext.eq_ignore_ascii_case("urdf"))
        {
            MatchConfidence::ExtensionOnly
        } else {
            MatchConfidence::None
        }
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        let bytes = ctx.read_primary()?;
        let robot = xml::read(&bytes, ctx.source_path(), ctx)?;
        if robot.name != "robot" {
            return Err(invalid("URDF root must be <robot>"));
        }
        let mut build = Build::new(ctx);
        build.scene.name = robot
            .attr("name")
            .map(|name| copy_text(name, build.ctx))
            .transpose()?;
        let links = kinematics::add_links(&robot, &mut build)?;
        geometry::add_geometry(&robot, &links, &mut build)?;
        Ok(build.scene)
    }

    fn list_dependencies(
        &self,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        let bytes = ctx.read_primary()?;
        let robot = xml::read(&bytes, ctx.source_path(), ctx)?;
        if robot.name != "robot" {
            return Err(invalid("URDF root must be <robot>"));
        }
        geometry::list_dependencies(&robot, ctx)
    }
}

fn required<'a>(element: &'a xml::Element, name: &str) -> Result<&'a str, ImportError> {
    element
        .attr(name)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| invalid(format_args!("URDF <{}> requires {name}", element.name)))
}

fn child<'a>(element: &'a xml::Element, name: &str) -> Result<&'a xml::Element, ImportError> {
    element
        .child(name)
        .ok_or_else(|| invalid(format_args!("URDF <{}> requires <{name}>", element.name)))
}

fn metadata(
    node: &mut Node,
    key: &'static str,
    value: MetadataValue,
    budget: &DecodeBudget,
) -> Result<(), ImportError> {
    budget.charge_arrays(&[(1, size_of::<(String, MetadataValue)>()), (key.len(), 1)])?;
    node.metadata.insert(key.to_owned(), value);
    Ok(())
}

#[derive(Default)]
struct Origin {
    xyz: [f64; 3],
    rpy: [f64; 3],
}

impl Origin {
    fn read(element: &xml::Element) -> Result<Self, ImportError> {
        let Some(origin) = element.child("origin") else {
            return Ok(Self::default());
        };
        let origin = Self {
            xyz: origin
                .attr("xyz")
                .map(floats64)
                .transpose()?
                .unwrap_or_default(),
            rpy: origin
                .attr("rpy")
                .map(floats64)
                .transpose()?
                .unwrap_or_default(),
        };
        if !origin
            .xyz
            .into_iter()
            .chain(origin.rpy)
            .all(|value| (value as f32).is_finite())
        {
            return Err(invalid("URDF origin exceeds the finite scene range"));
        }
        Ok(origin)
    }

    fn transform(&self) -> Result<AuthoredTransform64, ImportError> {
        Ok(AuthoredTransform64::Trs {
            translation: self.xyz,
            rotation: orientation::urdf(self.rpy)?,
            scale: [1.0; 3],
        })
    }
}
