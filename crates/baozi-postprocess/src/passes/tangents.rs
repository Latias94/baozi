use baozi_core::{
    AttributeDomain, Material, Primitive, Scene, SceneSpace, TangentAttribute, TangentBasis,
    TexcoordChannel, TexcoordValues, TextureRole, TopologyKind, TypedAttribute, UvOrigin,
};
use mikktspace::{Geometry, TangentSpace};

use super::normals::{
    FALLBACK_NORMAL, PositionFrame, attribute_row, cross, dot, max_abs, sub, to_f32, unit,
};
use super::ordered;
use super::space::invert_cross_sign;
use super::topology::checkpoint;
use crate::{PassContext, PostProcessDiagnosticSubject, PostProcessError, PostProcessPass};

pub(super) const TANGENT_SPACE_TEXTURE_ROLES: [TextureRole; 3] = [
    TextureRole::Normal,
    TextureRole::ClearcoatNormal,
    TextureRole::Anisotropy,
];

/// Generates corner tangents from the selected texture coordinates and existing normals.
/// If the UV origin is unspecified, successful tangent generation records a top-left origin.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct GenerateTangents {
    /// Zero-based UV set used to derive tangents.
    pub uv_set: usize,
    /// Whether to replace authored tangents when the primitive has no morph direction data.
    pub overwrite: bool,
    material_uvs: bool,
}

/// Direct outcomes from a tangent generation pass.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct GenerateTangentsStats {
    /// Primitives where a new tangent frame was installed.
    pub primitives_updated: usize,
    /// Primitives where regeneration was prevented by missing inputs or frame dependencies.
    pub primitives_skipped: usize,
    /// Primitives that needed no edit or had no triangle faces to process.
    pub primitives_unchanged: usize,
}

impl PostProcessPass for GenerateTangents {
    fn name(&self) -> &'static str {
        "generate_tangents"
    }

    fn run(&self, scene: &mut Scene, ctx: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        self.run_with_stats(scene, ctx).map(|_| ())
    }
}

/// Generates missing tangents using the material's tangent-space UV set, falling back to UV set 0.
///
/// Run after [`crate::BakeTextureTransforms`] to use the UV bindings produced by baking. This pass
/// reads the current material bindings during execution.
#[derive(Debug, Clone, Copy, Default)]
pub struct GenerateBakedTextureTangents;

impl PostProcessPass for GenerateBakedTextureTangents {
    fn name(&self) -> &'static str {
        GenerateTangents::default().name()
    }

    fn run(&self, scene: &mut Scene, ctx: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        GenerateTangents::default()
            .generate(scene, ctx, UvSelection::FirstBound)
            .map(|_| ())
    }
}

#[derive(Clone, Copy)]
enum UvSelection {
    Fixed,
    FirstBound,
    NormalMaps,
}

#[derive(Default)]
enum TangentEdit {
    #[default]
    Unchanged,
    Skipped,
    Updated(TangentAttribute),
}

impl GenerateTangents {
    /// Sets the `uv_set` setting.
    #[must_use]
    pub const fn with_uv_set(mut self, value: usize) -> Self {
        self.uv_set = value;
        self
    }

    /// Sets whether to overwrite existing tangents when regeneration can proceed.
    #[must_use]
    pub const fn with_overwrite(mut self, value: bool) -> Self {
        self.overwrite = value;
        self
    }

    /// Uses the normal-map UV set shared by the base and variant materials.
    /// Falls back to the configured UV set when no material binds a normal map. Conflicting
    /// normal-map UV sets skip the primitive because it can store only one tangent frame.
    #[must_use]
    pub const fn with_material_uvs(mut self) -> Self {
        self.material_uvs = true;
        self
    }

    /// Generates tangent frames and returns outcomes independently of diagnostic retention.
    pub fn run_with_stats(
        &self,
        scene: &mut Scene,
        ctx: &mut PassContext<'_>,
    ) -> Result<GenerateTangentsStats, PostProcessError> {
        let selection = if self.material_uvs {
            UvSelection::NormalMaps
        } else {
            UvSelection::Fixed
        };
        self.generate(scene, ctx, selection)
    }

