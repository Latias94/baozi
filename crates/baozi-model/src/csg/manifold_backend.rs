use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;
use std::mem::size_of;
use std::sync::Arc;

use manifold_rust::cancel::CancelToken;
use manifold_rust::linalg::{Mat3x4, Vec3};
use manifold_rust::manifold::Manifold;
use manifold_rust::types::{BooleanEngine, Error, MeshGLP, OpType};

use crate::NormalWeighting;
use crate::budget::{ModelBudget, ModelLedger, overflow, product};
use crate::error::{ModelError, ModelErrorKind};
use crate::material::{MaterialSlotId, TagId};
use crate::math::{IDENTITY, Mat4D, Vec3D, det3, invert_affine, is_finite, mul, transform_point};
use crate::mesh::{FaceId, PolyMesh};
use crate::socket::Aabb64;

use super::{
    BooleanOp, CsgControl, CsgEngineKind, InstanceRunRecord, ProvenanceTable, SourceLeaf,
    SourceTriangle, Surface, import, provenance, surface, to_poly,
};
use surface::{NormalRuns, SourceNormals};

/// Closed solid in the double-precision Manifold backend.
#[derive(Clone)]
pub struct ManifoldSolid {
    manifold: Arc<Manifold>,
    provenance: ProvenanceTable,
    corner_normals: NormalRuns,
    bounds: Option<Aabb64>,
}

impl fmt::Debug for ManifoldSolid {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ManifoldSolid")
            .field("geometry_counts", &self.geometry_counts())
            .field("bounds", &self.bounds)
            .finish_non_exhaustive()
    }
}

impl ManifoldSolid {
    /// Imports a validated leaf and applies its placement without changing source coordinates.
    pub fn from_mesh(
        mesh: &PolyMesh,
        local_to_world: &Mat4D,
        material_override: Option<MaterialSlotId>,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        Self::from_mesh_with_shading(
            mesh,
            local_to_world,
            material_override,
            crate::CompileOptions::default().normal_shading(),
            ledger,
            control,
        )
    }

