#![allow(
    clippy::result_large_err,
    reason = "resource failures propagate inline without rejection-path allocation"
)]

use super::lean::SelectionCursor;
use super::{
    NormalOrientation, Selection, TangentPolicy, TriangleLowering, TrianglePreparationOptions,
};
use crate::normals::input::{
    self as normals_input, GeneratedNormals, NormalInput, SharedContributions,
};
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
    PrimitiveId, PrimitiveRef, SceneLookupError, TopologyKind, ValidatedScene,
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
    pub(super) fn visit(
        &mut self,
        attributes: &mut impl Iterator<Item = AttributeRef<'scene>>,
        options: TrianglePreparationOptions,
    ) -> bool {
        let Some(attribute) = attributes.next() else {
            return false;
        };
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
            // Canonical order puts the bounded spatial prefix before every other field.
            _ => return false,
        }
        true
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
    let mut shared = SharedPreparation::Local;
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
                        shared.check_deferred(None)?;
                        return Ok::<_, PostProcessCause>(None);
                    };
                    let (topology, faces) =
                        run_unit(operation, || (primitive.topology(), primitive.face_count()))?;
                    BoundPrimitive {
                        primitive,
                        topology,
                        faces,
                        spatial: None,
                    }
                }
            };
            if !selection.prepares(topology, options.lowering)?
                || faces == 0
                || topology == TopologyKind::TriangleList
                    && options.normals.is_none()
                    && options.tangents == TangentPolicy::Preserve
            {
                continue;
            }
            let spatial = match spatial {
                Some(spatial) => spatial,
                None => {
                    let mut spatial = SpatialBindings::default();
                    let mut attributes = primitive.attributes();
                    #[cfg(test)]
                    selection_tests::binding_started(primitive.id());
                    while run_unit(operation, || spatial.visit(&mut attributes, options))? {}
                    spatial
                }
            };
            // Only actual replacements require Position and dependency qualification.
            if topology == TopologyKind::TriangleList && !spatial.changes(options) {
                continue;
            }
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
                && matches!(shared, SharedPreparation::Local)
                && selected_count > 1
                && primitive.index_in_mesh() + 1 < primitive.mesh().primitive_count()
                && let Some(member) = run_unit(operation, || ObjSmoothing::bind(primitive))?
                && primitive.index_in_mesh() + 1 < member.end
            {
                shared = SharedRun::project(scene, &selected, member, options, operation)?;
            }
            let shared_output = shared.take(target, operation)?;
            let (projection, mut normals) = if let Some((projection, normals)) = shared_output {
                (projection, Some(normals))
            } else {
                let projection =
                    ProjectedTriangles::new(primitive, topology, faces, positions, operation)?;
                let normals = if generate_normal {
                    let groups = if smooth {
                        run_unit(operation, || face_smoothing_groups(primitive))??
                            .map(|groups| projection.project_groups(groups, operation))
                            .transpose()?
                    } else {
                        None
                    };
                    let source = NormalInput::projected(
                        positions,
                        projection.kernel_indices(),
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
            shared.check_deferred(Some(target))?;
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
                    projection.corners,
                    projection.kernel_indices(),
                    positions,
                    source_normal,
                    uvs,
                    projection.origins.as_ref().map(Origins::view),
                    tangent_wide,
                    operation,
                )?;
                Some(
                    crate::tangents::input::generate(source, operation).map_err(|cause| {
                        tangent_source_error(cause, target, projection.origins.as_ref())
                    })?,
                )
            } else {
                None
            };
            let ProjectedTriangles {
                origins,
                projected_indices,
                ..
            } = projection;
            drop(projected_indices);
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
            let mut projected = ScratchVec::new(operation, count)?;
            for triangle in origins.triangles.values() {
                for &corner in triangle {
                    let vertex = run_unit(operation, || {
                        indices.map_or(corner, |ids| ids[corner as usize])
                    })?;
                    run_unit(operation, || projected.values_mut().push(vertex))?;
                }
            }
            (corners, Some(projected))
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
struct ObjSmoothing<'scene> {
    primitive: PrimitiveRef<'scene>,
    vertices: &'scene [[u32; 3]],
    groups: &'scene [u32],
    end: usize,
}

