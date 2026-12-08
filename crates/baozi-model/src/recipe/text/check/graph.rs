//! Structural checks on the active, expanded recipe.

use std::collections::{BTreeMap, BTreeSet};

use super::super::charge_map_entry;
use super::TextDiagnostic;
use crate::budget::ModelLedger;
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind, ModelErrorSubject};
use crate::recipe::{
    ALIGN_AXES_REQUIRED, AttachToParent, CollisionProxyKind, InstanceNode, NodeDef, Recipe,
};
use crate::rig::{invalid, validate_skeletons};
use crate::socket::{BuiltInAnchor, Socket, SocketFrame, SocketRef};

mod frames;
mod modifiers;
mod rigs;
mod symbols;
mod targets;

pub(in crate::recipe) use frames::validate_frame_dependencies;
pub(in crate::recipe::text) use modifiers::refine_mesh_error;
pub(in crate::recipe::text) use symbols::validate_placement_symbols;

#[cfg(test)]
mod tests;

/// Checks structural references in a resolved recipe without evaluating geometry or loading assets.
pub fn check_recipe_graph(
    recipe: &Recipe,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Vec<TextDiagnostic>, ModelError> {
    Graph::new(recipe, ledger, control).validate()?;
    Ok(Vec::new())
}

struct Graph<'recipe, 'ledger, 'control> {
    recipe: &'recipe Recipe,
    ledger: &'ledger mut ModelLedger,
    control: CsgControl<'control>,
    // An entry without a shape is active on the definition stack.
    definitions: BTreeMap<&'recipe str, Option<Shape<'recipe>>>,
    local_sockets: BTreeSet<(&'recipe str, &'recipe str)>,
    socket_matches: BTreeMap<(&'recipe str, &'recipe str), SocketLookup>,
}

#[derive(Clone, Copy)]
struct Shape<'recipe> {
    socket_owner: Option<&'recipe str>,
    children: Children<'recipe>,
    contents: AssemblyContents,
    kind: ShapeKind,
}

#[derive(Clone, Copy, Default)]
struct AssemblyContents {
    may_have_bounds: bool,
    contains_external: bool,
}

impl AssemblyContents {
    fn merge(self, other: Self) -> Self {
        Self {
            may_have_bounds: self.may_have_bounds || other.may_have_bounds,
            contains_external: self.contains_external || other.contains_external,
        }
    }
}

impl<'recipe> Shape<'recipe> {
    const POLYGON: Self = Self {
        socket_owner: None,
        children: Children::None,
        contents: AssemblyContents {
            may_have_bounds: true,
            contains_external: false,
        },
        kind: ShapeKind::Polygon,
    };

    const fn assembly(children: Children<'recipe>, contents: AssemblyContents) -> Self {
        Self {
            socket_owner: None,
            children,
            contents,
            kind: ShapeKind::Assembly,
        }
    }

    fn is_mesh(self) -> bool {
        matches!(self.kind, ShapeKind::Polygon | ShapeKind::Solid)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ShapeKind {
    Polygon,
    Solid,
    External,
    Assembly,
}

#[derive(Clone, Copy)]
enum Children<'recipe> {
    None,
    Group {
        owner: &'recipe str,
        placements: &'recipe [InstanceNode],
    },
    Pair {
        owner: &'recipe str,
        target: &'recipe str,
        child: &'recipe str,
        names: [Option<&'recipe str>; 2],
    },
    Array(&'recipe str, usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SocketMatch {
    Missing,
    Unique,
    Ambiguous,
}

impl SocketMatch {
    fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::Missing, found) | (found, Self::Missing) => found,
            _ => Self::Ambiguous,
        }
    }
}

#[derive(Clone, Copy)]
struct SocketLookup {
    found: SocketMatch,
    checked_depth: usize,
}

impl<'recipe, 'ledger, 'control> Graph<'recipe, 'ledger, 'control> {
    fn new(
        recipe: &'recipe Recipe,
        ledger: &'ledger mut ModelLedger,
        control: CsgControl<'control>,
    ) -> Self {
        Self {
            recipe,
            ledger,
            control,
            definitions: BTreeMap::new(),
            local_sockets: BTreeSet::new(),
            socket_matches: BTreeMap::new(),
        }
    }

