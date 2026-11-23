#![allow(
    clippy::result_large_err,
    reason = "resource failures propagate inline without rejection-path allocation"
)]

use super::lean::SelectionCursor;
use super::{NormalOrientation, Selection, TangentPolicy, TrianglePreparationOptions};
use crate::normals::input::{
    self as normals_input, GeneratedNormals, NormalInput, SharedContributions,
};
use crate::normals::kernel::{Action as NormalAction, BoundPositions};
use crate::operation::runtime::{ActiveRuntime, ScratchVec, run_unit};
use crate::operation::{PostProcessDimension, PostProcessOwner};
use crate::triangulate::input::{self as triangulate_input, Origins};
use crate::{
    ExistingNormals, ExistingTangents, NormalMode, PostProcessCause, SceneEditCompileError,
    TangentNormalSelection,
};
use baozi_core::__scene_integration::integration::{
    SceneGeometryPlanStorage, SceneGeometryReplacement, SceneTriangleOriginBuffers,
};
use baozi_core::{
    AttributeData, AttributeDomain, AttributeRef, AttributeSemanticRef, FrontFaceWinding,
    LogicalMeshId, PrimitiveId, PrimitiveRef, SceneLookupError, TopologyKind, ValidatedScene,
};

#[cfg(test)]
pub(super) mod selection_tests;
// Validated logical meshes own nonempty primitive ranges, so each next() is bounded.
pub(super) fn scene_primitives<'scene>(
    scene: &'scene ValidatedScene,
) -> impl Iterator<Item = PrimitiveRef<'scene>> + use<'scene> {
    scene.meshes().flat_map(|mesh| mesh.primitives())
}

pub(super) struct BoundPrimitive<'scene> {
    pub primitive: PrimitiveRef<'scene>,
    pub topology: TopologyKind,
    pub faces: u32,
    pub spatial: Option<SpatialBindings<'scene>>,
}

#[derive(Default)]
pub(super) struct SpatialBindings<'scene> {
    positions: Option<AttributeRef<'scene>>,
    selected_normal: Option<AttributeRef<'scene>>,
    selected_normal_count: usize,
    normal_count: usize,
    tangent_count: usize,
    normal_wide: bool,
    tangent_wide: bool,
}

impl<'scene> SpatialBindings<'scene> {
    pub(super) fn bind(
        &mut self,
        attribute: AttributeRef<'scene>,
        options: TrianglePreparationOptions,
    ) {
        match attribute.semantic() {
            AttributeSemanticRef::Position => self.positions = Some(attribute),
            AttributeSemanticRef::Normal => {
                self.normal_count += 1;
                self.normal_wide |= is_wide(attribute);
                if let TangentPolicy::Generate(t) = options.tangents {
                    let selected = match t.normal_selection {
                        TangentNormalSelection::Domain(domain) => domain == attribute.domain(),
                        TangentNormalSelection::UniquePerPrimitive => {
                            matches!(
                                attribute.domain(),
                                AttributeDomain::Vertex
                                    | AttributeDomain::Corner
                                    | AttributeDomain::Face
                            ) && attribute.lanes() == 3
                                && floating(attribute)
                        }
                    };
                    if selected {
                        self.selected_normal_count += 1;
                        self.selected_normal = Some(attribute);
                    }
                }
            }
            AttributeSemanticRef::Tangent => {
                self.tangent_count += 1;
                self.tangent_wide |= is_wide(attribute);
            }
            _ => unreachable!("the spatial attribute reader yields only spatial fields"),
        }
    }

    pub(super) fn changes(&self, options: TrianglePreparationOptions) -> bool {
        options
            .normals
            .is_some_and(|o| self.normal_count == 0 || o.existing == ExistingNormals::Replace)
            || match options.tangents {
                TangentPolicy::Preserve => false,
                TangentPolicy::Remove => self.tangent_count != 0,
                TangentPolicy::Generate(t) => {
                    self.tangent_count == 0 || t.existing == ExistingTangents::Replace
                }
            }
    }
}

/// Only changed primitives enter Core; preparation owns the complete observed selection count.
pub(super) struct PreparedSelection {
    pub changed: SceneGeometryPlanStorage<PostProcessOwner, PostProcessDimension>,
    pub selected_count: usize,
}

