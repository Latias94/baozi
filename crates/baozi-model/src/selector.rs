//! Semantic selectors over logical polygon faces and manifold edges.

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use crate::ModelLedger;
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::material::MaterialSlotId;
use crate::math::{Vec3D, dot, is_finite, length, normalize};
use crate::mesh::{BoundaryNormals, EdgeId, Face, FaceId, HalfEdge, PolyMesh};
use crate::recipe::UpAxis;

mod diagnostics;
mod semantics;

pub(crate) use diagnostics::{explain_edge_mismatch, explain_face_mismatch};

const FLAT_ANGLE_TOLERANCE_DEG: f64 = 1e-9;
const SHARP_ANGLE_DEG: f64 = 30.0;

thread_local! {
    static RECIPE_UP_AXIS: Cell<UpAxis> = const { Cell::new(UpAxis::PosY) };
}

/// Sets the semantic axis for synchronous kernel selection in a recipe operation.
/// The guard preserves the outer axis across nested operations and unwinding.
pub(crate) fn with_recipe_up_axis<T>(axis: UpAxis, run: impl FnOnce() -> T) -> T {
    struct Reset(UpAxis);

    impl Drop for Reset {
        fn drop(&mut self) {
            RECIPE_UP_AXIS.set(self.0);
        }
    }

    let _reset = Reset(RECIPE_UP_AXIS.replace(axis));
    run()
}

/// Predicate over logical polygon faces.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum FaceSelector {
    /// Matches every logical face.
    All,
    /// Matches faces within 15 degrees of the recipe's up direction (+Y by default).
    Top,
    /// Matches faces within 15 degrees of the direction opposite recipe up.
    Bottom,
    /// Matches faces whose normals lie within 15 degrees of the horizontal plane.
    Sides,
    /// Matches faces with provenance from the named definition.
    FromPart(String),
    /// Matches faces whose normals are within an angle of the given direction.
    /// Every triangle of a tessellated face must match.
    Facing {
        /// Nonzero direction in the mesh coordinate space.
        dir: Vec3D,
        /// Inclusive angular tolerance in degrees from zero to 180.
        angle_tol_deg: f64,
    },
    /// Matches faces whose corners are all inside inclusive axis-aligned bounds.
    InBox {
        /// Minimum coordinate along each axis.
        min: Vec3D,
        /// Maximum coordinate along each axis.
        max: Vec3D,
    },
    /// Matches faces carrying the given tag.
    Tag(String),
    /// Matches faces assigned to the given material slot.
    Material(MaterialSlotId),
    /// Matches faces assigned to the default material slot (zero).
    Unpainted,
    /// Matches faces whose area in square meters strictly exceeds the threshold.
    AreaGt(f64),
    /// Matches faces satisfying every nested predicate.
    And(Vec<Self>),
    /// Matches faces satisfying any nested predicate.
    Or(Vec<Self>),
    /// Matches faces for which the nested predicate is false.
    Not(Box<Self>),
}

impl FaceSelector {
    pub(crate) fn check_json_depth(&self, depth: usize) -> Result<(), ModelError> {
        use crate::builder::check_json_depth;
        check_json_depth(depth)?;
        match self {
            Self::Not(inner) => inner.check_json_depth(depth + 1),
            Self::And(items) | Self::Or(items) => {
                check_json_depth(depth + 1)?;
                items
                    .iter()
                    .try_for_each(|item| item.check_json_depth(depth + 2))
            }
            Self::Facing { .. } | Self::InBox { .. } => check_json_depth(depth + 3),
            Self::AreaGt(_) | Self::Tag(_) | Self::Material(_) | Self::FromPart(_) => {
                check_json_depth(depth + 1)
            }
            _ => Ok(()),
        }
    }

    pub(crate) fn normalize_frame_selector(&mut self) -> Result<(), ModelError> {
        use crate::builder::normalize_numbers;
        match self {
            Self::Facing { dir, angle_tol_deg } => {
                normalize_numbers(dir.iter_mut().chain([angle_tol_deg]))
            }
            Self::InBox { min, max } => normalize_numbers(min.iter_mut().chain(max)),
            Self::AreaGt(area) => normalize_numbers([area]),
            Self::And(selectors) | Self::Or(selectors) => selectors
                .iter_mut()
                .try_for_each(Self::normalize_frame_selector),
            Self::Not(selector) => selector.normalize_frame_selector(),
            _ => Ok(()),
        }
    }

