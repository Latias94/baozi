use std::fmt::Write;

use crate::budget::{ModelLedger, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::material::OriginSet;
use crate::math::{dot, is_finite, normalize};
use crate::mesh::{Face, FaceId, PolyMesh};
use crate::socket::Aabb64;

use super::{
    EdgeSelector, FLAT_ANGLE_TOLERANCE_DEG, FaceSelector, SHARP_ANGLE_DEG, SelectionWork,
    semantics::has_origin,
};

const MAX_EXAMPLES: usize = 12;
const MAX_CLAUSES: usize = 1 + MAX_EXAMPLES;

pub(crate) fn explain_face_mismatch(
    error: ModelError,
    selector: Option<&FaceSelector>,
    mesh: &PolyMesh,
    origin: &str,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> ModelError {
    if error.kind != ModelErrorKind::SelectorMismatch {
        return error;
    }
    enrich(error, face_summary(selector, mesh, origin, ledger, control))
}

pub(crate) fn explain_edge_mismatch(
    error: ModelError,
    selector: &EdgeSelector,
    mesh: &PolyMesh,
    origin: &str,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> ModelError {
    if error.kind != ModelErrorKind::SelectorMismatch {
        return error;
    }
    enrich(error, edge_summary(selector, mesh, origin, ledger, control))
}

fn enrich(mut error: ModelError, summary: Result<String, ModelError>) -> ModelError {
    match summary {
        Ok(summary) => {
            let _ = write!(error.message, ". Near-miss {summary}");
            error
        }
        Err(cause)
            if matches!(
                cause.kind,
                ModelErrorKind::Cancelled | ModelErrorKind::DeadlineExceeded
            ) =>
        {
            cause
        }
        Err(cause) => {
            let _ = write!(
                error.message,
                ". Near-miss details unavailable ({})",
                cause.kind
            );
            error
        }
    }
}

fn face_summary(
    selector: Option<&FaceSelector>,
    mesh: &PolyMesh,
    origin: &str,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<String, ModelError> {
    let mut ids = mesh.logical_face_ids(ledger, control)?;
    ledger.charge_work(product(
        ids.len(),
        1 + ids.len().checked_ilog2().unwrap_or(0) as usize,
    )?)?;
    ids.sort_unstable();
    ids.dedup();
    let mut report = format!("total_logical_faces={}", ids.len());
    if ids.len() != mesh.faces.len() {
        let _ = write!(report, ", polygon_faces={}", mesh.faces.len());
    }
    let Some(selector) = selector else {
        control.check()?;
        report.push_str(", open_faces is omitted");
        return Ok(report);
    };
    let mut work = SelectionWork::new(ledger, control, Some(origin));
    let mut clauses = Vec::new();
    let complete = collect_clauses(selector, face_children, &mut clauses, &mut work)?;
    FaceSelector::visit_faces(mesh, &mut work, |target, work| {
        for clause in &mut clauses {
            clause.matches += usize::from(clause.selector.matches(target, work)?);
            if clause.matches != 0 {
                continue;
            }
            match clause.selector {
                FaceSelector::Facing { dir, .. } => {
                    let dir = normalize(*dir).expect("selector direction was validated");
                    // Each triangle must pass a facing predicate on a tessellated face.
                    let mut worst = 1.0_f64;
                    for &normal in target.measure(work)?.normals.as_slice() {
                        work.step()?;
                        worst = worst.min(dot(normal, dir));
                    }
                    let angle = worst.clamp(-1.0, 1.0).acos().to_degrees();
                    clause.observed = Some(clause.observed.map_or(angle, |old| old.min(angle)));
                }
                FaceSelector::AreaGt(_) => {
                    let area = target.measure(work)?.area;
                    clause.observed = Some(clause.observed.map_or(area, |old| old.max(area)));
                }
                _ => {}
            }
        }
        Ok(())
    })?;
    write_counts(&mut report, &clauses, complete, |clause| {
        match (clause.selector, clause.observed) {
            (FaceSelector::Facing { angle_tol_deg, .. }, Some(angle)) if clause.matches == 0 => {
                format!("facing=0 (min_angle_deg={angle:.6}, angle_tol_deg={angle_tol_deg})")
            }
            (FaceSelector::AreaGt(threshold), Some(area)) if clause.matches == 0 => {
                format!("area_gt=0 (max_area_m2={area:.6e}, threshold_m2={threshold:.6e})")
            }
            (selector, _) => format!("{}={}", face_label(selector), clause.matches),
        }
    });

    let missing_tag = clauses
        .iter()
        .any(|c| c.matches == 0 && matches!(c.selector, FaceSelector::Tag(_)));
    let missing_origin = clauses
        .iter()
        .any(|c| c.matches == 0 && matches!(c.selector, FaceSelector::FromPart(_)));
    if missing_tag || missing_origin {
        let mut tags = Examples::default();
        let mut origins = Examples::default();
        for face in &mesh.faces {
            work.step()?;
            if missing_tag {
                for &id in &face.meta.tags {
                    work.step()?;
                    if let Some(name) = mesh.tags.resolve(id) {
                        tags.insert(name);
                    }
                }
            }
            if missing_origin {
                for name in face_origins(mesh, face, Some(origin)) {
                    work.step()?;
                    origins.insert(name);
                }
            }
        }
        if missing_tag {
            tags.write(&mut report, "available tags", |name| quoted(name));
        }
        if missing_origin {
            origins.write(&mut report, "available origin parts", |name| quoted(name));
        }
    }
    if clauses
        .iter()
        .any(|c| c.matches == 0 && matches!(c.selector, FaceSelector::InBox { .. }))
    {
        let mut bounds = None;
        for &point in &mesh.positions {
            work.step()?;
            if !is_finite(point) {
                bounds = None;
                break;
            }
            bounds
                .get_or_insert_with(|| Aabb64::from_point(point))
                .expand(point);
        }
        if let Some(bounds) = bounds {
            let _ = write!(report, ", mesh AABB [{:?} .. {:?}]", bounds.min, bounds.max);
        }
    }
    control.check()?;
    Ok(report)
}

fn edge_summary(
    selector: &EdgeSelector,
    mesh: &PolyMesh,
    origin: &str,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<String, ModelError> {
    let mut work = SelectionWork::new(ledger, control, Some(origin));
    let mut clauses = Vec::new();
    let complete = collect_clauses(selector, edge_children, &mut clauses, &mut work)?;
    let mut pairs = Examples::default();
    let (mut total, mut convex, mut concave) = (0, 0, 0);
    EdgeSelector::visit_edges(mesh, &mut work, |_, target, work| {
        let angle = target.angle(work)?;
        total += 1;
        convex += usize::from(angle > FLAT_ANGLE_TOLERANCE_DEG);
        concave += usize::from(angle < -FLAT_ANGLE_TOLERANCE_DEG);
        if target.is_boolean_seam() {
            seam_pairs(
                mesh,
                target.pair.map(|half| half.face),
                origin,
                &mut pairs,
                work,
            )?;
        }
        for clause in &mut clauses {
            clause.matches += usize::from(clause.selector.matches(target, work)?);
            if let Some(threshold) = dihedral_threshold(clause.selector) {
                let angle = angle.abs();
                if clause.observed.is_none_or(|old| {
                    let change = (angle - threshold)
                        .abs()
                        .total_cmp(&(old - threshold).abs());
                    change.is_lt() || (change.is_eq() && angle < old)
                }) {
                    clause.observed = Some(angle);
                }
            }
        }
        Ok(())
    })?;
    let mut report = format!("total_manifold_edges={total}, convex={convex}, concave={concave}");
    write_counts(&mut report, &clauses, complete, |clause| {
        let mut label = format!("{}={}", edge_label(clause.selector), clause.matches);
        if let (Some(angle), Some(threshold)) =
            (clause.observed, dihedral_threshold(clause.selector))
        {
            let _ = write!(
                label,
                " (closest_dihedral_angle_deg={angle:.6}, threshold_deg={threshold})"
            );
        }
        label
    });
    pairs.write(&mut report, "available BooleanSeam pairs", |[a, b]| {
        format!("({}, {})", quoted(a), quoted(b))
    });
    Ok(report)
}

fn face_origins<'a>(
    mesh: &'a PolyMesh,
    face: &'a Face,
    implicit: Option<&'a str>,
) -> impl Iterator<Item = &'a str> {
    let (ids, implicit) = match &face.meta.origins {
        OriginSet::Unassigned => (&[][..], implicit),
        OriginSet::Assigned(ids) => (ids.as_slice(), None),
    };
    implicit
        .into_iter()
        .chain(ids.iter().filter_map(|&id| mesh.origins.resolve(id)))
}

fn seam_pairs<'a>(
    mesh: &'a PolyMesh,
    faces: [FaceId; 2],
    origin: &'a str,
    pairs: &mut Examples<[&'a str; 2]>,
    work: &mut SelectionWork<'_>,
) -> Result<(), ModelError> {
    let faces = faces.map(|id| &mesh.faces[id.0 as usize]);
    let mut exclusive: [Examples<&str>; 2] = Default::default();
    for (i, face) in faces.into_iter().enumerate() {
        for name in face_origins(mesh, face, Some(origin)) {
            work.step()?;
            if has_origin(mesh, faces[1 - i], name, work)? {
                if i == 0 {
                    pairs.insert([name, name]);
                }
            } else {
                exclusive[i].insert(name);
            }
        }
    }
    // OnSeam accepts shared names paired with themselves, or one exclusive name from each side.
    for &a in exclusive[0].items() {
        for &b in exclusive[1].items() {
            work.step()?;
            pairs.insert([a.min(b), a.max(b)]);
        }
    }
    pairs.truncated |=
        exclusive.iter().all(|list| list.len != 0) && exclusive.iter().any(|list| list.truncated);
    Ok(())
}

struct Clause<'a, T> {
    selector: &'a T,
    matches: usize,
    observed: Option<f64>,
}

fn collect_clauses<'a, T>(
    selector: &'a T,
    children: fn(&T) -> &[T],
    clauses: &mut Vec<Clause<'a, T>>,
    work: &mut SelectionWork<'_>,
) -> Result<bool, ModelError> {
    if clauses.len() == MAX_CLAUSES {
        return Ok(false);
    }
    work.push(
        clauses,
        Clause {
            selector,
            matches: 0,
            observed: None,
        },
    )?;
    for child in children(selector) {
        if !collect_clauses(child, children, clauses, work)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn write_counts<T>(
    report: &mut String,
    clauses: &[Clause<'_, T>],
    complete: bool,
    render: impl Fn(&Clause<'_, T>) -> String,
) {
    report.push_str(", selector counts [");
    for (i, clause) in clauses.iter().enumerate() {
        if i > 0 {
            report.push_str(", ");
        }
        report.push_str(&render(clause));
    }
    report.push_str(if complete { "]" } else { ", …]" });
}

fn face_children(selector: &FaceSelector) -> &[FaceSelector] {
    match selector {
        FaceSelector::And(children) | FaceSelector::Or(children) => children,
        FaceSelector::Not(child) => std::slice::from_ref(child.as_ref()),
        _ => &[],
    }
}

fn edge_children(selector: &EdgeSelector) -> &[EdgeSelector] {
    match selector {
        EdgeSelector::And(children) | EdgeSelector::Or(children) => children,
        EdgeSelector::Not(child) => std::slice::from_ref(child.as_ref()),
        _ => &[],
    }
}

fn face_label(selector: &FaceSelector) -> String {
    match selector {
        FaceSelector::All => "all",
        FaceSelector::Top => "top",
        FaceSelector::Bottom => "bottom",
        FaceSelector::Sides => "sides",
        FaceSelector::FromPart(name) => return format!("from_part({})", quoted(name)),
        FaceSelector::Facing { .. } => "facing",
        FaceSelector::InBox { .. } => "in_box",
        FaceSelector::Tag(name) => return format!("tag({})", quoted(name)),
        FaceSelector::Material(slot) => return format!("material({})", slot.0),
        FaceSelector::Unpainted => "unpainted",
        FaceSelector::AreaGt(_) => "area_gt",
        FaceSelector::And(_) => "and",
        FaceSelector::Or(_) => "or",
        FaceSelector::Not(_) => "not",
    }
    .into()
}

fn edge_label(selector: &EdgeSelector) -> String {
    match selector {
        EdgeSelector::All => "all",
        EdgeSelector::BooleanSeam => "boolean_seam",
        EdgeSelector::OnSeam { a, b } => return format!("on_seam({}, {})", quoted(a), quoted(b)),
        EdgeSelector::Sharp => "sharp",
        EdgeSelector::Vertical => "vertical",
        EdgeSelector::Horizontal => "horizontal",
        EdgeSelector::TopRim => "top_rim",
        EdgeSelector::BottomRim => "bottom_rim",
        EdgeSelector::DihedralAngleGt(_) => "dihedral_angle_gt",
        EdgeSelector::Convex => "convex",
        EdgeSelector::Concave => "concave",
        EdgeSelector::FaceTag { tag, .. } => return format!("face_tag({})", quoted(tag)),
        EdgeSelector::And(_) => "and",
        EdgeSelector::Or(_) => "or",
        EdgeSelector::Not(_) => "not",
    }
    .into()
}

fn dihedral_threshold(selector: &EdgeSelector) -> Option<f64> {
    match selector {
        EdgeSelector::DihedralAngleGt(threshold) => Some(*threshold),
        EdgeSelector::Sharp => Some(SHARP_ANGLE_DEG),
        _ => None,
    }
}

struct Examples<T> {
    sorted: [T; MAX_EXAMPLES],
    len: usize,
    truncated: bool,
}

impl<T: Default + Copy> Default for Examples<T> {
    fn default() -> Self {
        Self {
            sorted: [T::default(); MAX_EXAMPLES],
            len: 0,
            truncated: false,
        }
    }
}

impl<T: Ord + Copy> Examples<T> {
    fn items(&self) -> &[T] {
        &self.sorted[..self.len]
    }

    fn insert(&mut self, value: T) {
        let Err(index) = self.items().binary_search(&value) else {
            return;
        };
        self.truncated |= self.len == MAX_EXAMPLES;
        if index < MAX_EXAMPLES {
            let end = self.len.min(MAX_EXAMPLES - 1);
            self.sorted.copy_within(index..end, index + 1);
            self.sorted[index] = value;
            self.len = (self.len + 1).min(MAX_EXAMPLES);
        }
    }

    fn write(&self, out: &mut String, label: &str, render: impl Fn(&T) -> String) {
        let _ = write!(out, ", {label}=[");
        for (i, value) in self.items().iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push_str(&render(value));
        }
        out.push_str(if self.truncated { ", …]" } else { "]" });
    }
}

fn quoted(name: &str) -> String {
    let end = name.floor_char_boundary(64);
    let suffix = if end < name.len() { "…" } else { "" };
    format!("{:?}{suffix}", &name[..end])
}
