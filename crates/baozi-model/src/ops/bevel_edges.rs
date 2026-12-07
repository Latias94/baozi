//! Topology-preserving chamfers and circular fillets on closed polygon meshes.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use baozi_core::CancellationToken;

use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::material::{TagId, TagInterner};
use crate::math::Vec3D;
use crate::mesh::EdgeMarks as Marks;
use crate::mesh::{EdgeId, FaceId, ManifoldSummary, PolyMesh, VertId};
use crate::selector::{EdgeSelector, SelectorAssertion};

use super::{charge_mesh, invalid};

mod boundary_splits;
mod chamfer_uv;
mod coalesce;
mod convex_k1;
mod corner;
mod geometry;
mod grid;
mod pinches;
mod polygon;
mod rebuild;
mod seams;
mod swept;
mod uv;

const MAP_ENTRY_BYTES: usize = 256;

/// Chamfers or rounds selected edges of a closed, embedded polygon mesh.
/// `width` is the perpendicular setback on each incident face, in mesh units.
/// One segment makes a flat chamfer; two through 64 sample a circular fillet.
/// Both incident faces must be planar and the offset must preserve topology.
pub fn make_bevel_edges(
    source: &PolyMesh,
    selector: &EdgeSelector,
    width: f64,
    segments: u32,
    assertion: &SelectorAssertion,
    ledger: &mut ModelLedger,
    cancel: Option<&CancellationToken>,
) -> Result<PolyMesh, ModelError> {
    make_bevel_edges_with_control(
        source,
        selector,
        width,
        segments,
        assertion,
        ledger,
        CsgControl {
            cancel,
            deadline: None,
        },
    )
}