    pub(crate) fn from_mesh_with_shading(
        mesh: &PolyMesh,
        local_to_world: &Mat4D,
        material_override: Option<MaterialSlotId>,
        shading: (f64, NormalWeighting),
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        control.check()?;
        let world_to_local = invert_affine(local_to_world)?;
        let (triangle_count, name_ids) = mesh.faces.iter().try_fold(
            (0usize, 0usize),
            |(triangles, ids), face| -> Result<_, ModelError> {
                control.check()?;
                let count = face.corners.len().saturating_sub(2);
                let names = face
                    .meta
                    .tags
                    .len()
                    .checked_add(face.meta.origins.len())
                    .ok_or_else(overflow)?;
                Ok((
                    triangles.checked_add(count).ok_or_else(overflow)?,
                    ids.checked_add(product(count, names)?)
                        .ok_or_else(overflow)?,
                ))
            },
        )?;
        let vertex_count = mesh.positions.len();
        let index_count = product(triangle_count, 3)?;
        let run_end = backend_index(index_count)?;
        backend_index(vertex_count)?;
        ledger.charge_geometry(vertex_count, triangle_count)?;
        charge_backend_buffers(ledger, vertex_count, triangle_count)?;
        ledger.charge_buffer(triangle_count, size_of::<SourceTriangle>())?;
        ledger.charge_buffer(name_ids, size_of::<TagId>())?;
        charge_run_records(ledger, 1)?;
        ledger.charge_buffer(1, size_of::<SourceLeaf>())?;
        provenance::charge_interner(ledger, &mesh.tags, control)?;
        provenance::charge_interner(ledger, &mesh.origins, control)?;
        mesh.validate_surface_mesh_with_control(ledger, control)?;
        let logical_faces = mesh.logical_face_ids(ledger, control)?;
        let fallback = if mesh.has_partial_corner_normals(ledger, control)? {
            Some(crate::lower::polygon_shading(
                mesh, shading, ledger, control,
            )?)
        } else {
            None
        };
        control.check()?;

        let mut input = MeshGLP::<f64, u32> {
            num_prop: 3,
            vert_properties: Vec::with_capacity(product(vertex_count, 3)?),
            tri_verts: Vec::with_capacity(index_count),
            face_id: Vec::with_capacity(triangle_count),
            ..Default::default()
        };
        input
            .vert_properties
            .extend(mesh.positions.iter().flatten().copied());
        let mut triangles = Vec::with_capacity(triangle_count);
        let mut normals = BTreeMap::new();
        for (index, face) in mesh.faces.iter().enumerate() {
            control.check()?;
            let face_id = FaceId(backend_index(index)?);
            let logical_face_id = logical_faces[index];
            for local in mesh.triangulate_face_with_control(face_id, control)? {
                control.check()?;
                let corners = local.map(|i| face.corners[i]);
                input
                    .tri_verts
                    .extend(corners.map(|corner| corner.vertex.0));
                let triangle_id = backend_index(triangles.len())?;
                input.face_id.push(triangle_id);
                if mesh.has_corner_normals() {
                    let overrides = local.map(|i| mesh.corner_normal(face_id, i));
                    if overrides.iter().any(Option::is_some) {
                        ledger.charge_buffer(1, size_of::<SourceNormals>() + 48)?;
                        ledger.charge_work(provenance::search_cost(normals.len()))?;
                        normals.insert(
                            triangle_id,
                            SourceNormals {
                                authored: overrides.map(|n| n.is_some()),
                                shading: fallback.as_ref().map_or_else(
                                    || overrides.map(|n| n.expect("fully authored triangle")),
                                    |triangles| triangles[triangle_id as usize].normals,
                                ),
                            },
                        );
                    }
                }
                triangles.push(SourceTriangle {
                    local_positions: corners.map(|corner| mesh.positions[corner.vertex.0 as usize]),
                    local_uvs: corners.map(|corner| corner.uv0),
                    face_id,
                    logical_face_id,
                    meta: face.meta.clone(),
                    edge_marks: std::array::from_fn(|side| {
                        mesh.edge_marks([corners[side].vertex, corners[(side + 1) % 3].vertex])
                    }),
                });
            }
        }
        if input.tri_verts.len() != index_count {
            return Err(ModelError::new(
                ModelErrorKind::NonManifoldInput,
                "leaf triangulation did not cover its polygon corners",
            ));
        }
        control.check()?;
        let original_id = reserve_original_id()?;
        input.run_index = vec![0, run_end];
        input.run_original_id = vec![original_id];
        let manifold = Manifold::from_mesh_glp(&input);
        control.check()?;
        check_status(&manifold, Some("leaf import"))?;
        if manifold.is_empty() {
            return Err(ModelError::new(
                ModelErrorKind::NonManifoldInput,
                "validated leaf became empty during backend import",
            ));
        }
        import::validate_protected_geometry(
            mesh,
            &input,
            &triangles,
            &manifold,
            material_override,
            ledger,
            control,
        )?;
        let manifold = if *local_to_world == IDENTITY {
            manifold
        } else {
            manifold.transform(&kernel_matrix(local_to_world))
        };
        control.check()?;
        let record = InstanceRunRecord {
            leaf: Arc::new(SourceLeaf {
                triangles,
                tags: mesh.tags.clone(),
                origins: mesh.origins.clone(),
            }),
            local_to_world: *local_to_world,
            world_to_local,
            det_sign: det3(local_to_world).signum(),
            material_override,
            origin_names: Arc::default(),
        };
        let corner_normals = if normals.is_empty() {
            BTreeMap::new()
        } else {
            ledger.charge_memory(128)?;
            BTreeMap::from([(original_id, Arc::new(normals))])
        };
        Self::from_backend(
            manifold,
            ProvenanceTable {
                runs: BTreeMap::from([(original_id, record)]),
            },
            corner_normals,
        )
    }

    /// Applies an affine placement to the solid and composes every source run transform.
    pub fn transform(&self, mat: &Mat4D) -> Result<Self, ModelError> {
        invert_affine(mat)?;
        let mut provenance = self.provenance.clone();
        for record in provenance.runs.values_mut() {
            record.local_to_world = mul(mat, &record.local_to_world);
            record.world_to_local = invert_affine(&record.local_to_world)?;
            record.det_sign = det3(&record.local_to_world).signum();
        }
        if *mat == IDENTITY {
            return Ok(Self {
                manifold: self.manifold.clone(),
                provenance,
                corner_normals: self.corner_normals.clone(),
                bounds: self.bounds,
            });
        }
        Self::from_backend(
            self.manifold.transform(&kernel_matrix(mat)),
            provenance,
            self.corner_normals.clone(),
        )
    }

