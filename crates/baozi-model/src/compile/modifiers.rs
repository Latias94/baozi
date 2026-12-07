use std::collections::BTreeMap;
use std::sync::Arc;

use super::evaluate::{polygon, polygon_arc};
use super::{Evaluated, Evaluator, Shape};
use crate::budget::ModelLedger;
use crate::error::{DiagnosticSeverity, ModelDiagnostic, ModelError, ModelErrorKind};
use crate::math::IDENTITY;
use crate::mesh::{FaceId, PolyMesh};
use crate::ops::{self, DeformKind};
use crate::recipe::NodeDef;
use crate::selector::{
    FaceSelector, SelectorAssertion, explain_edge_mismatch, explain_face_mismatch,
};
use crate::socket::Socket;

type NamedSockets = Arc<BTreeMap<String, Socket>>;

impl Evaluator<'_, '_> {
    pub(super) fn eval_modifier(
        &mut self,
        op: &NodeDef,
        name: &str,
    ) -> Result<Evaluated, ModelError> {
        match op {
            NodeDef::InsetFaces {
                source,
                selector,
                distance,
                depth,
                individual,
                assertion,
            } => {
                let (mesh, sockets) = self.modifier_input(source, None)?;
                let mesh = ops::face_ops::inset_faces_with_control(
                    &mesh,
                    selector,
                    *distance,
                    *depth,
                    *individual,
                    assertion,
                    Some(source),
                    &mut self.ledger,
                    self.control,
                )
                .map_err(|error| self.face_mismatch(error, Some(selector), &mesh, source))?;
                Ok(Evaluated {
                    sockets,
                    ..polygon(mesh)
                })
            }
            NodeDef::ExtrudeFaces {
                source,
                selector,
                distance,
                scale,
                individual,
                assertion,
            } => {
                let (mesh, sockets) = self.modifier_input(source, None)?;
                let mesh = ops::face_ops::extrude_faces_with_control(
                    &mesh,
                    selector,
                    *distance,
                    *scale,
                    *individual,
                    assertion,
                    Some(source),
                    &mut self.ledger,
                    self.control,
                )
                .map_err(|error| self.face_mismatch(error, Some(selector), &mesh, source))?;
                Ok(Evaluated {
                    sockets,
                    ..polygon(mesh)
                })
            }
            NodeDef::Shell {
                source,
                thickness,
                direction,
                open_faces,
                assertion,
            } => {
                let (mesh, sockets) = self.modifier_input(source, None)?;
                let mesh = ops::shell::make_shell_with_control(
                    &mesh,
                    *thickness,
                    *direction,
                    open_faces.as_ref(),
                    assertion,
                    Some(source),
                    &mut self.ledger,
                    self.control,
                )
                .map_err(|error| self.face_mismatch(error, open_faces.as_ref(), &mesh, source))?;
                Ok(Evaluated {
                    sockets,
                    ..polygon(mesh)
                })
            }
            NodeDef::Deform {
                source,
                deform,
                segments,
            } => {
                let (mesh, sockets) = self.modifier_input(source, Some(*deform))?;
                let mesh = ops::deform::make_deform_with_control(
                    &mesh,
                    *deform,
                    *segments,
                    &mut self.ledger,
                    self.control,
                )?;
                Ok(Evaluated {
                    sockets,
                    ..polygon(mesh)
                })
            }
            NodeDef::BevelEdges {
                source,
                selector,
                width,
                segments,
                assertion,
            } => {
                let (mesh, sockets) = self.modifier_input(source, None)?;
                let replacement = ops::bevel_edges::bevel_replacement_with_control(
                    &mesh,
                    selector,
                    *width,
                    *segments,
                    assertion,
                    Some(source),
                    &mut self.ledger,
                    self.control,
                )
                .map_err(|error| {
                    explain_edge_mismatch(
                        error,
                        selector,
                        &mesh,
                        source,
                        &mut self.ledger,
                        self.control,
                    )
                })?;
                let value = match replacement {
                    Some(mesh) => polygon(mesh),
                    None => polygon_arc(mesh),
                };
                Ok(Evaluated { sockets, ..value })
            }
            NodeDef::Subdivide {
                source,
                levels,
                scheme,
                creases,
                smooth_normals,
            } => {
                if matches!(self.eval(source)?.shape, Shape::Solid(_)) {
                    self.diagnostics.push(ModelDiagnostic {
                        code: "model.subdivide_post_boolean".into(),
                        severity: DiagnosticSeverity::Warning,
                        message: "Subdivision of recovered Boolean faces can change the hard-surface silhouette".into(),
                        node: Some(name.to_owned()),
                    });
                }
                let (mesh, sockets) = self.modifier_input(source, None)?;
                let mesh = ops::subdivide::subdivide_with_origin(
                    &mesh,
                    *levels,
                    *scheme,
                    creases,
                    *smooth_normals,
                    Some(source),
                    &mut self.ledger,
                    self.control,
                )?;
                Ok(Evaluated {
                    sockets,
                    ..polygon(mesh)
                })
            }
            NodeDef::PaintMaterial {
                source,
                selector,
                material,
                assertion,
            } => {
                let slot = self.material(material)?;
                let (mut value, faces) = self.face_selection(source, selector, *assertion)?;
                if faces.is_empty() {
                    return Ok(value);
                }
                let mesh = self.edit_polygon(&mut value)?;
                for id in faces {
                    self.control.check()?;
                    mesh.faces[id.0 as usize].meta.material = slot;
                }
                Ok(value)
            }
            NodeDef::TagFaces {
                source,
                selector,
                tag,
                assertion,
            } => {
                let (mut value, faces) = self.face_selection(source, selector, *assertion)?;
                if faces.is_empty() {
                    return Ok(value);
                }
                let Shape::Polygon(mesh, _) = &value.shape else {
                    unreachable!()
                };
                if mesh.tags.get(tag).is_none() {
                    self.ledger.charge_memory(128)?;
                    self.ledger.charge_buffer(tag.len(), 2)?;
                }
                for id in &faces {
                    self.control.check()?;
                    let count = mesh.faces[id.0 as usize].meta.tags.len();
                    self.ledger
                        .charge_buffer(count.max(2), 2 * size_of::<crate::material::TagId>())?;
                    self.ledger.charge_work(count)?;
                }
                let mesh = self.edit_polygon(&mut value)?;
                let tag = mesh.tags.intern(tag);
                for id in faces {
                    self.control.check()?;
                    let tags = &mut mesh.faces[id.0 as usize].meta.tags;
                    if !tags.contains(&tag) {
                        tags.push(tag);
                    }
                }
                Ok(value)
            }
            _ => unreachable!("polygon modifier dispatch"),
        }
    }