    fn validate(mut self) -> Result<(), ModelError> {
        self.control.check()?;
        if self.recipe.schema_version != crate::RECIPE_SCHEMA_VERSION {
            return Err(ModelError::new(
                ModelErrorKind::UnsupportedSchemaVersion,
                format!(
                    "unsupported recipe schema version {}",
                    self.recipe.schema_version
                ),
            ));
        }
        for (name, texture) in self.recipe.textures.iter() {
            self.step()?;
            texture.validate().map_err(|error| error.at_node(name))?;
        }
        for (name, material) in &self.recipe.materials {
            self.step()?;
            material
                .validate()
                .map_err(|error| error.at_material(name))?;
            for slot in [
                &material.base_color_texture,
                &material.metallic_roughness_texture,
                &material.normal_texture,
                &material.emissive_texture,
                &material.occlusion_texture,
            ]
            .into_iter()
            .flatten()
            {
                require(&self.recipe.textures, "texture", &slot.texture)
                    .map_err(|error| error.at_material(name))?;
            }
        }
        validate_skeletons(&self.recipe.skeletons, self.ledger, self.control)?;
        for name in self.recipe.defs.keys() {
            self.definition(name, 1)?;
        }
        self.placements(&self.recipe.roots, None, None, 1)?;
        self.validate_targets()
    }

    fn step(&mut self) -> Result<(), ModelError> {
        self.control.check()?;
        self.ledger.charge_work(1)
    }

    fn definition(
        &mut self,
        name: &'recipe str,
        depth: usize,
    ) -> Result<Shape<'recipe>, ModelError> {
        self.step()?;
        if let Some(entry) = self.definitions.get(name) {
            return entry.ok_or_else(|| {
                ModelError::new(ModelErrorKind::CycleDetected, "cyclic definition reference")
                    .at_definition(name)
            });
        }
        let node = self
            .recipe
            .defs
            .get(name)
            .ok_or_else(|| unknown("definition", name))?;
        self.ledger
            .check_depth(depth)
            .and_then(|()| charge_map_entry::<&str, Option<Shape<'_>>>(self.ledger))
            .map_err(|error| error.at_definition(name))?;
        self.definitions.insert(name, None);
        let shape = self
            .operation(name, node, depth + 1)
            .map_err(|error| error.at_definition(name))?;
        self.definitions.insert(name, Some(shape));
        Ok(shape)
    }

