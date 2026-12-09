use super::{Graph, ModelError, ModelErrorKind, ShapeKind, SocketMatch, charge_map_entry};
use crate::budget::ModelLedger;
use crate::csg::CsgControl;
use crate::math::{cross, is_finite, length, normalize};
use crate::recipe::{FrameSpec, Recipe};

pub(in crate::recipe) fn validate_frame_dependencies(
    recipe: &Recipe,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    let mut graph = Graph::new(recipe, ledger, control);
    for (name, node) in &recipe.defs {
        if node.frame_specs().next().is_some() {
            graph.deferred_definition(name, 1)?;
        }
    }
    Ok(())
}

impl<'recipe> Graph<'recipe, '_, '_> {
    pub(super) fn add_socket(
        &mut self,
        owner: &'recipe str,
        name: &'recipe str,
    ) -> Result<(), ModelError> {
        self.step()?;
        if name.is_empty() || name.contains('/') {
            return Err(ModelError::new(
                ModelErrorKind::InvalidSocket,
                "socket name must be nonempty and contain no path separator",
            ));
        }
        charge_map_entry::<(&str, &str), ()>(self.ledger)?;
        if !self.local_sockets.insert((owner, name)) {
            return Err(ModelError::new(
                ModelErrorKind::DuplicateName,
                format!("duplicate socket {name:?}"),
            ));
        }
        Ok(())
    }

    pub(super) fn validate_frame(
        &mut self,
        mut frame: &'recipe FrameSpec,
        depth: usize,
    ) -> Result<(), ModelError> {
        let mut levels = 1;
        loop {
            self.step()?;
            self.ledger.check_depth(levels)?;
            match frame {
                FrameSpec::Explicit { origin, normal, up } => {
                    let valid_axes = normalize(*up)
                        .zip(normalize(*normal))
                        .is_some_and(|(up, normal)| length(cross(up, normal)) > 1e-12);
                    if !is_finite(*origin) || !valid_axes {
                        return Err(super::invalid(
                            "frame requires a finite origin and nonparallel normal and up",
                        ));
                    }
                    return Ok(());
                }
                FrameSpec::Face { source, up, .. } => {
                    if up.is_some_and(|up| normalize(up).is_none()) {
                        return Err(super::invalid("face_frame up must be finite and nonzero"));
                    }
                    let shape = self.definition(source, depth)?;
                    if !matches!(shape.kind, ShapeKind::Solid | ShapeKind::Polygon) {
                        return Err(super::invalid(
                            "face_frame requires a polygon or Boolean solid",
                        ));
                    }
                    return Ok(());
                }
                FrameSpec::Socket { source, socket } => {
                    self.definition(source, depth)?;
                    return self.require_named_socket(source, socket);
                }
                FrameSpec::Transform {
                    base,
                    translate_local,
                    rotate_z_deg,
                } => {
                    if !is_finite(*translate_local) || !rotate_z_deg.is_finite() {
                        return Err(super::invalid(
                            "frame translation and rotation must be finite",
                        ));
                    }
                    frame = base;
                    levels += 1;
                }
            }
        }
    }

    pub(super) fn require_named_socket(
        &mut self,
        source: &'recipe str,
        name: &'recipe str,
    ) -> Result<(), ModelError> {
        match self.find_socket(source, name, 1)? {
            SocketMatch::Unique => Ok(()),
            SocketMatch::Missing => Err(ModelError::new(
                ModelErrorKind::MissingSocket,
                format!("missing socket {name:?}"),
            )),
            SocketMatch::Ambiguous => Err(ModelError::new(
                ModelErrorKind::DuplicateName,
                format!("ambiguous socket {name:?} across group children"),
            )),
        }
    }
}