pub(super) fn prepare<'scene, I: Iterator<Item = PrimitiveRef<'scene>>>(
    scene: &'scene ValidatedScene,
    discovery: super::lean::Discovery<'scene, '_, I>,
    selection: Selection<'_>,
    options: TrianglePreparationOptions,
    operation: &mut ActiveRuntime<'_>,
) -> Result<PreparedSelection, PostProcessCause> {
    let super::lean::Discovery {
        first,
        mut selected,
    } = discovery;
    let selected_count = selected.len();
    // This is the first storage admission: the host-covered Vec keeps its original backing.
    selected.adopt(operation)?;
    let mut first = Some(first);
    let mut shared: Option<SharedNormals<'scene>> = None;
    let changed = SceneGeometryPlanStorage::try_collect(operation, |operation| {
        loop {
            let BoundPrimitive {
                primitive,
                topology,
                faces,
                spatial,
            } = match first.take() {
                Some(first) => first,
                None => {
                    let Some(primitive) = selected.next(scene, operation)? else {
                        if let Some((_, cause)) = shared.take().and_then(|pending| pending.failure)
                        {
                            return Err(cause);
                        }
                        return Ok::<_, PostProcessCause>(None);
                    };
                    let (topology, faces) =
                        run_unit(operation, || (primitive.topology(), primitive.face_count()))?;
                    if !selection.prepares(topology, options.lowering)?
                        || faces == 0
                        || topology == TopologyKind::TriangleList
                            && options.normals.is_none()
                            && options.tangents == TangentPolicy::Preserve
                    {
                        continue;
                    }
                    BoundPrimitive {
                        primitive,
                        topology,
                        faces,
                        spatial: None,
                    }
                }
            };
            let spatial = match spatial {
                Some(spatial) => spatial,
                None => {
                    let mut spatial = SpatialBindings::default();
                    #[cfg(test)]
                    selection_tests::binding_started(primitive.id());
                    for attribute in primitive.spatial_attributes() {
                        run_unit(operation, || spatial.bind(attribute, options))?;
                    }
                    if topology == TopologyKind::TriangleList && !spatial.changes(options) {
                        continue;
                    }
                    spatial
                }
            };
            // Only actual replacements require Position and dependency qualification.
            let target = run_unit(operation, || primitive.id())?;
            let SpatialBindings {
                positions,
                selected_normal,
                selected_normal_count,
                normal_count,
                tangent_count,
                normal_wide,
                tangent_wide,
            } = spatial;
            let tangent_options = match options.tangents {
                TangentPolicy::Generate(t) => Some(t),
                _ => None,
            };
            let positions = require_positions(positions)?;
            let generate_normal = options
                .normals
                .is_some_and(|o| normal_count == 0 || o.existing == ExistingNormals::Replace);
            if generate_normal && normal_count > 1 {
                return Err(PostProcessCause::MultipleNormalFields);
            }
            let generate_tangent = tangent_options
                .is_some_and(|t| tangent_count == 0 || t.existing == ExistingTangents::Replace);
            if (generate_tangent || options.tangents == TangentPolicy::Remove) && tangent_count > 1
            {
                return Err(PostProcessCause::MultipleTangentFields);
            }
            if generate_normal
                && tangent_count != 0
                && !generate_tangent
                && options.tangents != TangentPolicy::Remove
            {
                return Err(PostProcessCause::InvalidatedTangent);
            }
            let remove_tangents = tangent_count != 0 && options.tangents == TangentPolicy::Remove;
            let smooth = generate_normal
                && options
                    .normals
                    .is_some_and(|o| o.mode == NormalMode::Smooth);
            if smooth
                && shared.is_none()
                && selected_count > 1
                && primitive.index_in_mesh() + 1 < primitive.mesh().primitive_count()
                && let Some(member) = run_unit(operation, || SmoothingBinding::bind(primitive))?
            {
                shared = SharedNormals::project(
                    scene, &selected, member, selection, options, operation,
                )?;
            }
            let shared_output = if let Some(run) = &mut shared {
                let output = run.take(target, operation)?;
                if run.next == run.members.values().len() && run.failure.is_none() {
                    shared = None;
                }
                output
            } else {
                None
            };
            let (projection, mut normals) = if let Some((projection, normals)) = shared_output {
                (projection, Some(normals))
            } else {
                let projection = ProjectedTriangles::new(
                    primitive,
                    topology,
                    faces,
                    positions,
                    generate_normal,
                    operation,
                )?;
                let normals = if generate_normal {
                    let indices = projection.kernel_indices();
                    let groups = if smooth && projection.corners > 3 && indices.is_some() {
                        run_unit(operation, || face_smoothing_groups(primitive))??
                            .map(|groups| projection.project_groups(groups, operation))
                            .transpose()?
                    } else {
                        None
                    };
                    let source = NormalInput::projected(
                        positions,
                        indices,
                        groups.as_ref().map(ProjectedGroups::values),
                        projection.corners,
                        options.normals.expect("requested normals").mode,
                        normal_wide || is_wide(positions),
                    );
                    Some(normals_input::generate(source, operation)?)
                } else {
                    None
                };
                (projection, normals)
            };
            let ProjectedTriangles {
                origins,
                indices,
                projected_indices,
                corners,
            } = projection;
            if generate_tangent && origins.is_some() && projected_indices.is_none() {
                operation.checkpoint()?;
            }
            drop(projected_indices);
            if let Some(normals) = &mut normals {
                let reverse = match options.orientation {
                    NormalOrientation::StoredOrder => false,
                    NormalOrientation::SceneFrontFace { assume_unknown } => {
                        let winding = run_unit(operation, || scene.space().front_face_winding)?;
                        let winding = if winding == FrontFaceWinding::Unknown {
                            assume_unknown.unwrap_or(FrontFaceWinding::Unknown)
                        } else {
                            winding
                        };
                        match winding {
                            FrontFaceWinding::Clockwise => true,
                            FrontFaceWinding::CounterClockwise => false,
                            _ => return Err(PostProcessCause::UnknownFrontFace),
                        }
                    }
                };
                normals.orient(reverse, operation)?;
            }
            let normal_domain = normals.as_ref().map_or_else(
                || selected_normal.map_or(AttributeDomain::Corner, |normal| normal.domain()),
                |normals| normals.domain(),
            );
            let tangents = if generate_tangent {
                let t = tangent_options.expect("requested tangents");
                if normals.is_none() && selected_normal_count > 1 {
                    return Err(PostProcessCause::AmbiguousNormalField {
                        primitive: target,
                        count: selected_normal_count,
                    });
                }
                if !matches!(
                    t.uv_domain,
                    AttributeDomain::Vertex | AttributeDomain::Corner
                ) {
                    return Err(PostProcessCause::UnsupportedTangentDomain);
                }
                let selected_uv = run_unit(operation, || {
                    primitive.attribute(AttributeSemanticRef::Texcoord(t.uv_set), t.uv_domain)
                })?;
                let uvs = selected_uv
                    .filter(|a| a.lanes() == 2 && floating(*a))
                    .ok_or(PostProcessCause::UvField)?;
                let source_normal = match &normals {
                    Some(n) => crate::tangents::input::ProjectedNormals::Generated(n),
                    None => crate::tangents::input::ProjectedNormals::Authored(
                        selected_normal
                            .filter(|a| a.lanes() == 3 && floating(*a))
                            .ok_or(PostProcessCause::NormalField)?,
                    ),
                };
                let source = crate::tangents::input::TangentInput::projected(
                    corners,
                    indices,
                    positions,
                    source_normal,
                    uvs,
                    origins.as_ref().map(Origins::view),
                    tangent_wide,
                    operation,
                )?;
                Some(
                    crate::tangents::input::generate(source, operation)
                        .map_err(|cause| tangent_source_error(cause, target, origins.as_ref()))?,
                )
            } else {
                None
            };
            #[cfg(test)]
            super::cleanup_tests::before_prepared_output(
                operation,
                target,
                origins.as_ref(),
                &selected,
            )?;
            let replacement = SceneGeometryReplacement {
                target,
                origins: origins.map(|origins| SceneTriangleOriginBuffers {
                    triangles: origins.triangles.into_storage(),
                    face_offsets: origins.face_offsets.into_storage(),
                }),
                normals: normals.map(|normals| normals.into_buffer()),
                tangents: tangents.map(|tangents| tangents.into_buffer()),
                remove_tangents,
                normal_domain,
                uv_set: tangent_options.map_or(0, |t| t.uv_set),
                uv_domain: tangent_options.map_or(AttributeDomain::Vertex, |t| t.uv_domain),
            };
            #[cfg(test)]
            super::cleanup_tests::capture_replacement(&replacement);
            return Ok(Some(replacement));
        }
    })?;
    Ok(PreparedSelection {
        changed,
        selected_count,
    })
}