    /// Returns matching face IDs in arena order.
    pub fn select(&self, mesh: &PolyMesh) -> Result<Vec<FaceId>, ModelError> {
        self.select_with_work(mesh, None, SelectionWork::default())
    }

    pub(crate) fn select_with_origin(
        &self,
        mesh: &PolyMesh,
        implicit_origin: Option<&str>,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Vec<FaceId>, ModelError> {
        self.select_with_origin_filtered(mesh, implicit_origin, None, ledger, control)
    }

    pub(crate) fn select_with_origin_filtered(
        &self,
        mesh: &PolyMesh,
        implicit_origin: Option<&str>,
        filter: Option<&Self>,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Vec<FaceId>, ModelError> {
        self.select_with_work(
            mesh,
            filter,
            SelectionWork::new(ledger, control, implicit_origin),
        )
    }

    fn select_with_work(
        &self,
        mesh: &PolyMesh,
        filter: Option<&Self>,
        mut work: SelectionWork<'_>,
    ) -> Result<Vec<FaceId>, ModelError> {
        self.validate(&mut work)?;
        if let Some(filter) = filter {
            filter.validate(&mut work)?;
        }
        let mut matches = Vec::new();
        Self::visit_faces(mesh, &mut work, |target, work| {
            if self.matches(target, work)?
                && filter.map_or(Ok(true), |filter| filter.matches(target, work))?
            {
                work.push(&mut matches, target.id)?;
            }
            Ok(())
        })?;
        Ok(matches)
    }

    fn visit_faces(
        mesh: &PolyMesh,
        work: &mut SelectionWork<'_>,
        mut visit: impl FnMut(&mut FaceMatch<'_>, &mut SelectionWork<'_>) -> Result<(), ModelError>,
    ) -> Result<(), ModelError> {
        for (index, face) in mesh.faces.iter().enumerate() {
            let id = FaceId(selector_index(index)?);
            let mut target = FaceMatch {
                mesh,
                id,
                face,
                measurements: None,
            };
            visit(&mut target, work)?;
        }
        work.control.check()
    }

    fn validate(&self, work: &mut SelectionWork<'_>) -> Result<(), ModelError> {
        work.step()?;
        match self {
            Self::Facing { dir, angle_tol_deg }
                if normalize(*dir).is_none() || !valid_angle(*angle_tol_deg) =>
            {
                Err(invalid_selector(
                    "facing requires a finite nonzero direction and an angle from 0 to 180 degrees",
                ))
            }
            Self::InBox { min, max }
                if !is_finite(*min)
                    || !is_finite(*max)
                    || (0..3).any(|axis| min[axis] > max[axis]) =>
            {
                Err(invalid_selector("box bounds must be finite and ordered"))
            }
            Self::AreaGt(area) if !area.is_finite() || *area < 0.0 => Err(invalid_selector(
                "area threshold must be finite and nonnegative",
            )),
            Self::And(selectors) | Self::Or(selectors) => selectors
                .iter()
                .try_for_each(|selector| selector.validate(work)),
            Self::Not(selector) => selector.validate(work),
            _ => Ok(()),
        }
    }

    fn matches(
        &self,
        target: &mut FaceMatch<'_>,
        work: &mut SelectionWork<'_>,
    ) -> Result<bool, ModelError> {
        work.step()?;
        match self {
            Self::All => Ok(true),
            Self::Top | Self::Bottom | Self::Sides => target.matches_axis(self, work),
            Self::FromPart(name) => semantics::has_origin(target.mesh, target.face, name, work),
            Self::Facing { dir, angle_tol_deg } => {
                let direction =
                    normalize(*dir).ok_or_else(|| invalid_selector("invalid facing direction"))?;
                let minimum = angle_tol_deg.to_radians().cos() - 4.0 * f64::EPSILON;
                for &normal in target.measure(work)?.normals.as_slice() {
                    work.step()?;
                    if dot(normal, direction).clamp(-1.0, 1.0) < minimum {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Self::InBox { min, max } => {
                for corner in &target.face.corners {
                    work.step()?;
                    let point = target
                        .mesh
                        .positions
                        .get(corner.vertex.0 as usize)
                        .ok_or_else(|| {
                            ModelError::new(
                                ModelErrorKind::NonManifoldInput,
                                format!("face {} references an invalid vertex", target.id.0),
                            )
                        })?;
                    if !(0..3).all(|axis| point[axis] >= min[axis] && point[axis] <= max[axis]) {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Self::Tag(tag) => has_tag(target.mesh, target.face, tag, work),
            Self::Material(material) => Ok(target.face.meta.material == *material),
            Self::Unpainted => Ok(target.face.meta.material == MaterialSlotId(0)),
            Self::AreaGt(area) => {
                let measured = target.measure(work)?.area;
                if !measured.is_finite() || measured <= 0.0 {
                    return Err(invalid_face_area(target.id));
                }
                Ok(measured > *area)
            }
            Self::And(selectors) => every(selectors, |selector| selector.matches(target, work)),
            Self::Or(selectors) => any(selectors, |selector| selector.matches(target, work)),
            Self::Not(selector) => Ok(!selector.matches(target, work)?),
        }
    }
}

/// How an edge selector combines predicates on its two incident faces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum AdjacentFaceMatch {
    /// At least one incident face must match.
    Any,
    /// Both incident faces must match.
    Both,
}

/// Predicate over undirected polygon boundary edges with two opposing half-edges.
/// Construction edges and internal triangulation diagonals are excluded.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum EdgeSelector {
    /// Matches all manifold polygon edges.
    All,
    /// Matches recorded Boolean intersection edges.
    BooleanSeam,
    /// Matches a Boolean seam separating faces of the named definitions.
    OnSeam {
        /// Provenance name on one side of the seam.
        a: String,
        /// Provenance name on the other side of the seam.
        b: String,
    },
    /// Matches edges with an unsigned dihedral of at least 30 degrees.
    Sharp,
    /// Matches edge directions within 15 degrees of the recipe's up axis.
    Vertical,
    /// Matches edge directions within 15 degrees of the horizontal plane.
    Horizontal,
    /// Matches edges with exactly one incident boundary normal within 15 degrees of recipe up.
    TopRim,
    /// Matches edges with exactly one incident boundary normal pointing within 15 degrees of down.
    BottomRim,
    /// Matches edges whose unsigned angle between incident normals is above the threshold.
    DihedralAngleGt(f64),
    /// Matches convex folds, excluding flat edges.
    Convex,
    /// Matches concave folds, excluding flat edges.
    Concave,
    /// Matches by inspecting tags on incident faces.
    FaceTag {
        /// Required face tag.
        tag: String,
        /// Whether one or both incident faces must carry the tag.
        match_mode: AdjacentFaceMatch,
    },
    /// Matches edges satisfying every nested predicate.
    And(Vec<Self>),
    /// Matches edges satisfying any nested predicate.
    Or(Vec<Self>),
    /// Matches edges for which the nested predicate is false.
    Not(Box<Self>),
}

impl EdgeSelector {
    /// Returns matching logical edge IDs in arena order.
    pub fn select(&self, mesh: &PolyMesh) -> Result<Vec<EdgeId>, ModelError> {
        self.select_with_work(mesh, SelectionWork::default())
    }

    pub(crate) fn select_with_origin(
        &self,
        mesh: &PolyMesh,
        implicit_origin: Option<&str>,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Vec<EdgeId>, ModelError> {
        self.select_with_work(mesh, SelectionWork::new(ledger, control, implicit_origin))
    }

    fn select_with_work(
        &self,
        mesh: &PolyMesh,
        mut work: SelectionWork<'_>,
    ) -> Result<Vec<EdgeId>, ModelError> {
        self.validate(&mut work)?;
        let mut matches = Vec::new();
        Self::visit_edges(mesh, &mut work, |id, target, work| {
            if self.matches(target, work)? {
                work.push(&mut matches, id)?;
            }
            Ok(())
        })?;
        Ok(matches)
    }

    fn visit_edges(
        mesh: &PolyMesh,
        work: &mut SelectionWork<'_>,
        mut visit: impl FnMut(
            EdgeId,
            &mut EdgeMatch<'_, '_>,
            &mut SelectionWork<'_>,
        ) -> Result<(), ModelError>,
    ) -> Result<(), ModelError> {
        mesh.ensure_adjacency_with(&mut || work.step())?;
        let mut normals = Vec::new();
        for index in 0..mesh.edges().len() {
            work.step()?;
            let id = EdgeId(selector_index(index)?);
            let vertices = mesh.edges()[index].vertices;
            let diagonal = mesh.triangulation_diagonals().contains(&vertices);
            if mesh.is_construction_edge(id)
                || (diagonal && !mesh.boolean_seam_edges().contains(&vertices))
            {
                continue;
            }
            let mut target = EdgeMatch {
                mesh,
                vertices,
                pair: mesh.edge_pair(id)?,
                normals: &mut normals,
                angle: None,
            };
            if diagonal && target.angle(work)?.abs() <= FLAT_ANGLE_TOLERANCE_DEG {
                continue;
            }
            visit(id, &mut target, work)?;
        }
        work.control.check()
    }

    fn validate(&self, work: &mut SelectionWork<'_>) -> Result<(), ModelError> {
        crate::builder::check_edge_depth(self, 0, |selector| {
            work.step()?;
            match selector {
                Self::DihedralAngleGt(angle) if !valid_angle(*angle) => Err(invalid_selector(
                    "dihedral threshold must be from 0 to 180 degrees",
                )),
                _ => Ok(()),
            }
        })
    }

    fn matches(
        &self,
        target: &mut EdgeMatch<'_, '_>,
        work: &mut SelectionWork<'_>,
    ) -> Result<bool, ModelError> {
        work.step()?;
        match self {
            Self::All => Ok(true),
            Self::BooleanSeam => Ok(target.is_boolean_seam()),
            Self::OnSeam { a, b } => target.on_seam(a, b, work),
            Self::Sharp => Ok(target.angle(work)?.abs() >= SHARP_ANGLE_DEG - 32.0 * f64::EPSILON),
            Self::Vertical | Self::Horizontal => target.matches_axis(self, work.up_axis),
            Self::TopRim | Self::BottomRim => target.is_rim(self, work),
            Self::DihedralAngleGt(angle) => Ok(target.angle(work)?.abs() > *angle),
            Self::Convex => Ok(target.angle(work)? > FLAT_ANGLE_TOLERANCE_DEG),
            Self::Concave => Ok(target.angle(work)? < -FLAT_ANGLE_TOLERANCE_DEG),
            Self::FaceTag { tag, match_mode } => {
                let [first, second] = target
                    .pair
                    .map(|edge| &target.mesh.faces[edge.face.0 as usize]);
                let first = has_tag(target.mesh, first, tag, work)?;
                match match_mode {
                    AdjacentFaceMatch::Any if first => Ok(true),
                    AdjacentFaceMatch::Both if !first => Ok(false),
                    _ => has_tag(target.mesh, second, tag, work),
                }
            }
            Self::And(selectors) => every(selectors, |selector| selector.matches(target, work)),
            Self::Or(selectors) => any(selectors, |selector| selector.matches(target, work)),
            Self::Not(selector) => Ok(!selector.matches(target, work)?),
        }
    }
}

/// Required cardinality for a selector result.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum SelectorAssertion {
    /// Accepts any number of matches.
    #[default]
    None,
    /// Requires at least one match.
    NonEmpty,
    /// Requires exactly the specified number of matches.
    ExactCount(usize),
}

impl SelectorAssertion {
    /// Creates an assertion that requires a specified number of matches.
    pub const fn expect_count(count: usize) -> Self {
        Self::ExactCount(count)
    }

    /// Creates an assertion that requires at least one match.
    pub const fn expect_non_empty() -> Self {
        Self::NonEmpty
    }

    /// Checks a match count against the required cardinality.
    pub fn check(self, count: usize) -> Result<(), ModelError> {
        let expected = match self {
            Self::NonEmpty if count == 0 => "at least 1".to_owned(),
            Self::ExactCount(expected) if count != expected => expected.to_string(),
            _ => return Ok(()),
        };
        Err(ModelError::new(
            ModelErrorKind::SelectorMismatch,
            format!("expected {expected} matches, found {count}"),
        ))
    }
}

#[derive(Default)]
struct SelectionWork<'a> {
    ledger: Option<&'a mut ModelLedger>,
    control: CsgControl<'a>,
    implicit_origin: Option<&'a str>,
    up_axis: UpAxis,
    until_poll: usize,
}

impl<'a> SelectionWork<'a> {
    fn new(
        ledger: &'a mut ModelLedger,
        control: CsgControl<'a>,
        implicit_origin: Option<&'a str>,
    ) -> Self {
        Self {
            ledger: Some(ledger),
            control,
            implicit_origin,
            up_axis: RECIPE_UP_AXIS.get(),
            until_poll: 0,
        }
    }

    fn step(&mut self) -> Result<(), ModelError> {
        if self.until_poll == 0 {
            self.control.check()?;
            self.until_poll = 256;
        }
        self.until_poll -= 1;
        if let Some(ledger) = &mut self.ledger {
            ledger.charge_work(1)?;
        }
        Ok(())
    }

    fn reserve<T>(&mut self, count: usize) -> Result<(), ModelError> {
        if let Some(ledger) = &mut self.ledger {
            ledger.charge_buffer(count, size_of::<T>())?;
        }
        Ok(())
    }

    fn push<T>(&mut self, items: &mut Vec<T>, item: T) -> Result<(), ModelError> {
        if items.len() == items.capacity() {
            let capacity = items
                .capacity()
                .checked_mul(2)
                .ok_or_else(crate::budget::overflow)?
                .max(4);
            self.reserve::<T>(capacity)?;
            items
                .try_reserve_exact(capacity - items.len())
                .map_err(|_| crate::budget::overflow())?;
        }
        items.push(item);
        Ok(())
    }
}

struct FaceMatch<'a> {
    mesh: &'a PolyMesh,
    id: FaceId,
    face: &'a Face,
    measurements: Option<FaceMeasurements>,
}

struct FaceMeasurements {
    area: f64,
    normals: FaceNormals,
}

enum FaceNormals {
    One(Vec3D),
    Many(Vec<Vec3D>),
}

impl FaceNormals {
    fn as_slice(&self) -> &[Vec3D] {
        match self {
            Self::One(normal) => std::slice::from_ref(normal),
            Self::Many(normals) => normals,
        }
    }
}

impl FaceMatch<'_> {
    fn measure(&mut self, work: &mut SelectionWork<'_>) -> Result<&FaceMeasurements, ModelError> {
        if let Some(ref measurements) = self.measurements {
            return Ok(measurements);
        }
        let invalid = || invalid_face_area(self.id);
        let (area, normals) = if let Some(triangles) = self
            .mesh
            .tessellated_face_with(self.id, &mut || work.step())?
        {
            work.reserve::<Vec3D>(triangles.len())?;
            let mut normals = Vec::with_capacity(triangles.len());
            let mut area = 0.0;
            for triangle in triangles {
                work.step()?;
                let corners = triangle.map(|i| self.face.corners[i as usize]);
                let vector = self.mesh.triangle_area_vector(self.id, corners)?;
                area += length(vector) * 0.5;
                normals.push(normalize(vector).ok_or_else(invalid)?);
            }
            (area, FaceNormals::Many(normals))
        } else {
            let vector = self
                .mesh
                .face_area_vector_with(self.id, &mut || work.step())?;
            (
                length(vector) * 0.5,
                FaceNormals::One(normalize(vector).ok_or_else(invalid)?),
            )
        };
        Ok(self.measurements.insert(FaceMeasurements { area, normals }))
    }
}

fn invalid_face_area(id: FaceId) -> ModelError {
    ModelError::new(
        ModelErrorKind::NonManifoldInput,
        format!("face {} has zero or non-finite area", id.0),
    )
}

struct EdgeMatch<'mesh, 'cache> {
    mesh: &'mesh PolyMesh,
    vertices: [crate::mesh::VertId; 2],
    pair: [&'mesh HalfEdge; 2],
    normals: &'cache mut Vec<Option<BoundaryNormals>>,
    angle: Option<f64>,
}

impl EdgeMatch<'_, '_> {
    fn angle(&mut self, work: &mut SelectionWork<'_>) -> Result<f64, ModelError> {
        if let Some(angle) = self.angle {
            return Ok(angle);
        }
        let [a, b] = self.boundary_pair(work)?;
        let angle = self.mesh.signed_dihedral_from_normals(self.pair[0], a, b)?;
        self.angle = Some(angle);
        Ok(angle)
    }

    fn boundary_pair(&mut self, work: &mut SelectionWork<'_>) -> Result<[Vec3D; 2], ModelError> {
        if self.normals.is_empty() {
            work.reserve::<Option<BoundaryNormals>>(self.mesh.faces.len())?;
            self.normals.resize_with(self.mesh.faces.len(), || None);
        }
        let [a, b] = self.pair.map(|edge| {
            let cached = &mut self.normals[edge.face.0 as usize];
            if cached.is_none() {
                if self.mesh.has_tessellation(edge.face) {
                    work.reserve::<Option<Vec3D>>(
                        self.mesh.faces[edge.face.0 as usize].corners.len(),
                    )?;
                }
                *cached = Some(self.mesh.boundary_normals(edge.face, &mut || work.step())?);
            }
            cached
                .as_ref()
                .expect("boundary normals were cached")
                .normal_at(self.mesh.boundary_corner(edge))
        });
        Ok([a?, b?])
    }
}

fn has_tag(
    mesh: &PolyMesh,
    face: &Face,
    tag: &str,
    work: &mut SelectionWork<'_>,
) -> Result<bool, ModelError> {
    if let Some(id) = mesh.tags.get(tag) {
        for &candidate in &face.meta.tags {
            work.step()?;
            if candidate == id {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn every<T>(
    values: &[T],
    mut predicate: impl FnMut(&T) -> Result<bool, ModelError>,
) -> Result<bool, ModelError> {
    for value in values {
        if !predicate(value)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn any<T>(
    values: &[T],
    mut predicate: impl FnMut(&T) -> Result<bool, ModelError>,
) -> Result<bool, ModelError> {
    for value in values {
        if predicate(value)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn valid_angle(angle: f64) -> bool {
    (0.0..=180.0).contains(&angle)
}

fn invalid_selector(message: &str) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}

fn selector_index(index: usize) -> Result<u32, ModelError> {
    u32::try_from(index).map_err(|_| {
        ModelError::new(
            ModelErrorKind::BudgetExceeded,
            "selector index capacity exceeded",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ModelBudget, primitives::make_box};

    #[test]
    fn selector_work_limit_counts_nested_predicate_visits() {
        let mesh = make_box([2.0; 3]).unwrap();
        let budget = ModelBudget {
            max_triangles: 0,
            ..ModelBudget::default()
        };
        let faces = FaceSelector::Or(vec![FaceSelector::Tag("absent".into()); 700]);
        let edges = EdgeSelector::Or(vec![EdgeSelector::Concave; 700]);
        assert!(faces.select(&mesh).unwrap().is_empty());
        assert!(edges.select(&mesh).unwrap().is_empty());
        let control = CsgControl::default();
        let face_error = faces
            .select_with_origin(&mesh, None, &mut ModelLedger::new(&budget), control)
            .unwrap_err();
        let edge_error = edges
            .select_with_origin(&mesh, None, &mut ModelLedger::new(&budget), control)
            .unwrap_err();
        for error in [face_error, edge_error] {
            assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
            assert!(error.message.contains("work steps"));
        }
    }
}