    fn operation(
        &mut self,
        name: &'recipe str,
        node: &'recipe NodeDef,
        depth: usize,
    ) -> Result<Shape<'recipe>, ModelError> {
        let shape = match node {
            NodeDef::Transform { source, .. } | NodeDef::Mirror { source, .. } => {
                self.definition(source, depth)?
            }
            NodeDef::Align {
                source,
                target,
                x,
                y,
                z,
            } => {
                let axes = [x, y, z];
                if axes.iter().all(|axis| axis.is_none()) {
                    return Err(invalid(ALIGN_AXES_REQUIRED));
                }
                if axes
                    .into_iter()
                    .flatten()
                    .any(|axis| !axis.offset.is_finite())
                {
                    return Err(invalid("align offsets must be finite"));
                }
                let shape = self.source_with_bounds(source, "align source", depth)?;
                self.source_with_bounds(target, "align target", depth)?;
                shape
            }
            NodeDef::ConditionExternal { source, steps } => {
                self.ledger.charge_work(steps.len())?;
                crate::external::validate_cleanup_steps(steps)?;
                let shape = self.definition(source, depth)?;
                let solid_import = shape.kind == ShapeKind::Solid
                    && matches!(
                        self.recipe.defs[source],
                        NodeDef::ExternalSolid { .. } | NodeDef::ConditionExternal { .. }
                    );
                if shape.kind != ShapeKind::External && !solid_import {
                    return Err(invalid(
                        "condition_external requires an external scene or an external_solid import before fit_bounds or other mesh operations",
                    ));
                }
                shape
            }
            NodeDef::FitBounds {
                source,
                target_extent_m,
                fit_box_m,
                ..
            } => {
                if target_extent_m.is_some() == fit_box_m.is_some() {
                    return Err(invalid(
                        "fit_bounds requires exactly one of target_extent_m or fit_box_m",
                    ));
                }
                self.source_with_bounds(source, "fit_bounds", depth)?
            }
            NodeDef::Shell { source, .. }
            | NodeDef::InsetFaces { source, .. }
            | NodeDef::ExtrudeFaces { source, .. }
            | NodeDef::Deform { source, .. }
            | NodeDef::BevelEdges { source, .. }
            | NodeDef::Subdivide { source, .. }
            | NodeDef::AutoUv { source, .. }
            | NodeDef::BakeSurfaceMaps { source, .. } => {
                self.mesh_modifier(source, depth, ShapeKind::Polygon)?
            }
            NodeDef::TagFaces { source, .. } | NodeDef::AsOrigin { source, .. } => {
                self.face_group_modifier(source, depth)?
            }
            NodeDef::FaceFeature {
                source, operation, ..
            } => match operation {
                crate::recipe::FaceFeatureOp::DefineSockets { sockets } => {
                    let mut shape = self.definition(source, depth)?;
                    for (socket, frame) in sockets {
                        self.validate_frame(frame, depth)?;
                        self.add_socket(name, socket)?;
                    }
                    shape.socket_owner = Some(name);
                    shape
                }
                operation => {
                    if let crate::recipe::FaceFeatureOp::InFrame { frame, .. } = operation {
                        self.validate_frame(frame, depth)?;
                    }
                    self.mesh_modifier(source, depth, ShapeKind::Solid)?
                }
            },
            NodeDef::ProjectDecal {
                source,
                pattern,
                frame,
                ..
            } => {
                if let Some(frame) = frame {
                    self.validate_frame(frame, depth)?;
                }
                self.validate_decal_pattern(pattern)?;
                self.face_group_modifier(source, depth)?
            }
            NodeDef::PaintMaterial {
                source, material, ..
            } => {
                require(&self.recipe.materials, "material", material)?;
                self.face_group_modifier(source, depth)?
            }
            NodeDef::DefineSockets { source, sockets } => {
                let mut shape = self.definition(source, depth)?;
                self.define_sockets(name, sockets)?;
                shape.socket_owner = Some(name);
                shape
            }
            NodeDef::ArrayLinear { source, count, .. }
            | NodeDef::ArrayRadial { source, count, .. } => {
                let shape = self.definition(source, depth)?;
                Shape::assembly(
                    Children::Array(source, *count),
                    if *count == 0 {
                        AssemblyContents::default()
                    } else {
                        shape.contents
                    },
                )
            }
            NodeDef::Group { children } => Shape::assembly(
                Children::Group {
                    owner: name,
                    placements: children,
                },
                self.placements(children, Some(name), None, depth)?,
            ),
            NodeDef::AttachSocket {
                target,
                target_socket,
                child,
                child_socket,
                target_name,
                child_name,
            } => {
                let pair = self.pair(
                    name,
                    target,
                    child,
                    [target_name.as_deref(), child_name.as_deref()],
                    depth,
                )?;
                self.require_socket(target, target_socket)?;
                self.require_socket(child, child_socket)?;
                pair
            }
            NodeDef::PlaceOnTop {
                target,
                child,
                target_name,
                child_name,
                ..
            } => {
                let pair = self.pair(
                    name,
                    target,
                    child,
                    [target_name.as_deref(), child_name.as_deref()],
                    depth,
                )?;
                self.require_stack(target, child)?;
                pair
            }
            NodeDef::Boolean { left, right, .. } => self.boolean(left, right, depth)?,
            NodeDef::CollisionProxy { source, kind, .. } => {
                kind.validate()?;
                self.source_with_bounds(source, "collision_proxy", depth)?;
                if matches!(kind, CollisionProxyKind::ConvexDecomposition { .. }) {
                    Shape::assembly(Children::None, Shape::POLYGON.contents)
                } else {
                    Shape::POLYGON
                }
            }
            NodeDef::ExternalSolid { material, .. } => {
                if let Some(material) = material {
                    require(&self.recipe.materials, "material", material)?;
                }
                Shape {
                    kind: ShapeKind::Solid,
                    ..Shape::POLYGON
                }
            }
            NodeDef::ExternalPart { .. } => Shape {
                kind: ShapeKind::External,
                contents: AssemblyContents {
                    contains_external: true,
                    ..Shape::POLYGON.contents
                },
                ..Shape::POLYGON
            },
            NodeDef::Box { .. }
            | NodeDef::ChamferedBox { .. }
            | NodeDef::Cylinder { .. }
            | NodeDef::Cone { .. }
            | NodeDef::Sphere { .. }
            | NodeDef::Capsule { .. }
            | NodeDef::Torus { .. }
            | NodeDef::Sweep { .. }
            | NodeDef::Loft { .. }
            | NodeDef::Extrude { .. }
            | NodeDef::Revolve { .. } => Shape::POLYGON,
        };
        Ok(shape)
    }

    fn source_with_bounds(
        &mut self,
        source: &'recipe str,
        operation: &str,
        depth: usize,
    ) -> Result<Shape<'recipe>, ModelError> {
        let shape = self.definition(source, depth)?;
        if !shape.contents.may_have_bounds {
            return Err(invalid(format!(
                "{operation} requires nonempty evaluated bounds"
            )));
        }
        Ok(shape)
    }

    fn define_sockets(
        &mut self,
        owner: &'recipe str,
        sockets: &'recipe [Socket],
    ) -> Result<(), ModelError> {
        for socket in sockets {
            SocketFrame::new(socket.origin, socket.up, socket.forward)?;
            self.add_socket(owner, &socket.name)?;
        }
        Ok(())
    }

    fn placements(
        &mut self,
        placements: &'recipe [InstanceNode],
        group: Option<&str>,
        parent: Option<&PlacementPath<'_, 'recipe>>,
        depth: usize,
    ) -> Result<AssemblyContents, ModelError> {
        let mut contents = AssemblyContents::default();
        for (index, instance) in placements.iter().enumerate() {
            let path = PlacementPath {
                instance,
                index,
                parent,
            };
            let child = self
                .placement(&path, group, depth)
                .map_err(|error| path.attribute(group, error, self.ledger))?;
            contents = contents.merge(child);
        }
        Ok(contents)
    }

    fn placement(
        &mut self,
        path: &PlacementPath<'_, 'recipe>,
        group: Option<&str>,
        depth: usize,
    ) -> Result<AssemblyContents, ModelError> {
        self.step()?;
        self.ledger.check_depth(depth)?;
        let instance = path.instance;
        if let Some(name) = &instance.name {
            targets::validate_name(name)?;
        }
        instance.validate_pivot()?;
        let shape = match instance.source.as_deref() {
            Some(source) => self.definition(source, depth)?,
            None => Shape::assembly(Children::None, AssemblyContents::default()),
        };
        if let Some(collision) = &instance.collision {
            self.source_with_bounds(collision, "collision", depth)?;
        }
        if let Some(joint) = &instance.joint {
            if group.is_none() && path.parent.is_none() {
                return Err(invalid("joint requires a parent link placement"));
            }
            joint.lower()?;
        }
        if let Some(body) = &instance.rigid_body {
            body.validate()?;
            crate::recipe::validate_rigid_body_scale(instance.transform.scale)?;
        }
        if let Some(material) = &instance.material {
            require(&self.recipe.materials, "material", material)?;
        }
        if let Some(skin) = &instance.skin {
            let group_skin = instance.source.is_some()
                && shape.kind == ShapeKind::Assembly
                && !shape.contents.contains_external;
            if !shape.is_mesh() && !group_skin {
                return Err(invalid(
                    "skin binding requires compiled mesh geometry or a group of meshes",
                ));
            }
            self.validate_skin(skin)?;
        }
        if let (Some(attach), Some(source)) = (&instance.attach, instance.source.as_deref()) {
            // A mount resolves against the sources, before either explicit child tree is added.
            let parent_source = path.parent.filter(|_| !instance.ground)
                .and_then(|parent| parent.instance.source.as_deref())
                .ok_or_else(|| invalid("`attach` requires a parent placement with a source and cannot be combined with `ground`"))?;
            match attach {
                AttachToParent::OnTop { .. } => {
                    self.require_stack(parent_source, source)?;
                }
                AttachToParent::Socket {
                    parent_socket,
                    child_socket,
                    ..
                } => {
                    self.require_socket(parent_source, parent_socket)?;
                    self.require_socket(source, child_socket)?;
                }
            }
        }
        let children = self.placements(&instance.children, group, Some(path), depth + 1)?;
        let contents = shape.contents.merge(children);
        if instance.ground && !contents.may_have_bounds {
            return Err(invalid("cannot ground a placement without bounds"));
        }
        Ok(contents)
    }

    fn require_socket(
        &mut self,
        source: &'recipe str,
        socket: &'recipe SocketRef,
    ) -> Result<(), ModelError> {
        match socket {
            SocketRef::Named(name) => self.require_named_socket(source, name),
            SocketRef::Anchor(anchor) => self.require_anchor(source, *anchor),
        }
    }

    fn require_stack(&self, target: &str, child: &str) -> Result<(), ModelError> {
        self.require_anchor(target, BuiltInAnchor::TopCenter)?;
        self.require_anchor(child, BuiltInAnchor::BottomCenter)
    }

    fn require_anchor(&self, source: &str, anchor: BuiltInAnchor) -> Result<(), ModelError> {
        // Only a structurally empty assembly is known to lack bounds here.
        if self.shape(source).contents.may_have_bounds {
            Ok(())
        } else {
            Err(ModelError::new(
                ModelErrorKind::MissingSocket,
                format!("cannot resolve {anchor:?} on empty bounds"),
            ))
        }
    }

    fn shape(&self, name: &str) -> Shape<'recipe> {
        self.definitions[name].expect("validated definition dependency")
    }

    fn find_socket(
        &mut self,
        source: &'recipe str,
        name: &'recipe str,
        depth: usize,
    ) -> Result<SocketMatch, ModelError> {
        self.step()?;
        self.ledger.check_depth(depth)?;
        let key = (source, name);
        let cached = self.socket_matches.get(&key);
        if let Some(entry) = cached
            && depth <= entry.checked_depth
        {
            return Ok(entry.found);
        }
        if cached.is_none() {
            charge_map_entry::<(&str, &str), SocketLookup>(self.ledger)?;
        }
        let shape = self.shape(source);
        let found = if shape
            .socket_owner
            .is_some_and(|owner| self.local_sockets.contains(&(owner, name)))
        {
            SocketMatch::Unique
        } else {
            self.child_sockets(shape.children, name, depth + 1)?
        };
        self.socket_matches.insert(
            key,
            SocketLookup {
                found,
                checked_depth: depth,
            },
        );
        Ok(found)
    }

    fn child_sockets(
        &mut self,
        children: Children<'recipe>,
        name: &'recipe str,
        depth: usize,
    ) -> Result<SocketMatch, ModelError> {
        match children {
            Children::None | Children::Array(_, 0) => Ok(SocketMatch::Missing),
            Children::Group { placements, .. } => self.placement_sockets(placements, name, depth),
            Children::Pair {
                target,
                child,
                names,
                ..
            } => {
                let nested = names != [None; 2];
                let found = self.find_socket(target, name, depth)?;
                if !nested && found == SocketMatch::Ambiguous {
                    return Ok(found);
                }
                let child = self.find_socket(child, name, depth + usize::from(nested))?;
                Ok(found.merge(child))
            }
            Children::Array(source, count) => {
                let found = self.find_socket(source, name, depth)?;
                Ok(if count > 1 { found.merge(found) } else { found })
            }
        }
    }

    fn placement_sockets(
        &mut self,
        placements: &'recipe [InstanceNode],
        name: &'recipe str,
        depth: usize,
    ) -> Result<SocketMatch, ModelError> {
        let mut found = SocketMatch::Missing;
        for placement in placements {
            if let Some(source) = placement.source.as_deref() {
                found = found.merge(self.find_socket(source, name, depth)?);
            }
            let explicit = self.placement_sockets(&placement.children, name, depth + 1)?;
            found = found.merge(explicit);
            if found == SocketMatch::Ambiguous {
                break;
            }
        }
        Ok(found)
    }
}