struct ProjectedTriangles<'scene> {
    origins: Option<Origins>,
    indices: Option<&'scene [u32]>,
    projected_indices: Option<ScratchVec<u32>>,
    corners: u32,
}

impl<'scene> ProjectedTriangles<'scene> {
    fn new(
        primitive: PrimitiveRef<'scene>,
        topology: TopologyKind,
        faces: u32,
        positions: AttributeRef<'scene>,
        project_indices: bool,
        operation: &mut ActiveRuntime<'_>,
    ) -> Result<Self, PostProcessCause> {
        let (corners, indices, sizes) = run_unit(operation, || {
            (
                primitive.corner_count(),
                primitive.indices(),
                primitive.polygon_face_sizes(),
            )
        })?;
        let origins = if topology == TopologyKind::TriangleList {
            None
        } else if topology == TopologyKind::Polygons {
            let polygon = triangulate_input::projected(
                positions,
                sizes.ok_or(SceneEditCompileError::InvalidSource)?,
                indices,
                operation,
            )?;
            Some(triangulate_input::build_origins(polygon, operation)?)
        } else {
            let mut triangles = ScratchVec::new(operation, faces as usize)?;
            let mut face_offsets = ScratchVec::new(operation, faces as usize + 1)?;
            for f in 0..faces {
                run_unit(operation, || {
                    triangles.values_mut().push(match topology {
                        TopologyKind::TriangleFan => [f + 1, f + 2, 0],
                        _ if f % 2 == 0 => [f, f + 1, f + 2],
                        _ => [f, f + 2, f + 1],
                    });
                    face_offsets.values_mut().push(f);
                })?;
            }
            run_unit(operation, || face_offsets.values_mut().push(faces))?;
            Some(Origins {
                triangles,
                face_offsets,
            })
        };
        let (corners, projected_indices) = if let Some(origins) = &origins {
            let count = origins
                .triangles
                .values()
                .len()
                .checked_mul(3)
                .ok_or(PostProcessCause::SizeOverflow)?;
            let corners = u32::try_from(count).map_err(|_| PostProcessCause::SizeOverflow)?;
            let projected_indices = if project_indices {
                let mut projected = ScratchVec::new(operation, count)?;
                for triangle in origins.triangles.values() {
                    for &corner in triangle {
                        let vertex = run_unit(operation, || {
                            indices.map_or(corner, |ids| ids[corner as usize])
                        })?;
                        run_unit(operation, || projected.values_mut().push(vertex))?;
                    }
                }
                Some(projected)
            } else {
                None
            };
            (corners, projected_indices)
        } else {
            (corners, None)
        };
        Ok(Self {
            origins,
            indices,
            projected_indices,
            corners,
        })
    }

