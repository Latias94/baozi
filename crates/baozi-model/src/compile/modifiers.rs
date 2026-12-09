use std::collections::BTreeMap;
use std::sync::Arc;

use super::evaluate::{polygon, polygon_arc};
use super::{Evaluated, Evaluator, Placement, Shape};
use crate::budget::{ModelLedger, overflow};
use crate::error::{DiagnosticSeverity, ModelDiagnostic, ModelError, ModelErrorKind};
use crate::material::{MaterialSlotId, OriginSet, TagId};
use crate::math::{IDENTITY, Mat4D, mul};
use crate::mesh::{FaceId, PolyMesh};
use crate::ops::{self, DeformKind};
use crate::recipe::NodeDef;
use crate::selector::{
    FaceSelector, SelectorAssertion, explain_edge_mismatch, explain_face_mismatch,
};
use crate::socket::Socket;

mod shading;

type NamedSockets = Arc<BTreeMap<String, Socket>>;

#[derive(Clone, Copy)]
enum FaceEdit<'a> {
    Paint(MaterialSlotId),
    Tag(&'a str),
    Origin(&'a str),
}

struct GroupFaceEdit<'a> {
    source: &'a str,
    selector: &'a FaceSelector,
    action: FaceEdit<'a>,
    assertion: SelectorAssertion,
    count: usize,
    example: Option<(usize, Arc<PolyMesh>)>,
}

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
            NodeDef::LatticeDeform {
                source,
                dims,
                offsets,
                mirror_x,
            } => self.eval_lattice(source, *dims, offsets, *mirror_x),
            NodeDef::TransferNormals {
                source,
                mode,
                blend,
                face_selector,
            } => self.eval_normal_transfer(source, mode, *blend, face_selector.as_ref()),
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
                    (*smooth_normals, self.options.normal_shading()),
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
                self.edit_faces(source, selector, *assertion, FaceEdit::Paint(slot))
            }
            NodeDef::TagFaces {
                source,
                selector,
                tag,
                assertion,
            } => self.edit_faces(source, selector, *assertion, FaceEdit::Tag(tag)),
            NodeDef::AsOrigin { source, origin } => {
                if origin.trim().is_empty() {
                    return Err(ModelError::new(
                        ModelErrorKind::InvalidRecipe,
                        "as_origin requires a nonempty origin name",
                    ));
                }
                self.edit_faces(
                    source,
                    &FaceSelector::All,
                    SelectorAssertion::None,
                    FaceEdit::Origin(origin),
                )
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

    pub(super) fn modifier_geometry(
        &mut self,
        source: &Evaluated,
        deform: Option<DeformKind>,
    ) -> Result<(Arc<PolyMesh>, NamedSockets), ModelError> {
        let mesh = match &source.shape {
            Shape::Polygon(mesh, counts) => self.placed_polygon(mesh, *counts, &source.mat)?,
            Shape::Solid(solid) => {
                Arc::new(solid.to_poly_mesh(&source.mat, &mut self.ledger, self.control)?)
            }
            Shape::Group(_) | Shape::External(_) => return Err(needs_polygon()),
        };
        let sockets = self.modifier_sockets(source, &mesh, deform)?;
        Ok((mesh, sockets))
    }

    fn placed_polygon(
        &mut self,
        mesh: &Arc<PolyMesh>,
        counts: (usize, usize),
        mat: &Mat4D,
    ) -> Result<Arc<PolyMesh>, ModelError> {
        let mut mesh = Arc::clone(mesh);
        if *mat != IDENTITY {
            bill_mesh_copy(&mut self.ledger, &mesh, counts, self.control)?;
            self.transform_polygon(Arc::make_mut(&mut mesh), mat)?;
        }
        Ok(mesh)
    }

    pub(super) fn transform_polygon(
        &mut self,
        mesh: &mut PolyMesh,
        mat: &Mat4D,
    ) -> Result<(), ModelError> {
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
        mesh.charge_corner_normal_copy(&mut self.ledger)?;
        mesh.transform(mat)?;
        self.control.check()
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

    fn edit_faces(
        &mut self,
        name: &str,
        selector: &FaceSelector,
        assertion: SelectorAssertion,
        action: FaceEdit<'_>,
    ) -> Result<Evaluated, ModelError> {
        let source = self.eval(name)?;
        if let Shape::Group(children) = &source.shape {
            let mut edit = GroupFaceEdit {
                source: name,
                selector,
                action,
                assertion,
                count: 0,
                example: None,
            };
            let children = self.edit_group_placements(children, &IDENTITY, 2, &mut edit)?;
            if let Err(mut error) = assertion.check(edit.count) {
                if let Some((_, mesh)) = edit.example {
                    error
                        .message
                        .push_str(" across the group. Example group member");
                    return Err(self.face_mismatch(error, Some(selector), &mesh, name));
                }
                error
                    .message
                    .push_str(" in a group with no polygon members");
                return Err(error);
            }
            let mut value = source.as_ref().clone();
            if edit.count != 0 {
                value.shape = Shape::Group(children.into());
            }
            return Ok(value);
        }
        let (mut value, faces) = self.face_selection(&source, name, selector, assertion)?;
        self.apply_face_edit(&mut value, &faces, action)?;
        Ok(value)
    }

    fn edit_group_placements(
        &mut self,
        placements: &[Placement],
        parent: &Mat4D,
        depth: usize,
        edit: &mut GroupFaceEdit<'_>,
    ) -> Result<Vec<Placement>, ModelError> {
        if placements.is_empty() {
            return Ok(Vec::new());
        }
        self.ledger.check_depth(depth)?;
        self.ledger.charge_instances(placements.len())?;
        self.ledger
            .charge_buffer(placements.len(), size_of::<Placement>())?;
        let mut result = Vec::with_capacity(placements.len());
        for placement in placements {
            self.control.check()?;
            self.ledger.charge_work(1)?;
            let mat = mul(parent, &placement.mat);
            let value = self.edit_group_member(&placement.value, &mat, depth, edit)?;
            // Authored children inherit the placement frame, independently of its source.
            let children =
                self.edit_group_placements(&placement.children, &mat, depth + 1, edit)?;
            self.ledger
                .charge_memory(placement.name.as_ref().map_or(0, String::len))?;
            self.ledger
                .charge_memory(placement.mount.as_deref().map_or(0, size_of_val))?;
            self.ledger
                .charge_memory(placement.legacy_mate.as_deref().map_or(0, size_of_val))?;
            result.push(Placement {
                value,
                children,
                mat: placement.mat,
                authored: placement.authored,
                name: placement.name.clone(),
                material: placement.material,
                baked_placement_material: placement.baked_placement_material,
                mount: placement.mount.clone(),
                legacy_mate: placement.legacy_mate.clone(),
                skin: placement.skin.clone(),
                morph_weights: placement.morph_weights.clone(),
                link: placement.link.clone(),
                bounds: placement.bounds,
                pivot: placement.pivot,
            });
        }
        Ok(result)
    }

    fn edit_group_member(
        &mut self,
        source: &Arc<Evaluated>,
        parent: &Mat4D,
        depth: usize,
        edit: &mut GroupFaceEdit<'_>,
    ) -> Result<Arc<Evaluated>, ModelError> {
        let mat = mul(parent, &source.mat);
        let mut value = source.as_ref().clone();
        match &source.shape {
            Shape::Group(children) => {
                let before = edit.count;
                let children = self.edit_group_placements(children, &mat, depth + 1, edit)?;
                if edit.count == before {
                    return Ok(Arc::clone(source));
                }
                value.shape = Shape::Group(children.into());
            }
            Shape::External(external) => {
                return Err(ModelError::new(
                    ModelErrorKind::InvalidRecipe,
                    format!(
                        "cannot paint or tag faces of external group member {:?}. Import a closed mesh with external_solid(...)",
                        external.logical_ref
                    ),
                ));
            }
            Shape::Solid(_) | Shape::Polygon(..) => {
                if let Shape::Solid(solid) = &source.shape {
                    value.shape =
                        polygon(solid.to_poly_mesh(&IDENTITY, &mut self.ledger, self.control)?)
                            .shape;
                }
                let Shape::Polygon(mesh, counts) = &value.shape else {
                    unreachable!()
                };
                let query = if selector_needs_placed_geometry(edit.selector) {
                    self.placed_polygon(mesh, *counts, &mat)?
                } else {
                    Arc::clone(mesh)
                };
                let faces = edit.selector.select_with_origin(
                    &query,
                    Some(edit.source),
                    &mut self.ledger,
                    self.control,
                )?;
                edit.count = edit.count.checked_add(faces.len()).ok_or_else(overflow)?;
                if edit.assertion != SelectorAssertion::None
                    && edit
                        .example
                        .as_ref()
                        .is_none_or(|(count, _)| faces.len() < *count)
                {
                    edit.example = Some((faces.len(), query));
                } else {
                    drop(query);
                }
                if faces.is_empty() {
                    return Ok(Arc::clone(source));
                }
                // Transforming a polygon preserves the face arena order, including reflections.
                self.apply_face_edit(&mut value, &faces, edit.action)?;
                let bytes = faces.capacity() * size_of::<FaceId>();
                drop(faces);
                self.ledger.release_memory(bytes);
            }
        }
        self.ledger.charge_memory(size_of::<Evaluated>())?;
        Ok(Arc::new(value))
    }

    fn apply_face_edit(
        &mut self,
        value: &mut Evaluated,
        faces: &[FaceId],
        edit: FaceEdit<'_>,
    ) -> Result<(), ModelError> {
        if faces.is_empty() {
            return Ok(());
        }
        match edit {
            FaceEdit::Paint(slot) => {
                let mesh = self.edit_polygon(value)?;
                for id in faces {
                    self.control.check()?;
                    mesh.faces[id.0 as usize].meta.material = slot;
                }
            }
            FaceEdit::Tag(tag) => {
                let Shape::Polygon(mesh, _) = &value.shape else {
                    unreachable!()
                };
                if mesh.tags.get(tag).is_none() {
                    self.ledger.charge_memory(128)?;
                    self.ledger.charge_buffer(tag.len(), 2)?;
                }
                for id in faces {
                    self.control.check()?;
                    let count = mesh.faces[id.0 as usize].meta.tags.len();
                    self.ledger
                        .charge_buffer(count.max(2), 2 * size_of::<TagId>())?;
                    self.ledger.charge_work(count)?;
                }
                let mesh = self.edit_polygon(value)?;
                let tag = mesh.tags.intern(tag);
                for id in faces {
                    self.control.check()?;
                    let tags = &mut mesh.faces[id.0 as usize].meta.tags;
                    if !tags.contains(&tag) {
                        tags.push(tag);
                    }
                }
            }
            FaceEdit::Origin(name) => {
                self.ledger.charge_memory(128)?;
                self.ledger.charge_buffer(name.len(), 2)?;
                self.ledger.charge_buffer(faces.len(), size_of::<TagId>())?;
                let mesh = self.edit_polygon(value)?;
                mesh.origins = Default::default();
                let origin = mesh.origins.intern(name);
                for id in faces {
                    self.control.check()?;
                    mesh.faces[id.0 as usize].meta.origins = OriginSet::Assigned(vec![origin]);
                }
            }
        }
        Ok(())
    }

    fn face_selection(
        &mut self,
        source: &Evaluated,
        name: &str,
        selector: &FaceSelector,
        assertion: SelectorAssertion,
    ) -> Result<(Evaluated, Vec<FaceId>), ModelError> {
        let bake = !matches!(source.shape, Shape::Polygon(..))
            || (source.mat != IDENTITY && selector_needs_placed_geometry(selector));
        let value = if bake {
            let (mesh, sockets) = self.modifier_geometry(source, None)?;
            Evaluated {
                sockets,
                packed_uv: source.packed_uv,
                reconcile_mating: source.reconcile_mating,
                decal_cards: source.rebase_decal_cards(&mut self.ledger, self.control)?,
                ..polygon_arc(mesh)
            }
        } else {
            source.clone()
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
            return Ok((source.clone(), faces));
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
        | FaceSelector::Unpainted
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
    mesh.charge_corner_normal_copy(ledger)?;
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