    pub(super) fn modifier_input(
        &mut self,
        source: &str,
        deform: Option<DeformKind>,
    ) -> Result<(Arc<PolyMesh>, NamedSockets), ModelError> {
        let source = self.eval(source)?;
        self.modifier_geometry(&source, deform)
    }

    fn modifier_geometry(
        &mut self,
        source: &Evaluated,
        deform: Option<DeformKind>,
    ) -> Result<(Arc<PolyMesh>, NamedSockets), ModelError> {
        let mesh = match &source.shape {
            Shape::Polygon(mesh, counts) => {
                let mut mesh = Arc::clone(mesh);
                if source.mat != IDENTITY {
                    bill_mesh_copy(&mut self.ledger, &mesh, *counts, self.control)?;
                    // Transform stages new face records and may rebuild reflected adjacency.
                    let corners = mesh.half_edges().len();
                    self.ledger.charge_buffer(corners, 192)?;
                    self.ledger.charge_work(crate::budget::product(
                        corners,
                        1 + corners.checked_ilog2().unwrap_or(0) as usize,
                    )?)?;
                    for face in &mesh.faces {
                        self.control.check()?;
                        self.ledger
                            .charge_buffer(face.meta.tags.len() + face.meta.origins.len(), 4)?;
                    }
                    Arc::make_mut(&mut mesh).transform(&source.mat)?;
                    self.control.check()?;
                }
                mesh
            }
            Shape::Solid(solid) => {
                Arc::new(solid.to_poly_mesh(&source.mat, &mut self.ledger, self.control)?)
            }
            Shape::Group(_) | Shape::External(_) => return Err(needs_polygon()),
        };
        let sockets = self.modifier_sockets(source, &mesh, deform)?;
        Ok((mesh, sockets))
    }