    fn kernel_indices(&self) -> Option<&[u32]> {
        self.projected_indices
            .as_ref()
            .map(|p| p.values().as_slice())
            .or(self.indices)
    }

    fn project_groups(
        &self,
        groups: &'scene [u32],
        operation: &mut ActiveRuntime<'_>,
    ) -> Result<ProjectedGroups<'scene>, PostProcessCause> {
        let Some(origins) = &self.origins else {
            return Ok(ProjectedGroups::Scene(groups));
        };
        let mut projected = ScratchVec::new(operation, self.corners as usize / 3)?;
        for (face, interval) in origins.face_offsets.values().windows(2).enumerate() {
            for _ in interval[0]..interval[1] {
                run_unit(operation, || projected.values_mut().push(groups[face]))?;
            }
        }
        Ok(ProjectedGroups::Scratch(projected))
    }
}

enum ProjectedGroups<'scene> {
    Scene(&'scene [u32]),
    Scratch(ScratchVec<u32>),
}

impl ProjectedGroups<'_> {
    fn values(&self) -> &[u32] {
        match self {
            Self::Scene(values) => values,
            Self::Scratch(values) => values.values(),
        }
    }
}

fn face_smoothing_groups(primitive: PrimitiveRef<'_>) -> Result<Option<&[u32]>, PostProcessCause> {
    let Some(attribute) =
        primitive.attribute(AttributeSemanticRef::SmoothingGroup, AttributeDomain::Face)
    else {
        return Ok(None);
    };
    let AttributeData::DenseU32 { lanes: 1, values } = attribute.data() else {
        return Err(PostProcessCause::SmoothingGroups);
    };
    Ok(Some(values))
}