pub(crate) fn make_bevel_edges_with_control(
    source: &PolyMesh,
    selector: &EdgeSelector,
    width: f64,
    segments: u32,
    assertion: &SelectorAssertion,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<PolyMesh, ModelError> {
    if let Some(mesh) = bevel_replacement_with_control(
        source, selector, width, segments, assertion, None, ledger, control,
    )? {
        return Ok(mesh);
    }
    charge_mesh(
        ledger,
        source.positions.len(),
        source.faces.len(),
        source.half_edges().len(),
    )?;
    charge_tag_interner(&source.tags, ledger, control)?;
    charge_tag_interner(&source.origins, ledger, control)?;
    for face in &source.faces {
        control.check()?;
        ledger.charge_buffer(
            face.meta.tags.len() + face.meta.origins.len(),
            size_of::<TagId>(),
        )?;
    }
    ledger.charge_buffer(source.construction_edge_count(), MAP_ENTRY_BYTES)?;
    ledger.charge_buffer(source.hard_edges().len(), MAP_ENTRY_BYTES)?;
    ledger.charge_buffer(source.boolean_seam_edges().len(), MAP_ENTRY_BYTES)?;
    ledger.charge_buffer(source.triangulation_diagonals().len(), MAP_ENTRY_BYTES)?;
    for (index, face) in source.faces.iter().enumerate() {
        control.check()?;
        if source.has_tessellation(FaceId(index as u32)) {
            ledger.charge_buffer(face.corners.len() - 2, size_of::<[u32; 3]>())?;
        }
    }
    control.check()?;
    let mesh = source.clone();
    control.check()?;
    Ok(mesh)
}

/// Returns a replacement only if there are edges to bevel.
#[allow(clippy::too_many_arguments)]
pub(crate) fn bevel_replacement_with_control(
    source: &PolyMesh,
    selector: &EdgeSelector,
    width: f64,
    segments: u32,
    assertion: &SelectorAssertion,
    implicit_origin: Option<&str>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Option<PolyMesh>, ModelError> {
    control.check()?;
    if !width.is_finite() || width <= 0.0 {
        return Err(invalid("bevel width must be finite and positive"));
    }
    ledger.check_segments(segments)?;
    if !(1..=64).contains(&segments) {
        return Err(invalid("bevel segments must be in 1..=64"));
    }
    let (original, components) = source
        .validate_surface_mesh_with_scratch(ledger, control, 0)
        .map_err(bevel_error)?;
    let selected = selector.select_with_origin(source, implicit_origin, ledger, control)?;
    assertion.check(selected.len())?;
    if selected.is_empty() {
        control.check()?;
        return Ok(None);
    }
    let mut work = Work { ledger, control };
    let mut marked = work.vec(source.edges().len())?;
    marked.resize(source.edges().len(), false);
    for &edge in &selected {
        work.step(1)?;
        marked[edge.0 as usize] = true;
    }
    let supports = coalesce::build(source, &marked, &mut work).map_err(bevel_error)?;
    let geometry = geometry::Geometry::new(
        source,
        supports,
        &selected,
        width,
        segments as usize,
        &mut work,
    )
    .map_err(bevel_error)?;
    let before_output = work.ledger.usage();
    let strip_triangles = product(product(selected.len(), segments as usize)?, 2)?;
    work.ledger.charge_geometry(0, strip_triangles)?;
    let mut arena = Arena::new(source, &mut work)?;
    let layout = geometry
        .resolve_vertices(&mut arena, &mut work)
        .map_err(bevel_error)?;
    let billed = work.ledger.usage();
    let prepaid_geometry = PrepaidGeometry {
        vertices: billed.vertices - before_output.vertices,
        triangles: billed.triangles - before_output.triangles,
    };
    let (mesh, anchors, owners, prepaid) = rebuild::build(
        &geometry,
        &layout,
        arena,
        components,
        prepaid_geometry,
        &mut work,
    )
    .map_err(bevel_error)?;
    swept::check(
        source,
        &mesh,
        &anchors,
        &owners,
        &geometry.supports.support_of,
        &mut work,
    )
    .map_err(bevel_error)?;
    let (result, result_components) = mesh
        .validate_surface_mesh_with_scratch(work.ledger, work.control, prepaid)
        .map_err(bevel_error)?;
    let euler = |mesh: ManifoldSummary| {
        mesh.vertex_count as i64 - mesh.edge_count as i64 + mesh.face_count as i64
    };
    if result_components != components || euler(result) != euler(original) {
        return Err(invalid("bevel changes the topology of the source surface"));
    }
    Ok(Some(mesh))
}

fn bevel_error(err: ModelError) -> ModelError {
    if err.kind == ModelErrorKind::NonManifoldInput {
        invalid(format!("invalid bevel surface: {}", err.message))
    } else {
        err
    }
}

fn charge_tag_interner(
    tags: &TagInterner,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    for name in tags.names() {
        control.check()?;
        charge_tag_name(name, ledger)?;
    }
    Ok(())
}

fn charge_tag_name(name: &str, ledger: &mut ModelLedger) -> Result<(), ModelError> {
    // Include the ordered list, lookup tree and spare slots in each container.
    ledger.charge_memory(512)?;
    ledger.charge_buffer(name.len(), 2)
}

struct PrepaidGeometry {
    vertices: usize,
    triangles: usize,
}

struct Work<'a> {
    ledger: &'a mut ModelLedger,
    control: CsgControl<'a>,
}

impl Work<'_> {
    fn check_vertex_budget(&self, minimum: usize) -> Result<(), ModelError> {
        self.control.check()?;
        let total = self
            .ledger
            .usage()
            .vertices
            .checked_add(minimum)
            .ok_or_else(overflow)?;
        let limit = self.ledger.budget().max_vertices;
        if total > limit {
            return Err(ModelError::new(
                ModelErrorKind::BudgetExceeded,
                format!("vertices: {total} exceeds limit {limit}"),
            ));
        }
        Ok(())
    }

    fn step(&mut self, count: usize) -> Result<(), ModelError> {
        self.control.check()?;
        self.ledger.charge_work(count)
    }

    fn vec<T>(&mut self, capacity: usize) -> Result<Vec<T>, ModelError> {
        self.ledger.charge_buffer(capacity, size_of::<T>())?;
        let mut buffer = Vec::new();
        buffer.try_reserve_exact(capacity).map_err(|_| overflow())?;
        Ok(buffer)
    }

    fn reserve_one<T>(&mut self, buffer: &mut Vec<T>) -> Result<(), ModelError> {
        if buffer.len() == buffer.capacity() {
            let additional = buffer.capacity().max(4);
            self.ledger.charge_buffer(additional, size_of::<T>())?;
            buffer
                .try_reserve_exact(additional)
                .map_err(|_| overflow())?;
        }
        Ok(())
    }

    fn sort(&mut self, count: usize) -> Result<(), ModelError> {
        self.step(product(
            count,
            1 + count.checked_ilog2().unwrap_or(0) as usize,
        )?)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    Retained(FaceId),
    Edge(EdgeId),
    Corner(VertId),
}

struct Arena {
    points: Vec<Vec3D>,
    anchors: Vec<VertId>,
    splits: BTreeMap<[VertId; 2], Vec<VertId>>,
    marks: BTreeMap<[VertId; 2], Marks>,
}

impl Arena {
    fn new(source: &PolyMesh, work: &mut Work<'_>) -> Result<Self, ModelError> {
        let mut points = work.vec(source.positions.len())?;
        let mut anchors = work.vec(source.positions.len())?;
        for (index, &point) in source.positions.iter().enumerate() {
            work.step(1)?;
            points.push(point);
            anchors.push(VertId(index as u32));
        }
        Ok(Self {
            points,
            anchors,
            splits: BTreeMap::new(),
            marks: BTreeMap::new(),
        })
    }

    fn push(
        &mut self,
        point: Vec3D,
        anchor: VertId,
        work: &mut Work<'_>,
    ) -> Result<VertId, ModelError> {
        if !point.into_iter().all(f64::is_finite) {
            return Err(invalid("bevel produces a non-finite position"));
        }
        let id = VertId(u32::try_from(self.points.len()).map_err(|_| overflow())?);
        work.reserve_one(&mut self.points)?;
        work.reserve_one(&mut self.anchors)?;
        self.points.push(point);
        self.anchors.push(anchor);
        Ok(id)
    }

    fn split(
        &mut self,
        a: VertId,
        b: VertId,
        point: VertId,
        work: &mut Work<'_>,
    ) -> Result<(), ModelError> {
        if point != a && point != b {
            let points = match self.splits.entry(key(a, b)) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => {
                    work.ledger.charge_memory(MAP_ENTRY_BYTES)?;
                    entry.insert(Vec::new())
                }
            };
            for &existing in points.iter() {
                work.step(1)?;
                if existing == point {
                    return Ok(());
                }
            }
            work.reserve_one(points)?;
            points.push(point);
        }
        Ok(())
    }

    fn mark(
        &mut self,
        a: VertId,
        b: VertId,
        marks: Marks,
        work: &mut Work<'_>,
    ) -> Result<(), ModelError> {
        if a != b && !marks.is_empty() {
            match self.marks.entry(key(a, b)) {
                Entry::Occupied(mut entry) => {
                    *entry.get_mut() |= marks;
                }
                Entry::Vacant(entry) => {
                    work.ledger.charge_memory(MAP_ENTRY_BYTES)?;
                    entry.insert(marks);
                }
            }
        }
        Ok(())
    }
}

