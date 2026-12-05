//! Semantic selectors over logical polygon faces and manifold edges.

use serde::{Deserialize, Serialize};

use crate::error::{ModelError, ModelErrorKind};
use crate::material::MaterialSlotId;
use crate::math::{Vec3D, dot, is_finite, normalize};
use crate::mesh::{EdgeId, Face, FaceId, PolyMesh};

/// Predicate over logical polygon faces.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum FaceSelector {
    /// Matches every logical face.
    All,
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
    /// Returns matching face IDs in arena order.
    pub fn select(&self, mesh: &PolyMesh) -> Result<Vec<FaceId>, ModelError> {
        self.validate()?;
        let mut matches = Vec::new();
        for (index, face) in mesh.faces.iter().enumerate() {
            let id = FaceId(selector_index(index)?);
            if self.matches(mesh, id, face)? {
                matches.push(id);
            }
        }
        Ok(matches)
    }

    fn validate(&self) -> Result<(), ModelError> {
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
            Self::And(selectors) | Self::Or(selectors) => {
                selectors.iter().try_for_each(Self::validate)
            }
            Self::Not(selector) => selector.validate(),
            _ => Ok(()),
        }
    }

    fn matches(&self, mesh: &PolyMesh, id: FaceId, face: &Face) -> Result<bool, ModelError> {
        match self {
            Self::All => Ok(true),
            Self::Facing { dir, angle_tol_deg } => {
                let direction =
                    normalize(*dir).ok_or_else(|| invalid_selector("invalid facing direction"))?;
                let minimum = angle_tol_deg.to_radians().cos() - 4.0 * f64::EPSILON;
                mesh.face_matches_normal(id, |normal| {
                    dot(normal, direction).clamp(-1.0, 1.0) >= minimum
                })
            }
            Self::InBox { min, max } => {
                for corner in &face.corners {
                    let point = mesh
                        .positions
                        .get(corner.vertex.0 as usize)
                        .ok_or_else(|| {
                            ModelError::new(
                                ModelErrorKind::NonManifoldInput,
                                format!("face {} references an invalid vertex", id.0),
                            )
                        })?;
                    if !(0..3).all(|axis| point[axis] >= min[axis] && point[axis] <= max[axis]) {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Self::Tag(tag) => Ok(has_tag(mesh, face, tag)),
            Self::Material(material) => Ok(face.meta.material == *material),
            Self::AreaGt(area) => Ok(mesh.face_area(id)? > *area),
            Self::And(selectors) => every(selectors, |selector| selector.matches(mesh, id, face)),
            Self::Or(selectors) => any(selectors, |selector| selector.matches(mesh, id, face)),
            Self::Not(selector) => Ok(!selector.matches(mesh, id, face)?),
        }
    }
}

/// How an edge selector combines predicates on its two incident faces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum AdjacentFaceMatch {
    /// At least one incident face must match.
    Any,
    /// Both incident faces must match.
    Both,
}

/// Predicate over undirected polygon boundary edges with two opposing half-edges.
/// Construction edges are excluded.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum EdgeSelector {
    /// Matches all manifold polygon edges.
    All,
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
        self.validate()?;
        mesh.ensure_adjacency()?;
        let mut matches = Vec::new();
        for index in 0..mesh.edges().len() {
            let id = EdgeId(selector_index(index)?);
            if mesh.is_construction_edge(id) {
                continue;
            }
            let [first, second] = mesh.edge_pair(id)?;
            if self.matches(mesh, id, [first.face, second.face])? {
                matches.push(id);
            }
        }
        Ok(matches)
    }

    fn validate(&self) -> Result<(), ModelError> {
        match self {
            Self::DihedralAngleGt(angle) if !valid_angle(*angle) => Err(invalid_selector(
                "dihedral threshold must be from 0 to 180 degrees",
            )),
            Self::And(selectors) | Self::Or(selectors) => {
                selectors.iter().try_for_each(Self::validate)
            }
            Self::Not(selector) => selector.validate(),
            _ => Ok(()),
        }
    }

    fn matches(
        &self,
        mesh: &PolyMesh,
        id: EdgeId,
        [first, second]: [FaceId; 2],
    ) -> Result<bool, ModelError> {
        const FLAT_ANGLE_TOLERANCE_DEG: f64 = 1e-9;
        match self {
            Self::All => Ok(true),
            Self::DihedralAngleGt(angle) => Ok(mesh.signed_dihedral(id)?.abs() > *angle),
            Self::Convex => Ok(mesh.signed_dihedral(id)? > FLAT_ANGLE_TOLERANCE_DEG),
            Self::Concave => Ok(mesh.signed_dihedral(id)? < -FLAT_ANGLE_TOLERANCE_DEG),
            Self::FaceTag { tag, match_mode } => {
                let first = has_tag(mesh, &mesh.faces[first.0 as usize], tag);
                let second = has_tag(mesh, &mesh.faces[second.0 as usize], tag);
                Ok(match match_mode {
                    AdjacentFaceMatch::Any => first || second,
                    AdjacentFaceMatch::Both => first && second,
                })
            }
            Self::And(selectors) => every(selectors, |selector| {
                selector.matches(mesh, id, [first, second])
            }),
            Self::Or(selectors) => any(selectors, |selector| {
                selector.matches(mesh, id, [first, second])
            }),
            Self::Not(selector) => Ok(!selector.matches(mesh, id, [first, second])?),
        }
    }
}

/// Required cardinality for a selector result.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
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

fn has_tag(mesh: &PolyMesh, face: &Face, tag: &str) -> bool {
    mesh.tags
        .get(tag)
        .is_some_and(|id| face.meta.tags.contains(&id))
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