#[derive(Clone, Copy)]
struct SmoothingBinding<'scene> {
    primitive: PrimitiveRef<'scene>,
    vertices: &'scene [[u32; 2]],
    groups: &'scene [u32],
}

impl<'scene> SmoothingBinding<'scene> {
    fn bind(primitive: PrimitiveRef<'scene>) -> Option<Self> {
        let attribute = primitive.attribute(
            AttributeSemanticRef::SmoothingVertex,
            AttributeDomain::Vertex,
        )?;
        let AttributeData::DenseU32 { lanes: 2, values } = attribute.data() else {
            return None;
        };
        let vertices = values.as_chunks::<2>().0;
        let groups = face_smoothing_groups(primitive).ok()??;
        Some(Self {
            primitive,
            vertices,
            groups,
        })
    }

    fn project(
        self,
        index: usize,
        operation: &mut ActiveRuntime<'_>,
    ) -> Result<SharedMember<'scene>, PostProcessCause> {
        let primitive = self.primitive;
        let (target, topology, faces, positions, normal_wide) = run_unit(operation, || {
            (
                primitive.id(),
                primitive.topology(),
                primitive.face_count(),
                primitive.positions(),
                normal_fields(primitive).any(is_wide),
            )
        })?;
        let positions = require_positions(positions)?;
        let triangles =
            ProjectedTriangles::new(primitive, topology, faces, positions, true, operation)?;
        let groups = triangles.project_groups(self.groups, operation)?;
        let wide_positions = is_wide(positions);
        Ok(SharedMember {
            target,
            positions,
            vertices: self.vertices,
            wide: normal_wide || wide_positions,
            shared: false,
            component_parent: index,
            component_rank: 0,
            component_maximum: wide_positions.then_some(0.0),
            triangles: Some(triangles),
            groups: Some(groups),
            normals: None,
        })
    }
}

fn normal_fields(primitive: PrimitiveRef<'_>) -> impl Iterator<Item = AttributeRef<'_>> {
    [
        AttributeDomain::Vertex,
        AttributeDomain::Corner,
        AttributeDomain::Face,
    ]
    .into_iter()
    .filter_map(move |domain| primitive.normals(domain))
}

struct SharedMember<'scene> {
    target: PrimitiveId,
    positions: AttributeRef<'scene>,
    vertices: &'scene [[u32; 2]],
    wide: bool,
    shared: bool,
    component_parent: usize,
    component_rank: u8,
    component_maximum: Option<f64>,
    triangles: Option<ProjectedTriangles<'scene>>,
    groups: Option<ProjectedGroups<'scene>>,
    normals: Option<GeneratedNormals>,
}

impl SharedMember<'_> {
    fn source(&self) -> (NormalInput<'_>, &[[u32; 2]]) {
        let triangles = self.triangles.as_ref().expect("projected shared input");
        let groups = self.groups.as_ref().expect("shared smoothing groups");
        let source = NormalInput::projected(
            self.positions,
            triangles.kernel_indices(),
            Some(groups.values()),
            triangles.corners,
            NormalMode::Smooth,
            self.wide,
        );
        (source, self.vertices)
    }
}

