//! Fluent Rust authoring for the canonical recipe graph.

use std::collections::BTreeMap;

use crate::error::{ModelError, ModelErrorKind};
use crate::material::MaterialDef;
use crate::ops::{DeformKind, ShellDirection};
use crate::profile::Profile2D;
use crate::recipe::{AnimationTrackDef, InstanceNode, NodeDef, Recipe, TransformDef};
use crate::selector::{EdgeSelector, FaceSelector, SelectorAssertion};
use crate::{LoftSection, Path3D};

/// Builds a Recipe v1 while preserving authored placement and animation order.
/// Duplicate definitions and materials are reported by [`Self::build`].
#[derive(Debug, Default)]
pub struct RecipeBuilder {
    recipe: Recipe,
    error: Option<ModelError>,
}

impl RecipeBuilder {
    /// Starts an empty recipe.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the model's display name.
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.recipe.name = Some(name.into());
        self
    }

    /// Registers a reusable modeling operation.
    pub fn define(mut self, name: impl Into<String>, node: NodeDef) -> Self {
        insert_named(&mut self.recipe.defs, &mut self.error, name.into(), node);
        self
    }

    /// Defines a box centered at its local origin.
    pub fn box_part(self, name: impl Into<String>, size: [f64; 3]) -> Self {
        self.define(name, NodeDef::Box { size })
    }

    /// Sweeps a 2D profile along a 3D path using rotation-minimizing frames.
    pub fn sweep(
        self,
        name: impl Into<String>,
        profile: Profile2D,
        path: Path3D,
        scale_end: Option<f64>,
    ) -> Self {
        self.define(
            name,
            NodeDef::Sweep {
                profile,
                path,
                scale_end,
            },
        )
    }

    /// Lofts an ordered list of placed 2D profiles into a closed solid.
    pub fn loft(
        self,
        name: impl Into<String>,
        sections: Vec<LoftSection>,
        closed: bool,
        resample_segments: Option<u32>,
    ) -> Self {
        self.define(
            name,
            NodeDef::Loft {
                sections,
                closed,
                resample_segments,
            },
        )
    }

    /// Offsets a convex planar solid into a closed or open-faced wall shell.
    pub fn shell(
        self,
        name: impl Into<String>,
        source: impl Into<String>,
        thickness: f64,
        direction: ShellDirection,
        open_faces: Option<FaceSelector>,
        assertion: SelectorAssertion,
    ) -> Self {
        self.define(
            name,
            NodeDef::Shell {
                source: source.into(),
                thickness,
                direction,
                open_faces,
                assertion,
            },
        )
    }

    /// Applies a bounded bend, twist, or taper to a polygon solid.
    pub fn deform(
        self,
        name: impl Into<String>,
        source: impl Into<String>,
        deform: DeformKind,
        segments: Option<u32>,
    ) -> Self {
        self.define(
            name,
            NodeDef::Deform {
                source: source.into(),
                deform,
                segments,
            },
        )
    }

    /// Applies a flat chamfer to selected convex logical edges.
    pub fn bevel_edges(
        self,
        name: impl Into<String>,
        source: impl Into<String>,
        selector: EdgeSelector,
        width: f64,
        segments: u32,
        assertion: SelectorAssertion,
    ) -> Self {
        self.define(
            name,
            NodeDef::BevelEdges {
                source: source.into(),
                selector,
                width,
                segments,
                assertion,
            },
        )
    }

    /// Registers a reusable material.
    pub fn material(mut self, name: impl Into<String>, material: MaterialDef) -> Self {
        insert_named(
            &mut self.recipe.materials,
            &mut self.error,
            name.into(),
            material,
        );
        self
    }

    /// Appends a root placement.
    pub fn root(mut self, root: InstanceNode) -> Self {
        self.recipe.roots.push(root);
        self
    }

    /// Appends an animation track.
    pub fn animation(mut self, track: AnimationTrackDef) -> Self {
        self.recipe.animations.push(track);
        self
    }

    /// Finishes the recipe and checks names, material factors, and float validity.
    /// Definition references and modeling operations are resolved by the compiler.
    pub fn build(self) -> Result<Recipe, ModelError> {
        if let Some(error) = self.error {
            return Err(error);
        }
        self.recipe.normalized()
    }
}

fn insert_named<T>(
    map: &mut BTreeMap<String, T>,
    error: &mut Option<ModelError>,
    name: String,
    value: T,
) {
    match map.entry(name) {
        std::collections::btree_map::Entry::Occupied(entry) => {
            error.get_or_insert_with(|| {
                ModelError::new(ModelErrorKind::DuplicateName, "duplicate recipe name")
                    .at_node(entry.key())
            });
        }
        std::collections::btree_map::Entry::Vacant(entry) => {
            entry.insert(value);
        }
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
}