struct PlacementPath<'path, 'recipe> {
    instance: &'recipe InstanceNode,
    index: usize,
    parent: Option<&'path Self>,
}

impl PlacementPath<'_, '_> {
    fn attribute(
        &self,
        group: Option<&str>,
        mut error: ModelError,
        ledger: &mut ModelLedger,
    ) -> ModelError {
        if error.node.is_some() {
            return error;
        }
        let path = || std::iter::successors(Some(self), |entry| entry.parent);
        let len = path().count();
        let name = self.instance.label();
        let allocation = ledger
            .charge_buffer(len, size_of::<usize>())
            .and_then(|()| ledger.charge_memory(size_of::<ModelErrorSubject>()))
            .and_then(|()| ledger.charge_memory(name.len()))
            .and_then(|()| ledger.charge_memory(group.map_or(0, str::len)));
        if allocation.is_ok() {
            let mut indices = Vec::with_capacity(len);
            indices.extend(path().map(|entry| entry.index));
            indices.reverse();
            error.node = Some(name.to_owned());
            error.subject = Some(Box::new(ModelErrorSubject::Placement {
                group: group.map(str::to_owned),
                indices,
            }));
        }
        error
    }
}

fn require<T>(
    collection: &BTreeMap<String, T>,
    category: &str,
    name: &str,
) -> Result<(), ModelError> {
    if collection.contains_key(name) {
        Ok(())
    } else {
        Err(unknown(category, name))
    }
}

fn unknown(category: &str, name: &str) -> ModelError {
    ModelError::new(
        ModelErrorKind::UnknownReference,
        format!("unknown {category} {name:?}"),
    )
}