    /// Evaluates a Boolean operation, preserving both operands' leaf provenance.
    pub fn boolean(
        &self,
        right: &Self,
        op: BooleanOp,
        engine: CsgEngineKind,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        control.check()?;
        ledger.charge_csg_ops(1)?;
        let (left_vertices, left_triangles) = self.geometry_counts();
        let (right_vertices, right_triangles) = right.geometry_counts();
        charge_backend_buffers(
            ledger,
            left_vertices
                .checked_add(right_vertices)
                .ok_or_else(overflow)?,
            left_triangles
                .checked_add(right_triangles)
                .ok_or_else(overflow)?,
        )?;
        charge_run_records(
            ledger,
            self.provenance
                .runs
                .len()
                .checked_add(right.provenance.runs.len())
                .ok_or_else(overflow)?,
        )?;
        let (right_manifold, provenance, corner_normals) =
            self.distinct_operands(right, engine, ledger, control)?;
        let manifold = boolean_with_control(
            &self.manifold,
            &right_manifold,
            op.into(),
            engine.into(),
            control,
        )?;
        check_status(&manifold, None)?;
        ledger.charge_geometry(manifold.num_vert(), manifold.num_tri())?;
        charge_backend_buffers(ledger, manifold.num_vert(), manifold.num_tri())?;
        Self::from_backend(manifold, provenance, corner_normals)
    }

    /// Returns the world-space bounds, or `None` for a valid empty result.
    pub fn bounds(&self) -> Option<Aabb64> {
        self.bounds
    }

    /// Computes the bounds of the solid's vertices after an additional placement.
    pub(crate) fn transformed_bounds(
        &self,
        mat: &Mat4D,
        control: CsgControl<'_>,
    ) -> Result<Option<Aabb64>, ModelError> {
        control.check()?;
        let mut bounds = None;
        let mesh = self.manifold.as_impl();
        for (index, corner) in mesh.halfedge.iter().enumerate() {
            if index.is_multiple_of(1024) {
                control.check()?;
            }
            if corner.start_vert < 0 {
                continue;
            }
            let vertex = mesh.vert_pos[corner.start_vert as usize];
            let point = transform_point(mat, [vertex.x, vertex.y, vertex.z]);
            if !is_finite(point) {
                return Err(ModelError::new(
                    ModelErrorKind::CsgError,
                    "solid bounds are not finite",
                ));
            }
            bounds
                .get_or_insert_with(|| Aabb64::from_point(point))
                .expand(point);
        }
        control.check()?;
        Ok(bounds)
    }

    /// Returns whether this is a valid empty solid.
    pub fn is_empty(&self) -> bool {
        self.manifold.is_empty()
    }

    /// Returns the backend's geometric vertex and triangle counts.
    pub fn geometry_counts(&self) -> (usize, usize) {
        (self.manifold.num_vert(), self.manifold.num_tri())
    }

    /// Returns the original runs and their source records.
    pub fn provenance(&self) -> &ProvenanceTable {
        &self.provenance
    }

    pub(crate) fn has_corner_normals(&self) -> bool {
        !self.corner_normals.is_empty()
    }

    /// Applies a material to all runs, without mutating their shared source leaves.
    pub fn apply_material_override(&mut self, material: MaterialSlotId) {
        for record in self.provenance.runs.values_mut() {
            record.material_override = Some(material);
        }
    }