fn shared_component_root(members: &[SharedMember<'_>], mut index: usize) -> usize {
    loop {
        let parent = members[index].component_parent;
        if parent == index {
            return index;
        }
        index = parent;
    }
}

fn join_shared_components(members: &mut [SharedMember<'_>], left: usize, right: usize) {
    let mut root = shared_component_root(members, left);
    let mut child = shared_component_root(members, right);
    if root == child {
        return;
    }
    if members[root].component_rank < members[child].component_rank {
        std::mem::swap(&mut root, &mut child);
    }
    if members[root].component_rank == members[child].component_rank {
        members[root].component_rank += 1;
    }
    members[child].component_parent = root;
    members[root].component_maximum = members[root]
        .component_maximum
        .or(members[child].component_maximum);
}

fn measure_shared_components(
    members: &mut [SharedMember<'_>],
    root_steps: u8,
    operation: &mut ActiveRuntime<'_>,
) -> Result<(), PostProcessCause> {
    let action = NormalAction::SharedComponentRoot { root_steps };
    for index in 0..members.len() {
        operation.begin_action(action.control_cost())?;
        let component = if members[index].shared {
            let root = shared_component_root(members, index);
            members[index].component_parent = root;
            members[root]
                .component_maximum
                .map(|maximum| (root, maximum))
        } else {
            None
        };
        operation.complete_action()?;
        if let Some((root, previous)) = component {
            let maximum = members[index]
                .source()
                .0
                .shared_position_maximum(operation)?;
            run_unit(operation, || {
                members[root].component_maximum = Some(previous.max(maximum));
            })?;
        }
    }
    Ok(())
}

struct SharedNormals<'scene> {
    members: ScratchVec<SharedMember<'scene>>,
    next: usize,
    failure: Option<(PrimitiveId, PostProcessCause)>,
}

impl<'scene> SharedNormals<'scene> {
    #[inline(never)]
    fn project<I: Iterator<Item = PrimitiveRef<'scene>>>(
        scene: &'scene ValidatedScene,
        selected: &SelectionCursor<'scene, '_, I>,
        first: SmoothingBinding<'scene>,
        selection: Selection<'_>,
        options: TrianglePreparationOptions,
        operation: &mut ActiveRuntime<'_>,
    ) -> Result<Option<Self>, PostProcessCause> {
        let mesh = first.primitive.id().logical_mesh();
        let following = || selected.following(scene, first.primitive);
        // Admit the exact number of participants after confirming the mesh has multiple members.
        let mut count = 1;
        visit_shared_members(following(), mesh, selection, options, operation, |_, _| {
            count += 1;
            Ok(())
        })?;
        if count == 1 {
            return Ok(None);
        }
        let mut members = ScratchVec::new(operation, count)?;
        let mut wide_positions = false;
        let mut project = |member: SmoothingBinding<'scene>,
                           operation: &mut ActiveRuntime<'_>|
         -> Result<(), PostProcessCause> {
            let member = member.project(members.values().len(), operation)?;
            run_unit(operation, || {
                wide_positions |= member.component_maximum.is_some();
                members.values_mut().push(member);
            })?;
            Ok(())
        };
        // A failed projection leaves shared inputs incomplete for the mesh.
        project(first, operation)?;
        visit_shared_members(following(), mesh, selection, options, operation, project)?;

        let mut pending = Self {
            members,
            next: 0,
            failure: None,
        };
        let members = &mut pending.members;
        let Some(mut contributions) = SharedContributions::group(
            members.values().iter().map(SharedMember::source),
            operation,
        )?
        else {
            return Ok(Some(pending));
        };
        let mut sharing_count = 0;
        let root_steps = wide_positions.then(|| count.ilog2() as u8 + 1);
        contributions.mark_shared(operation, root_steps, |left, right| {
            let members = members.values_mut();
            for index in [left, right] {
                let member = &mut members[index];
                if !member.shared {
                    member.shared = true;
                    sharing_count += 1;
                }
            }
            if root_steps.is_some() {
                join_shared_components(members, left, right);
            }
        })?;
        if sharing_count == 0 {
            return Ok(Some(pending));
        }
        if let Some(root_steps) = root_steps {
            measure_shared_components(members.values_mut(), root_steps, operation)?;
        }
        let mut face_start = 0;
        for index in 0..count {
            let (corners, shares, maximum) = run_unit(operation, || {
                let members = members.values();
                let member = &members[index];
                let triangles = member.triangles.as_ref().expect("projected shared input");
                let maximum = members[member.component_parent].component_maximum;
                (triangles.corners, member.shared, maximum)
            })?;
            let face_end = face_start + corners as usize / 3;
            if shares {
                let scale = normals_input::shared_scale(maximum, operation)?;
                let member = &mut members.values_mut()[index];
                let (source, rows) = member.source();
                if contributions.evaluate_member(
                    face_start..face_end,
                    source,
                    rows,
                    scale,
                    operation,
                )? {
                    drop(run_unit(operation, || member.groups.take())?);
                    member.normals =
                        Some(GeneratedNormals::shared(corners, member.wide, operation)?);
                }
            }
            face_start = face_end;
        }
        if sharing_count != count {
            contributions.retain_shared(operation, |index| members.values()[index].shared)?;
        }
        pending.failure = contributions
            .finish(
                operation,
                members.values_mut(),
                |member| BoundPositions::new(member.positions),
                |member, corner, normal| {
                    member
                        .normals
                        .as_mut()
                        .expect("shared normal output")
                        .write_shared_row(corner, normal);
                },
            )?
            .map(|(member, cause)| {
                let target = members.values()[member].target;
                members.values_mut().truncate(member);
                (target, cause.into())
            });
        Ok(Some(pending))
    }

    #[inline(never)]
    fn take(
        &mut self,
        target: PrimitiveId,
        operation: &mut ActiveRuntime<'_>,
    ) -> Result<Option<(ProjectedTriangles<'scene>, GeneratedNormals)>, PostProcessCause> {
        if let Some((_, cause)) = self.failure.take_if(|(failed, _)| *failed == target) {
            return Err(cause);
        }
        let Some(member) = self.members.values_mut().get_mut(self.next) else {
            return Ok(None);
        };
        if !run_unit(operation, || member.target == target)? {
            return Ok(None);
        }
        let normals = match member.normals.take() {
            Some(normals) => normals,
            None => {
                let normals = normals_input::generate(member.source().0, operation)?;
                drop(run_unit(operation, || member.groups.take())?);
                normals
            }
        };
        let triangles = run_unit(operation, || {
            self.next += 1;
            member.triangles.take().expect("projected shared input")
        })?;
        Ok(Some((triangles, normals)))
    }
}

fn visit_shared_members<'scene>(
    mut candidates: impl Iterator<Item = Result<PrimitiveRef<'scene>, SceneLookupError>>,
    mesh: LogicalMeshId,
    selection: Selection<'_>,
    options: TrianglePreparationOptions,
    operation: &mut ActiveRuntime<'_>,
    mut visit: impl FnMut(
        SmoothingBinding<'scene>,
        &mut ActiveRuntime<'_>,
    ) -> Result<(), PostProcessCause>,
) -> Result<(), PostProcessCause> {
    let existing = options.normals.expect("shared normals requested").existing;
    while let Some(candidate) = run_unit(operation, || candidates.next())? {
        let candidate = candidate.map_err(PostProcessCause::Target)?;
        if run_unit(operation, || candidate.id().logical_mesh() != mesh)? {
            break;
        }
        let member: Result<_, PostProcessCause> = run_unit(operation, || {
            if !selection.prepares(candidate.topology(), options.lowering)?
                || candidate.face_count() == 0
            {
                return Ok(None);
            }
            Ok(SmoothingBinding::bind(candidate).filter(|_| {
                let normal_count = normal_fields(candidate).count();
                normal_count == 0 || normal_count == 1 && existing == ExistingNormals::Replace
            }))
        })?;
        let Ok(member) = member else {
            // The main traversal owns this target's topology failure in canonical order.
            break;
        };
        if let Some(member) = member {
            visit(member, operation)?;
        }
    }
    Ok(())
}