    fn modifier_sockets(
        &mut self,
        source: &Evaluated,
        mesh: &PolyMesh,
        deform: Option<DeformKind>,
    ) -> Result<NamedSockets, ModelError> {
        if source.sockets.is_empty() || (source.mat == IDENTITY && deform.is_none()) {
            return Ok(Arc::clone(&source.sockets));
        }
        let count = source.sockets.len();
        self.ledger.charge_work(count)?;
        self.ledger
            .charge_buffer(count, size_of::<Socket>() * 3 + size_of::<String>())?;
        let mut sockets = Vec::with_capacity(count);
        for socket in source.sockets.values() {
            self.control.check()?;
            self.ledger.charge_buffer(socket.name.len(), 3)?;
            sockets.push(socket.transform(&source.mat)?);
        }
        if let Some(deform) = deform {
            let bounds = mesh.aabb().ok_or_else(|| {
                ModelError::new(ModelErrorKind::InvalidRecipe, "empty deform source")
            })?;
            sockets =
                ops::deform::deform_sockets_with_control(&sockets, bounds, deform, self.control)?;
        }
        let sockets = sockets.into_iter().map(|s| (s.name.clone(), s)).collect();
        Ok(Arc::new(sockets))
    }

    pub(super) fn face_selection(
        &mut self,
        name: &str,
        selector: &FaceSelector,
        assertion: SelectorAssertion,
    ) -> Result<(Evaluated, Vec<FaceId>), ModelError> {
        let source = self.eval(name)?;
        let bake = !matches!(source.shape, Shape::Polygon(..))
            || (source.mat != IDENTITY && selector_needs_placed_geometry(selector));
        let value = if bake {
            let (mesh, sockets) = self.modifier_geometry(&source, None)?;
            Evaluated {
                sockets,
                packed_uv: source.packed_uv,
                reconcile_mating: source.reconcile_mating,
                ..polygon_arc(mesh)
            }
        } else {
            source.as_ref().clone()
        };
        let Shape::Polygon(mesh, _) = &value.shape else {
            unreachable!()
        };
        let faces =
            selector.select_with_origin(mesh, Some(name), &mut self.ledger, self.control)?;
        assertion
            .check(faces.len())
            .map_err(|error| self.face_mismatch(error, Some(selector), mesh, name))?;
        if bake && faces.is_empty() && matches!(source.shape, Shape::Polygon(..)) {
            return Ok((source.as_ref().clone(), faces));
        }
        Ok((value, faces))
    }

    pub(super) fn face_mismatch(
        &mut self,
        error: ModelError,
        selector: Option<&FaceSelector>,
        mesh: &PolyMesh,
        source: &str,
    ) -> ModelError {
        explain_face_mismatch(
            error,
            selector,
            mesh,
            source,
            &mut self.ledger,
            self.control,
        )
    }

    pub(super) fn edit_polygon<'a>(
        &mut self,
        value: &'a mut Evaluated,
    ) -> Result<&'a mut PolyMesh, ModelError> {
        let Shape::Polygon(mesh, counts) = &mut value.shape else {
            unreachable!()
        };
        if Arc::get_mut(mesh).is_none() {
            bill_mesh_copy(&mut self.ledger, mesh, *counts, self.control)?;
        }
        Ok(Arc::make_mut(mesh))
    }
}

fn selector_needs_placed_geometry(selector: &FaceSelector) -> bool {
    match selector {
        FaceSelector::All
        | FaceSelector::FromPart(_)
        | FaceSelector::Tag(_)
        | FaceSelector::Material(_) => false,
        FaceSelector::And(selectors) | FaceSelector::Or(selectors) => {
            selectors.iter().any(selector_needs_placed_geometry)
        }
        FaceSelector::Not(selector) => selector_needs_placed_geometry(selector),
        FaceSelector::Top
        | FaceSelector::Bottom
        | FaceSelector::Sides
        | FaceSelector::Facing { .. }
        | FaceSelector::InBox { .. }
        | FaceSelector::AreaGt(_) => true,
    }
}

fn bill_mesh_copy(
    ledger: &mut ModelLedger,
    mesh: &PolyMesh,
    (vertices, triangles): (usize, usize),
    control: crate::csg::CsgControl<'_>,
) -> Result<(), ModelError> {
    ledger.charge_geometry(vertices, triangles)?;
    ledger.charge_buffer(vertices, 40)?;
    ledger.charge_buffer(triangles, 192)?;
    ops::charge_tags(mesh, ledger, control)?;
    for face in &mesh.faces {
        control.check()?;
        ledger.charge_buffer(face.meta.tags.len(), 4)?;
    }
    for edges in [
        mesh.hard_edges(),
        mesh.boolean_seam_edges(),
        mesh.construction_edges(),
        mesh.triangulation_diagonals(),
    ] {
        ledger.charge_buffer(edges.len(), 64)?;
    }
    Ok(())
}

fn needs_polygon() -> ModelError {
    ModelError::new(
        ModelErrorKind::InvalidRecipe,
        "modifier requires a closed polygon solid or a recoverable Boolean solid",
    )
}