    fn generate(
        &self,
        scene: &mut Scene,
        ctx: &mut PassContext<'_>,
        selection: UvSelection,
    ) -> Result<GenerateTangentsStats, PostProcessError> {
        ctx.check_cancelled()?;
        let space = scene.space;
        let materials = &scene.materials;
        let workers = ordered::primitive_workers(ctx, &scene.meshes, |primitive| {
            if self.needs_tangents(primitive)
                && primitive.normals.is_some()
                && !primitive.texcoords.is_empty()
            {
                ordered::rows(primitive)
            } else {
                0
            }
        });
        let mut stats = GenerateTangentsStats::default();
        let result = ordered::for_each_keyed(
            scene
                .meshes
                .iter_mut()
                .enumerate()
                .flat_map(|(mesh, data)| {
                    data.primitives
                        .iter_mut()
                        .enumerate()
                        .map(move |(primitive, data)| {
                            (
                                PostProcessDiagnosticSubject::Primitive { mesh, primitive },
                                data,
                            )
                        })
                }),
            ctx,
            workers,
            |subject, primitive, ctx, edit| {
                *edit =
                    self.generate_primitive(primitive, selection, materials, space, subject, ctx)?;
                Ok(())
            },
            |primitive, edit| match edit {
                TangentEdit::Unchanged => stats.primitives_unchanged += 1,
                TangentEdit::Skipped => stats.primitives_skipped += 1,
                TangentEdit::Updated(tangents) => {
                    primitive.tangents = Some(tangents);
                    primitive.bitangents = None;
                    stats.primitives_updated += 1;
                }
            },
        );
        if stats.primitives_updated != 0 {
            scene.space.uv_origin.get_or_insert(UvOrigin::TopLeft);
        }
        result?;
        ctx.check_cancelled()?;
        Ok(stats)
    }

    fn needs_tangents(&self, primitive: &Primitive) -> bool {
        primitive.topology == TopologyKind::Triangles
            && (self.overwrite || primitive.tangents.is_none())
            && primitive.corner_count() != 0
    }

    fn generate_primitive(
        &self,
        primitive: &Primitive,
        selection: UvSelection,
        materials: &[Material],
        space: SceneSpace,
        subject: PostProcessDiagnosticSubject,
        ctx: &mut PassContext<'_>,
    ) -> Result<TangentEdit, PostProcessError> {
        ctx.check_cancelled()?;
        if !self.needs_tangents(primitive) {
            return Ok(TangentEdit::Unchanged);
        }
        for (index, target) in primitive.morph_deltas.iter().enumerate() {
            checkpoint(Some(ctx), index)?;
            if target.normals.is_some() || target.tangents.is_some() {
                ctx.warn_with_subject(
                    self.name(),
                    "generate_tangents.morph_directions",
                    subject,
                    "preserved tangent data on a primitive with authored morph directions",
                );
                return Ok(TangentEdit::Skipped);
            }
        }
        let uv_set = match selection {
            UvSelection::Fixed => self.uv_set,
            UvSelection::FirstBound => tangent_uv_set(primitive, materials).unwrap_or(self.uv_set),
            UvSelection::NormalMaps => {
                let Some(set) = normal_map_uv_set(primitive, materials, self.uv_set, ctx)? else {
                    ctx.warn_with_subject(
                        self.name(),
                        "generate_tangents.conflicting_uv_sets",
                        subject,
                        "material and variant normal maps require different tangent UV sets",
                    );
                    return Ok(TangentEdit::Skipped);
                };
                set
            }
        };
        let report_missing = self.overwrite || self.material_uvs;
        let Some(uvs) = primitive.texcoords.get(uv_set) else {
            if report_missing {
                ctx.warn_with_subject(
                    self.name(),
                    "generate_tangents.missing_uvs",
                    subject,
                    format!("tangent generation requires UV set {uv_set}"),
                );
            }
            return Ok(TangentEdit::Skipped);
        };
        let Some(normals) = &primitive.normals else {
            if report_missing {
                ctx.warn_with_subject(
                    self.name(),
                    "generate_tangents.missing_normals",
                    subject,
                    "tangent generation requires normals",
                );
            }
            return Ok(TangentEdit::Skipped);
        };
        let (mut geometry, zero_normals) = MikkGeometry::new(primitive, normals, uvs, space, ctx)?;
        ctx.check_cancelled()?;
        if geometry
            .faces
            .iter()
            .any(|face| face.orientation.sign().is_some())
        {
            mikktspace::generate_tangents(&mut geometry)
                .map_err(|error| PostProcessError::invalid(format!("MikkTSpace: {error}")))?;
        }
        let mut fallbacks = 0;
        for (face_index, (face, tangents)) in geometry
            .faces
            .iter()
            .zip(geometry.tangents.as_chunks_mut::<3>().0.iter_mut())
            .enumerate()
        {
            checkpoint(Some(ctx), face_index)?;
            let expected_sign = face.orientation.sign();
            for (corner, tangent) in face.corners.iter().zip(tangents) {
                let normal = corner.normal.map(f64::from);
                let [x, y, z, sign] = *tangent;
                let direction = [x, y, z].map(f64::from);
                if !((sign == 1.0 || sign == -1.0)
                    && expected_sign.is_none_or(|expected| sign == expected)
                    && (dot(direction, direction) - 1.0).abs() <= 1e-4
                    && dot(direction, normal).abs() <= 1e-4)
                {
                    let [x, y, z] = fallback_tangent(normal);
                    *tangent = [x, y, z, expected_sign.unwrap_or(1.0)];
                    fallbacks += 1;
                }
            }
        }
        ctx.check_cancelled()?;
        let uv_set = u32::try_from(uv_set)
            .map_err(|_| PostProcessError::invalid("tangent UV set exceeds u32"))?;
        let tangents = TangentAttribute {
            domain: AttributeDomain::Corner,
            values: geometry.tangents,
            basis: TangentBasis::MikkTSpace(uv_set),
        };
        if fallbacks > 0 || zero_normals > 0 {
            ctx.warn_with_subject(self.name(), self.name(), subject, format!("used {fallbacks} fallback tangents and substituted {zero_normals} zero-length normals during MikkTSpace generation"));
        }
        if space.uv_origin.is_some()
            && primitive.bitangents.is_none()
            && primitive.tangents.as_ref() == Some(&tangents)
        {
            return Ok(TangentEdit::Unchanged);
        }
        Ok(TangentEdit::Updated(tangents))
    }
}