impl<'scene> ObjSmoothing<'scene> {
    fn bind(primitive: PrimitiveRef<'scene>) -> Option<Self> {
        if !matches!(
            primitive.topology(),
            TopologyKind::TriangleList | TopologyKind::Polygons
        ) {
            return None;
        }
        let attribute = primitive.attribute(
            AttributeSemanticRef::Custom("obj:smoothing_vertex"),
            AttributeDomain::Vertex,
        )?;
        let AttributeData::DenseU32 { lanes: 3, values } = attribute.data() else {
            return None;
        };
        let vertices = values.as_chunks::<3>().0;
        let end = vertices.first()?[2] as usize;
        if end <= primitive.index_in_mesh() || end > primitive.mesh().primitive_count() {
            return None;
        }
        let groups = face_smoothing_groups(primitive).ok()??;
        Some(Self {
            primitive,
            vertices,
            groups,
            end,
        })
    }

    fn project(
        self,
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
        let triangles = ProjectedTriangles::new(primitive, topology, faces, positions, operation)?;
        let groups = triangles.project_groups(self.groups, operation)?;
        Ok(SharedMember {
            target,
            positions,
            vertices: self.vertices,
            wide: normal_wide || is_wide(positions),
            shared: false,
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
    vertices: &'scene [[u32; 3]],
    wide: bool,
    shared: bool,
    triangles: Option<ProjectedTriangles<'scene>>,
    groups: Option<ProjectedGroups<'scene>>,
    normals: Option<GeneratedNormals>,
}

impl SharedMember<'_> {
    fn source(&self) -> (NormalInput<'_>, &[[u32; 3]]) {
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

struct SharedRun<'scene> {
    members: ScratchVec<SharedMember<'scene>>,
    next: usize,
}

enum SharedPreparation<'scene> {
    Local,
    Ready(SharedRun<'scene>),
    Deferred {
        error: Option<(PrimitiveId, PostProcessCause)>,
        replay_local: bool,
    },
}

impl<'scene> SharedPreparation<'scene> {
    fn defer_geometry(
        target: PrimitiveId,
        cause: PostProcessCause,
        replay_local: bool,
    ) -> Result<Self, PostProcessCause> {
        match cause {
            PostProcessCause::Positions
            | PostProcessCause::SizeOverflow
            | PostProcessCause::Compile(SceneEditCompileError::InvalidSource)
            | PostProcessCause::Polygon { .. }
            | PostProcessCause::Normal(_) => Ok(Self::Deferred {
                error: Some((target, cause)),
                replay_local,
            }),
            _ => Err(cause),
        }
    }

    fn check_deferred(&mut self, target: Option<PrimitiveId>) -> Result<(), PostProcessCause> {
        if let Self::Deferred { error, .. } = self
            && let Some((_, cause)) =
                error.take_if(|(failed, _)| target.is_none_or(|id| id == *failed))
        {
            return Err(cause);
        }
        Ok(())
    }

    fn take(
        &mut self,
        target: PrimitiveId,
        operation: &mut ActiveRuntime<'_>,
    ) -> Result<Option<(ProjectedTriangles<'scene>, GeneratedNormals)>, PostProcessCause> {
        if let Self::Deferred {
            replay_local: false,
            ..
        } = self
        {
            self.check_deferred(Some(target))?;
        }
        let Self::Ready(run) = self else {
            return Ok(None);
        };
        let output = run.take(target, operation)?;
        if run.next == run.members.values().len() {
            *self = Self::Local;
        }
        Ok(output)
    }
}

impl<'scene> SharedRun<'scene> {
    #[inline(never)]
    fn project<I: Iterator<Item = PrimitiveRef<'scene>>>(
        scene: &'scene ValidatedScene,
        selected: &SelectionCursor<'scene, '_, I>,
        first: ObjSmoothing<'scene>,
        options: TrianglePreparationOptions,
        operation: &mut ActiveRuntime<'_>,
    ) -> Result<SharedPreparation<'scene>, PostProcessCause> {
        let following = || selected.following(scene, first.primitive, first.end);
        // Admit the exact number of participants after confirming the run has multiple members.
        let mut count = 1;
        visit_shared_members(following(), first, options, operation, |_, _| {
            count += 1;
            Ok(())
        })?;
        if count == 1 {
            return Ok(SharedPreparation::Local);
        }
        let mut members = ScratchVec::new(operation, count)?;
        let mut projecting = first.primitive.id();
        let mut project = |member: ObjSmoothing<'scene>,
                           operation: &mut ActiveRuntime<'_>|
         -> Result<(), PostProcessCause> {
            projecting = member.primitive.id();
            let member = member.project(operation)?;
            run_unit(operation, || members.values_mut().push(member))?;
            Ok(())
        };
        if let Err(cause) = project(first, operation)
            .and_then(|()| visit_shared_members(following(), first, options, operation, project))
        {
            // Let ordinary preparation diagnose earlier primitives before the speculative error.
            return SharedPreparation::defer_geometry(projecting, cause, true);
        }

        let mut contributions = SharedContributions::group(
            members.values().iter().map(SharedMember::source),
            operation,
        )?;
        let mut sharing_count = 0;
        contributions.mark_shared(operation, |index| {
            let member = &mut members.values_mut()[index];
            if !member.shared {
                member.shared = true;
                sharing_count += 1;
            }
        })?;
        if sharing_count == 0 {
            return Ok(SharedPreparation::Ready(Self { members, next: 0 }));
        }
        let scale = normals_input::shared_scale(
            members
                .values()
                .iter()
                .map(|member| member.shared.then(|| member.source().0)),
            operation,
        )?;
        let mut face_start = 0;
        for member in members.values_mut() {
            let (corners, shares) = run_unit(operation, || {
                let triangles = member.triangles.as_ref().expect("projected shared input");
                (triangles.corners, member.shared)
            })?;
            let face_end = face_start + corners as usize / 3;
            if shares {
                let (source, rows) = member.source();
                if let Err(cause) = contributions.evaluate_member(
                    face_start..face_end,
                    source,
                    rows,
                    scale,
                    operation,
                ) {
                    return SharedPreparation::defer_geometry(member.target, cause.into(), true);
                }
                drop(run_unit(operation, || member.groups.take())?);
                member.normals = Some(GeneratedNormals::shared(corners, member.wide, operation)?);
            }
            face_start = face_end;
        }
        if sharing_count != count {
            contributions.retain_shared(operation, |index| members.values()[index].shared)?;
        }
        let result = contributions.finish(scale.is_some(), operation, |member, corner, normal| {
            members.values_mut()[member]
                .normals
                .as_mut()
                .expect("shared normal output")
                .publish_shared_row(corner, normal)
        });
        if let Err((member, cause)) = result {
            // Report a shared-bucket failure at its first member's normal stage.
            let target = members.values()[member].target;
            return SharedPreparation::defer_geometry(target, cause.into(), false);
        }
        Ok(SharedPreparation::Ready(Self { members, next: 0 }))
    }

    #[inline(never)]
    fn take(
        &mut self,
        target: PrimitiveId,
        operation: &mut ActiveRuntime<'_>,
    ) -> Result<Option<(ProjectedTriangles<'scene>, GeneratedNormals)>, PostProcessCause> {
        let member = &mut self.members.values_mut()[self.next];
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
    first: ObjSmoothing<'scene>,
    options: TrianglePreparationOptions,
    operation: &mut ActiveRuntime<'_>,
    mut visit: impl FnMut(ObjSmoothing<'scene>, &mut ActiveRuntime<'_>) -> Result<(), PostProcessCause>,
) -> Result<(), PostProcessCause> {
    let existing = options.normals.expect("shared normals requested").existing;
    let mesh = first.primitive.id().logical_mesh();
    while let Some(candidate) = run_unit(operation, || candidates.next())? {
        let candidate = candidate.map_err(PostProcessCause::Target)?;
        if run_unit(operation, || {
            candidate.id().logical_mesh() != mesh || candidate.index_in_mesh() >= first.end
        })? {
            break;
        }
        let member = run_unit(operation, || {
            let member = ObjSmoothing::bind(candidate)?;
            let lowers = options.lowering == TriangleLowering::Lists
                || candidate.topology() == TopologyKind::TriangleList;
            if member.end != first.end || !lowers || candidate.face_count() == 0 {
                return None;
            }
            let normal_count = normal_fields(candidate).count();
            (normal_count == 0 || normal_count == 1 && existing == ExistingNormals::Replace)
                .then_some(member)
        })?;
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
