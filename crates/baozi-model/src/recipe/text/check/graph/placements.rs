use super::*;

impl<'recipe> Graph<'recipe, '_, '_> {
    pub(super) fn placements(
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
        if group.is_none() && parent.is_none() {
            self.validate_transfer_dependencies()?;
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
        instance.validate_fields()?;
        let shape = match instance.source.as_deref() {
            Some(source) => self.definition(source, depth)?,
            None => Shape::assembly(Children::None, AssemblyContents::default()),
        };
        if !instance.morph_weights.is_empty() && shape.kind != ShapeKind::External {
            return Err(invalid(
                "placement has no morph targets; available targets: none",
            ));
        }
        if let Some(collision) = &instance.collision {
            self.source_with_bounds(collision, "collision", depth)?;
        }
        if let Some(joint) = &instance.joint {
            if group.is_none()
                && path.parent.is_none()
                && joint.kind == crate::recipe::KinematicJointKind::Fixed
            {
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
}