fn require_positions(
    positions: Option<AttributeRef<'_>>,
) -> Result<AttributeRef<'_>, PostProcessCause> {
    positions
        .filter(|a| a.domain() == AttributeDomain::Vertex && a.lanes() == 3 && floating(*a))
        .ok_or(PostProcessCause::Positions)
}

fn floating(a: AttributeRef<'_>) -> bool {
    matches!(
        a.data(),
        AttributeData::DenseF32 { .. }
            | AttributeData::DenseF64 { .. }
            | AttributeData::SparseF32 { .. }
            | AttributeData::SparseF64 { .. }
    )
}

fn tangent_source_error(
    cause: PostProcessCause,
    primitive: PrimitiveId,
    origins: Option<&Origins>,
) -> PostProcessCause {
    let (origins, issue) = match (origins, cause) {
        (Some(origins), PostProcessCause::Tangent(issue)) => (origins, issue),
        (_, cause) => return cause,
    };
    let output_corner = match &issue {
        crate::TangentIssue::ZeroNormal { corner }
        | crate::TangentIssue::DegenerateFrame { corner }
        | crate::TangentIssue::NonFiniteInput { corner }
        | crate::TangentIssue::InvalidOutput { corner }
        | crate::TangentIssue::Numerical { corner, .. } => *corner,
        _ => return PostProcessCause::Tangent(issue),
    };
    match origins.triangles.values().get(output_corner / 3) {
        Some(triangle) => PostProcessCause::TangentCorner {
            primitive,
            source_corner: triangle[output_corner % 3] as usize,
            output_corner,
            issue,
        },
        None => PostProcessCause::Tangent(issue),
    }
}

fn is_wide(a: AttributeRef<'_>) -> bool {
    matches!(
        a.data(),
        AttributeData::DenseF64 { .. } | AttributeData::SparseF64 { .. }
    )
}