fn bound_materials<'a>(
    primitive: &'a Primitive,
    materials: &'a [Material],
) -> impl Iterator<Item = &'a Material> {
    primitive
        .material
        .iter()
        .chain(primitive.material_variants.iter().map(|(_, id)| id))
        .filter_map(|id| materials.get(id.index()))
}

fn normal_map_uv_set(
    primitive: &Primitive,
    materials: &[Material],
    fallback: usize,
    ctx: &PassContext<'_>,
) -> Result<Option<usize>, PostProcessError> {
    let mut selected = None;
    for (index, material) in bound_materials(primitive, materials).enumerate() {
        checkpoint(Some(ctx), index)?;
        for (index, binding) in material.bindings.iter().enumerate() {
            checkpoint(Some(ctx), index)?;
            if binding.role == TextureRole::Normal {
                let uv_set = binding.uv_set as usize;
                if *selected.get_or_insert(uv_set) != uv_set {
                    return Ok(None);
                }
            }
        }
    }
    Ok(Some(selected.unwrap_or(fallback)))
}

fn tangent_uv_set(primitive: &Primitive, materials: &[Material]) -> Option<usize> {
    bound_materials(primitive, materials).find_map(|material| {
        TANGENT_SPACE_TEXTURE_ROLES
            .into_iter()
            .find_map(|role| {
                material
                    .bindings
                    .iter()
                    .find(|binding| binding.role == role)
            })
            .map(|binding| binding.uv_set as usize)
    })
}

#[derive(Clone, Copy, Default)]
struct Corner {
    position: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
}

struct Face {
    corners: [Corner; 3],
    orientation: FaceOrientation,
}

#[derive(Clone, Copy)]
enum FaceOrientation {
    Excluded,
    DegenerateUv,
    Signed(f32),
}

impl FaceOrientation {
    fn sign(self) -> Option<f32> {
        match self {
            Self::Signed(sign) => Some(sign),
            Self::Excluded | Self::DegenerateUv => None,
        }
    }
}

struct MikkGeometry {
    invert_cross: bool,
    faces: Vec<Face>,
    tangents: Vec<[f32; 4]>,
}