    pub(crate) fn stamp_origin(
        &mut self,
        name: &str,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<(), ModelError> {
        provenance::stamp(&mut self.provenance, name, ledger, control)
    }

    /// Recovers a closed polygon mesh after applying `external_mat` to the solid.
    /// Preserves source attributes and edge categories and rejects an empty solid.
    pub fn to_poly_mesh(
        &self,
        external_mat: &Mat4D,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<PolyMesh, ModelError> {
        control.check()?;
        if self.is_empty() {
            return Err(ModelError::new(
                ModelErrorKind::NonManifoldInput,
                "cannot recover polygons from an empty solid",
            ));
        }
        let mesh = self.export_mesh(ledger)?;
        let raw = surface::raw(
            &mesh,
            &self.provenance,
            &self.corner_normals,
            external_mat,
            ledger,
            control,
        )?;
        to_poly::recover(raw, ledger, control)
    }

    pub(crate) fn visit_raw_triangles(
        &self,
        mat: &Mat4D,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
        visit: impl FnMut([Vec3D; 3]),
    ) -> Result<(), ModelError> {
        control.check()?;
        if self.is_empty() {
            invert_affine(mat)?;
            return Ok(());
        }
        surface::visit_triangles(&self.export_mesh(ledger)?, mat, ledger, control, visit)
    }

    /// Reconstructs the world-space surface using triangle-area-weighted normals.
    pub fn reconstruct_surface(&self, smooth_angle_deg: f64) -> Result<Surface, ModelError> {
        self.reconstruct_surface_with_weighting(smooth_angle_deg, NormalWeighting::TriangleArea)
    }

    /// Reconstructs the world-space surface with a crease threshold in degrees
    /// and the selected weighting for smooth corner normals.
    pub fn reconstruct_surface_with_weighting(
        &self,
        smooth_angle_deg: f64,
        weighting: NormalWeighting,
    ) -> Result<Surface, ModelError> {
        // The standalone API has no caller-supplied resource limit.
        let mut ledger = ModelLedger::new(&ModelBudget {
            max_triangles: usize::MAX,
            max_memory_bytes: usize::MAX,
            ..ModelBudget::default()
        });
        self.reconstruct_surface_with_control(
            smooth_angle_deg,
            weighting,
            &mut ledger,
            CsgControl::default(),
        )
    }

    pub(crate) fn reconstruct_surface_with_control(
        &self,
        smooth_angle_deg: f64,
        weighting: NormalWeighting,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Surface, ModelError> {
        control.check()?;
        if !(0.0..=180.0).contains(&smooth_angle_deg) {
            return Err(ModelError::new(
                ModelErrorKind::InvalidRecipe,
                "smooth angle must be between 0 and 180 degrees",
            ));
        }
        if self.is_empty() {
            return Ok(Surface::default());
        }
        let mesh = self.export_mesh(ledger)?;
        let raw = surface::raw(
            &mesh,
            &self.provenance,
            &self.corner_normals,
            &IDENTITY,
            ledger,
            control,
        )?;
        surface::reconstruct(raw, smooth_angle_deg, weighting, ledger, control)
    }

    fn export_mesh(&self, ledger: &mut ModelLedger) -> Result<MeshGLP<f64, u32>, ModelError> {
        let (vertices, triangles) = self.geometry_counts();
        charge_backend_buffers(ledger, vertices, triangles)?;
        ledger.charge_work(vertices.checked_add(triangles).ok_or_else(overflow)?)?;
        Ok(self.manifold.get_mesh_glp::<f64, u32>(-1))
    }

    fn from_backend(
        manifold: Manifold,
        provenance: ProvenanceTable,
        corner_normals: NormalRuns,
    ) -> Result<Self, ModelError> {
        check_status(&manifold, None)?;
        backend_index(manifold.num_vert())?;
        backend_index(product(3, manifold.num_tri())?)?;
        let bounds = (!manifold.is_empty()).then(|| {
            let bounds = manifold.bounding_box();
            Aabb64 {
                min: components(bounds.min),
                max: components(bounds.max),
            }
        });
        if bounds.is_some_and(|bounds| !is_finite(bounds.min) || !is_finite(bounds.max)) {
            return Err(ModelError::new(
                ModelErrorKind::CsgError,
                "solid bounds are not finite",
            ));
        }
        Ok(Self {
            manifold: Arc::new(manifold),
            provenance,
            corner_normals,
            bounds,
        })
    }

    fn distinct_operands<'a>(
        &self,
        right: &'a Self,
        engine: CsgEngineKind,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<(Cow<'a, Manifold>, ProvenanceTable, NormalRuns), ModelError> {
        let mut aliases = BTreeMap::new();
        for &id in right.provenance.runs.keys() {
            if self.provenance.runs.contains_key(&id) {
                aliases.insert(id, reserve_original_id()?);
            }
        }
        let mut corner_normals = self.corner_normals.clone();
        for (&id, normals) in &right.corner_normals {
            control.check()?;
            corner_normals.insert(aliases.get(&id).copied().unwrap_or(id), Arc::clone(normals));
        }
        let compact = engine != CsgEngineKind::Exact;
        if aliases.is_empty() && !compact {
            return Ok((
                Cow::Borrowed(&right.manifold),
                self.provenance.merge(&right.provenance)?,
                corner_normals,
            ));
        }
        let mut implementation = right.manifold.as_impl().clone();
        if compact {
            provenance::compact_mesh_ids(&mut implementation.mesh_relation, ledger, control)?;
        }
        let alias = |id: i32| aliases.get(&(id as u32)).map_or(id, |&new| new as i32);
        for relation in implementation.mesh_relation.mesh_id_transform.values_mut() {
            relation.original_id = alias(relation.original_id);
        }
        for reference in &mut implementation.mesh_relation.tri_ref {
            reference.original_id = alias(reference.original_id);
        }
        let right_provenance = ProvenanceTable {
            runs: right
                .provenance
                .runs
                .iter()
                .map(|(&id, record)| (aliases.get(&id).copied().unwrap_or(id), record.clone()))
                .collect(),
        };
        Ok((
            Cow::Owned(Manifold::from_impl(implementation)),
            self.provenance.merge(&right_provenance)?,
            corner_normals,
        ))
    }
}

impl From<BooleanOp> for OpType {
    fn from(value: BooleanOp) -> Self {
        match value {
            BooleanOp::Union => Self::Add,
            BooleanOp::Difference => Self::Subtract,
            BooleanOp::Intersection => Self::Intersect,
        }
    }
}

impl From<CsgEngineKind> for BooleanEngine {
    fn from(value: CsgEngineKind) -> Self {
        match value {
            CsgEngineKind::Auto => Self::Auto,
            CsgEngineKind::Exact => Self::Exact,
            CsgEngineKind::Robust => Self::Robust,
        }
    }
}

fn check_status(manifold: &Manifold, import: Option<&str>) -> Result<(), ModelError> {
    let kind = match manifold.status() {
        Error::NoError => return Ok(()),
        Error::Cancelled => ModelErrorKind::Cancelled,
        Error::ResultTooLarge => ModelErrorKind::BudgetExceeded,
        Error::NotManifold | Error::NotClosed => ModelErrorKind::NonManifoldInput,
        _ if import.is_some() => ModelErrorKind::NonManifoldInput,
        _ => ModelErrorKind::CsgError,
    };
    Err(ModelError::new(
        kind,
        format!(
            "{}: {}",
            import.unwrap_or("Manifold backend"),
            manifold.status()
        ),
    ))
}

fn backend_index(index: usize) -> Result<u32, ModelError> {
    i32::try_from(index)
        .map(|index| index as u32)
        .map_err(|_| overflow())
}

fn reserve_original_id() -> Result<u32, ModelError> {
    backend_index(Manifold::reserve_ids(1) as usize)
}

fn charge_run_records(ledger: &mut ModelLedger, count: usize) -> Result<(), ModelError> {
    ledger.charge_buffer(count, size_of::<InstanceRunRecord>() + 128)
}

fn charge_backend_buffers(
    ledger: &mut ModelLedger,
    vertices: usize,
    triangles: usize,
) -> Result<(), ModelError> {
    ledger.charge_buffer(vertices, 3 * size_of::<[f64; 3]>())?;
    ledger.charge_buffer(triangles, 192)
}

fn components(value: Vec3) -> [f64; 3] {
    [value.x, value.y, value.z]
}

fn kernel_matrix(mat: &Mat4D) -> Mat3x4 {
    let [x, y, z, offset] =
        std::array::from_fn(|column| Vec3::new(mat[0][column], mat[1][column], mat[2][column]));
    Mat3x4::from_cols(x, y, z, offset)
}

fn boolean_with_control(
    left: &Manifold,
    right: &Manifold,
    op: OpType,
    engine: BooleanEngine,
    control: CsgControl<'_>,
) -> Result<Manifold, ModelError> {
    control.check()?;
    let result = if control.cancel.is_none() && control.deadline.is_none() {
        left.boolean_with_engine_and_token(right, op, engine, None)
    } else {
        let token = CancelToken::new();
        with_bridge(control, &token, || {
            left.boolean_with_engine_and_token(right, op, engine, Some(&token))
        })?
    };
    control.check()?;
    Ok(result)
}

#[cfg(not(target_family = "wasm"))]
fn with_bridge<T>(
    control: CsgControl<'_>,
    token: &CancelToken,
    run: impl FnOnce() -> T,
) -> Result<T, ModelError> {
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::time::{Duration, Instant};

    std::thread::scope(|scope| {
        let (done, receiver) = mpsc::channel::<()>();
        std::thread::Builder::new()
            .spawn_scoped(scope, move || {
                let interval = Duration::from_millis(1);
                loop {
                    if control.check().is_err() {
                        token.cancel();
                        break;
                    }
                    let wait = control.deadline.map_or(interval, |deadline| {
                        interval.min(deadline.saturating_duration_since(Instant::now()))
                    });
                    if receiver.recv_timeout(wait) != Err(RecvTimeoutError::Timeout) {
                        break;
                    }
                }
            })
            .map_err(|error| {
                ModelError::new(
                    ModelErrorKind::CsgError,
                    format!("cannot start cancellation bridge: {error}"),
                )
            })?;
        let result = run();
        drop(done);
        Ok(result)
    })
}

#[cfg(target_family = "wasm")]
fn with_bridge<T>(
    control: CsgControl<'_>,
    token: &CancelToken,
    run: impl FnOnce() -> T,
) -> Result<T, ModelError> {
    if control.check().is_err() {
        token.cancel();
    }
    Ok(run())
}