fn key(a: VertId, b: VertId) -> [VertId; 2] {
    [a.min(b), a.max(b)]
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::ModelBudget;
    use crate::primitives::{make_box, make_cylinder};

    #[test]
    fn bevel_checks_the_deadline_before_parameters_and_billing() {
        let source = make_box([1.0; 3]).unwrap();
        let mut ledger = ModelLedger::new(&ModelBudget::default());
        let err = bevel_replacement_with_control(
            &source,
            &EdgeSelector::All,
            f64::NAN,
            0,
            &SelectorAssertion::None,
            None,
            &mut ledger,
            CsgControl {
                deadline: Some(Instant::now()),
                cancel: None,
            },
        )
        .unwrap_err();
        assert_eq!(err.kind, ModelErrorKind::DeadlineExceeded);
        assert_eq!(ledger.usage(), crate::budget::ModelUsage::default());
    }

    #[test]
    fn bevel_preserves_interruptions_observed_during_work() {
        let mut source = make_cylinder(3.0, 0.0, 8.0, 8).unwrap();
        let apex = source
            .positions
            .iter_mut()
            .find(|point| point[1] > 0.0)
            .unwrap();
        apex[0] += 0.3;
        let run = |control| {
            let mut ledger = ModelLedger::new(&ModelBudget::default());
            let error = bevel_replacement_with_control(
                &source,
                &EdgeSelector::All,
                0.05,
                64,
                &SelectorAssertion::ExactCount(16),
                None,
                &mut ledger,
                control,
            )
            .unwrap_err();
            assert!(ledger.usage().memory_bytes > 0);
            error.kind
        };
        let interval = Duration::from_millis(100);
        assert_eq!(
            run(CsgControl {
                deadline: Some(Instant::now() + interval),
                cancel: None,
            }),
            ModelErrorKind::DeadlineExceeded
        );
        let token = CancellationToken::new();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(interval);
                token.cancel();
            });
            assert_eq!(
                run(CsgControl {
                    cancel: Some(&token),
                    deadline: None,
                }),
                ModelErrorKind::Cancelled
            );
        });
    }
}