impl MikkGeometry {
    fn new(
        primitive: &Primitive,
        normals: &TypedAttribute<[f32; 3]>,
        uvs: &TexcoordChannel,
        space: SceneSpace,
        ctx: &PassContext<'_>,
    ) -> Result<(Self, usize), PostProcessError> {
        if normals.values.len() != primitive.domain_len(normals.domain)
            || uvs.values.len() != primitive.domain_len(uvs.domain)
        {
            return Err(PostProcessError::invalid(
                "invalid normal or texture coordinate count",
            ));
        }
        let invert_cross = invert_cross_sign(space);
        let top_left = space.uv_origin != Some(UvOrigin::BottomLeft);
        let frame = PositionFrame::from_triangles(primitive, ctx)?;
        // Keep ordinary F32 inputs as authored. Center and scale F64 before narrowing
        // to retain local detail, and condition extreme F32 inputs for Mikk's products.
        let condition_positions = primitive.positions.as_f64().is_some()
            || !(1e-12..=1e12).contains(&frame.scale)
            || max_abs(frame.origin) > 1e12;
        let mut faces = Vec::new();
        faces.try_reserve_exact(primitive.face_count())?;
        let mut zero_normals = 0;
        for face in 0..primitive.face_count() {
            checkpoint(Some(ctx), face)?;
            let mut corners = [Corner::default(); 3];
            let area = unit(frame.face_area(primitive, face, invert_cross));
            for (local, corner) in corners.iter_mut().enumerate() {
                let index = 3 * face + local;
                let vertex = primitive.vertex_index(index);
                let position = primitive.positions.get_f64(vertex);
                corner.position = to_f32(if condition_positions {
                    frame.point(position)
                } else {
                    position
                });
                let uv_row = attribute_row(uvs.domain, index, vertex)?;
                corner.uv = match &uvs.values {
                    TexcoordValues::Vec2(values) => values[uv_row],
                    TexcoordValues::Vec3(values) => {
                        let [u, v, _] = values[uv_row];
                        [u, v]
                    }
                    _ => return Err(PostProcessError::invalid("unsupported UV encoding")),
                };
                if top_left {
                    corner.uv[1] = -corner.uv[1];
                }
                let normal = normals.values[attribute_row(normals.domain, index, vertex)?];
                if !normal.into_iter().chain(corner.uv).all(f32::is_finite) {
                    return Err(PostProcessError::invalid(
                        "non-finite normal or texture coordinate",
                    ));
                }
                corner.normal = unit(normal.map(f64::from)).map_or_else(
                    || {
                        zero_normals += 1;
                        area.map_or(FALLBACK_NORMAL, to_f32)
                    },
                    to_f32,
                );
            }
            let [a, b, c] = corners.map(|corner| corner.position.map(f64::from));
            let [[u0, v0], [u1, v1], [u2, v2]] = corners.map(|corner| corner.uv);
            let determinant = (u1 - u0) * (v2 - v0) - (u2 - u0) * (v1 - v0);
            let orientation = if area.is_none()
                || !determinant.is_finite()
                || cross(sub(b, a), sub(c, a)) == [0.0; 3]
            {
                FaceOrientation::Excluded
            } else if determinant.abs() <= f32::MIN_POSITIVE {
                FaceOrientation::DegenerateUv
            } else {
                let sign = determinant.signum();
                FaceOrientation::Signed(if invert_cross { -sign } else { sign })
            };
            faces.push(Face {
                corners,
                orientation,
            });
        }
        let mut tangents = Vec::new();
        tangents.try_reserve_exact(primitive.corner_count())?;
        tangents.resize(primitive.corner_count(), [0.0; 4]);
        Ok((
            Self {
                invert_cross,
                faces,
                tangents,
            },
            zero_normals,
        ))
    }

    fn local_corner(&self, vertex: usize) -> usize {
        // Mikk's orientation sign assumes a counterclockwise face relative to the normal.
        if self.invert_cross && vertex != 0 {
            3 - vertex
        } else {
            vertex
        }
    }
}

impl Geometry for MikkGeometry {
    fn num_faces(&self) -> usize {
        self.faces.len()
    }

    fn num_vertices_of_face(&self, face: usize) -> usize {
        match self.faces[face].orientation {
            FaceOrientation::Excluded => 0,
            FaceOrientation::DegenerateUv | FaceOrientation::Signed(_) => 3,
        }
    }

    fn position(&self, face: usize, vertex: usize) -> [f32; 3] {
        self.faces[face].corners[self.local_corner(vertex)].position
    }

    fn normal(&self, face: usize, vertex: usize) -> [f32; 3] {
        self.faces[face].corners[self.local_corner(vertex)].normal
    }

    fn tex_coord(&self, face: usize, vertex: usize) -> [f32; 2] {
        self.faces[face].corners[self.local_corner(vertex)].uv
    }

    fn set_tangent(&mut self, space: Option<TangentSpace>, face: usize, vertex: usize) {
        if let Some(space) = space {
            let corner = 3 * face + self.local_corner(vertex);
            self.tangents[corner] = space.tangent_encoded();
        }
    }
}

pub(super) fn fallback_tangent(normal: [f64; 3]) -> [f32; 3] {
    let axis = (0..3)
        .min_by(|&a, &b| normal[a].abs().total_cmp(&normal[b].abs()))
        .unwrap();
    let mut reference = [0.0; 3];
    reference[axis] = 1.0;
    to_f32(unit(cross(normal, reference)).expect("unit normal has a nonparallel axis"))
}
