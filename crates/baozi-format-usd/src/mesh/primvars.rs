//! Project supported USD primvars from source topology into primitive-local channels.
//! Constant data broadcasts, uniform data follows faces, and faceVarying data
//! follows corners. Vertex and varying both address points on the control cage.

use std::{borrow::Cow, collections::HashMap};

use baozi_core::{
    AttributeDomain, ColorChannel, ColorInterpretation, Primitive, TangentAttribute, TangentBasis,
    TexcoordChannel, TexcoordValues, TypedAttribute,
};
use baozi_import::{CancellationToken, DecodeBudget, ImportContext, ImportError, ImportErrorKind};
#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
use rayon::{ThreadPool, prelude::*};

use crate::layer::{Array, Prim, Property, Value, field, push};

use super::projection::{Projection, Site};
use super::topology::Topology;
use super::{
    Opinion, checkpoint, index, owned_name, recover, reserve_map_entry, scalar, split_opinion,
    tuple,
};

#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
const PARALLEL_MIN_ROWS: usize = 4096;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Interpolation {
    Constant,
    Vertex,
    Face,
    Corner,
}

impl Interpolation {
    fn read(property: &Property<'_>, default: Self) -> Result<Self, ImportError> {
        let Some(value) = field(&property.fields, "interpolation") else {
            return Ok(default);
        };
        match value.text() {
            Some("constant") => Ok(Self::Constant),
            Some("vertex" | "varying") => Ok(Self::Vertex),
            Some("uniform") => Ok(Self::Face),
            Some("faceVarying") => Ok(Self::Corner),
            value => Err(ImportError::invalid_data(format!(
                "unsupported interpolation {value:?}"
            ))),
        }
    }

    fn length(self, topology: &Topology<'_>) -> usize {
        match self {
            Self::Constant => 1,
            Self::Vertex => topology.points.len(),
            Self::Face => topology.face_count(),
            Self::Corner => topology.indices.len(),
        }
    }

    fn domain(self) -> AttributeDomain {
        match self {
            Self::Constant | Self::Vertex => AttributeDomain::Vertex,
            Self::Face => AttributeDomain::Face,
            Self::Corner => AttributeDomain::Corner,
        }
    }

    fn common(self, other: Self) -> Self {
        // A corner can pair its face and point samples, preserving both
        // channels when display color and opacity vary over different domains.
        match (self, other) {
            (Self::Constant, other) => other,
            (this, Self::Constant) => this,
            (this, other) if this == other => this,
            _ => Self::Corner,
        }
    }
}

struct Primvar<'a, const N: usize> {
    interpolation: Interpolation,
    values: Cow<'a, [[f32; N]]>,
    indices: Option<Vec<usize>>,
}

impl<'a, const N: usize> Primvar<'a, N> {
    fn read<'data>(
        prim: &Prim<'data>,
        opinion: &Opinion<'a, 'data>,
        indices: Option<&Opinion<'a, 'data>>,
        default: Interpolation,
        topology: &Topology<'_>,
        budget: &DecodeBudget,
        context: &mut ImportContext<'_>,
    ) -> Result<Option<Self>, ImportError> {
        let Some(property) = opinion.attribute() else {
            return Ok(None);
        };
        let Some(values) = opinion.value(prim, context)? else {
            return Ok(None);
        };
        let indices = match indices {
            Some(opinion) => opinion.value(prim, context)?,
            None => None,
        };
        let decoded = (|| {
            let interpolation = Interpolation::read(property, default)?;
            if field(&property.fields, "elementSize")
                .is_some_and(|value| value.integer() != Some(1))
            {
                return Err(ImportError::invalid_data("unsupported elementSize"));
            }
            let unassigned =
                field(&property.fields, "unauthoredValuesIndex").and_then(Value::integer);
            let values = values
                .array()
                .or_else(|| {
                    (interpolation == Interpolation::Constant
                        && !property.type_name.ends_with("[]"))
                    .then(|| Array::Generic(std::slice::from_ref(values)))
                })
                .ok_or_else(|| {
                    ImportError::invalid_data("expected an array of attribute values")
                })?;
            // With indexing, interpolation constrains the number of indices.
            // The value table can have a different size and is shared by those rows.
            let expected = interpolation.length(topology);
            let indices = match (indices, indices.and_then(Value::array)) {
                (_, Some(indices)) if indices.len() == expected => {
                    let mut decoded = budget.array(expected, "OpenUSD primvar indices")?;
                    for (row, value) in indices.iter().enumerate() {
                        checkpoint(row, context)?;
                        let value = index(value, values.len())
                            .filter(|&value| Some(value as i64) != unassigned)
                            .ok_or_else(|| {
                                ImportError::invalid_data(format!(
                                    "index {row} is out of range or unauthored"
                                ))
                            })?;
                        decoded.push(value);
                    }
                    Some(decoded)
                }
                (None, _) if values.len() == expected => None,
                _ => {
                    return Err(ImportError::invalid_data(format!(
                        "interpolation requires {expected} elements"
                    )));
                }
            };
            let values = Self::read_values(values, budget, context)?;
            Ok(Self {
                interpolation,
                values,
                indices,
            })
        })();
        match decoded {
            Ok(primvar) => Ok(Some(primvar)),
            Err(error) => {
                let ImportErrorKind::InvalidData { message, .. } = error.kind() else {
                    return Err(error);
                };
                recover(
                    prim,
                    "usd.primvar",
                    format_args!("ignoring {} ({message})", split_opinion(&property.name).0),
                    context,
                )?;
                Ok(None)
            }
        }
    }

    fn read_values(
        values: Array<'a, '_>,
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
    ) -> Result<Cow<'a, [[f32; N]]>, ImportError> {
        let invalid_value = |row| {
            ImportError::invalid_data(format!("value {row} needs {N} finite float components"))
        };
        let packed = match values {
            Array::F32(rows) if N == 1 => Some(rows),
            Array::Vec2f(rows) if N == 2 => Some(rows.as_flattened()),
            Array::Vec3f(rows) if N == 3 => Some(rows.as_flattened()),
            Array::Vec4f(rows) if N == 4 => Some(rows.as_flattened()),
            _ => None,
        };
        if let Some(packed) = packed {
            let (rows, _) = packed.as_chunks::<N>();
            for (row, values) in rows.iter().enumerate() {
                checkpoint(row, context)?;
                if !values.iter().all(|value| value.is_finite()) {
                    return Err(invalid_value(row));
                }
            }
            return Ok(Cow::Borrowed(rows));
        }
        let mut decoded = budget.array(values.len(), "OpenUSD primvar values")?;
        for (row, value) in values.iter().enumerate() {
            checkpoint(row, context)?;
            let value = if N == 1 {
                scalar(value).map(|value| [value; N])
            } else {
                tuple(value)
            };
            decoded.push(value.ok_or_else(|| invalid_value(row))?);
        }
        Ok(Cow::Owned(decoded))
    }

    fn at(&self, site: &Site) -> [f32; N] {
        // The site carries source ordinals through winding changes and face
        // grouping, so gathering an indexed value stays aligned with topology.
        let row = match self.interpolation {
            Interpolation::Constant => 0,
            Interpolation::Vertex => site.point,
            Interpolation::Face => site.face,
            Interpolation::Corner => site.corner,
        };
        let value = self.indices.as_ref().map_or(row, |indices| indices[row]);
        self.values[value]
    }

    fn project(
        &self,
        projection: &Projection<'_>,
        values: &mut Vec<[f32; N]>,
        cancellation: &CancellationToken,
    ) -> Result<(), ImportError> {
        projection.sample(
            self.interpolation.domain(),
            values,
            |site| self.at(&site),
            cancellation,
        )
    }
}

enum Uv<'a> {
    Vec2(Primvar<'a, 2>),
    Vec3(Primvar<'a, 3>),
}

enum Tangents<'a> {
    Vector(Primvar<'a, 3>),
    WithSign(Primvar<'a, 4>),
}

impl<'a> Tangents<'a> {
    fn read<'data>(
        prim: &Prim<'data>,
        opinion: &PrimvarOpinions<'a, 'data>,
        type_name: &str,
        topology: &Topology<'_>,
        budget: &DecodeBudget,
        context: &mut ImportContext<'_>,
    ) -> Result<Option<Self>, ImportError> {
        let values = &opinion.value;
        let indices = Some(&opinion.indices);
        let default = Interpolation::Constant;
        let tangents = match type_name {
            "float4[]" => Primvar::read(prim, values, indices, default, topology, budget, context)?
                .map(Self::WithSign),
            "vector3f[]" => {
                Primvar::read(prim, values, indices, default, topology, budget, context)?
                    .map(Self::Vector)
            }
            _ => {
                if values.value(prim, context)?.is_some() {
                    recover(
                        prim,
                        "usd.primvar",
                        "ignoring primvars:tangents with an unsupported type",
                        context,
                    )?;
                }
                None
            }
        };
        if tangents.as_ref().is_some_and(|stream| {
            !matches!(
                stream.interpolation(),
                Interpolation::Vertex | Interpolation::Corner
            )
        }) {
            recover(
                prim,
                "usd.primvar",
                "ignoring primvars:tangents with unsupported interpolation",
                context,
            )?;
            return Ok(None);
        }
        Ok(tangents)
    }

    fn interpolation(&self) -> Interpolation {
        match self {
            Self::Vector(stream) => stream.interpolation,
            Self::WithSign(stream) => stream.interpolation,
        }
    }

    fn sample(&self, site: &Site) -> [f32; 4] {
        match self {
            Self::Vector(stream) => {
                let [x, y, z] = stream.at(site);
                [x, y, z, 1.0]
            }
            Self::WithSign(stream) => stream.at(site),
        }
    }
}

pub(crate) fn uses_primvar(name: &str, type_name: &str) -> bool {
    matches!(
        name,
        "normals" | "displayColor" | "displayOpacity" | "tangents"
    ) || Uv::width(name, type_name).is_some()
}

impl Uv<'_> {
    fn width(name: &str, type_name: &str) -> Option<usize> {
        let type_name = type_name.strip_suffix("[]").unwrap_or(type_name);
        match type_name {
            "texCoord2f" | "texCoord2d" | "texCoord2h" | "float2" | "double2" | "half2" => Some(2),
            "texCoord3f" | "texCoord3d" | "texCoord3h" => Some(3),
            "float3" | "double3" | "half3" if matches!(name, "st" | "uv" | "texCoords") => Some(3),
            _ if matches!(name, "st" | "uv" | "texCoords") => Some(0),
            _ => None,
        }
    }
}

pub(super) struct Primvars<'a> {
    normal: Option<Primvar<'a, 3>>,
    tangents: Option<Tangents<'a>>,
    tangent_basis: Option<&'a str>,
    uv: Vec<(&'a str, Uv<'a>)>,
    color: Option<Primvar<'a, 3>>,
    opacity: Option<Primvar<'a, 1>>,
    color_space: ColorInterpretation,
}

#[derive(Default)]
struct PrimvarOpinions<'a, 'data> {
    value: Opinion<'a, 'data>,
    indices: Opinion<'a, 'data>,
}

impl<'a> Primvars<'a> {
    pub(super) fn read(
        prim: &'a Prim<'_>,
        topology: &Topology<'_>,
        budget: &DecodeBudget,
        context: &mut ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let mut by_name = HashMap::new();
        let mut opinions = Vec::<(&str, PrimvarOpinions<'_, '_>)>::new();
        for (row, property) in prim.properties.iter().enumerate() {
            checkpoint(row, context)?;
            let (name, kind) = split_opinion(&property.name);
            let Some(name) = name.strip_prefix("primvars:") else {
                continue;
            };
            let index_name = name.strip_suffix(":indices");
            let name = index_name.unwrap_or(name);
            if name.is_empty() || name.starts_with("skel:") {
                continue;
            }
            let ordinal = if let Some(&ordinal) = by_name.get(name) {
                ordinal
            } else {
                let ordinal = opinions.len();
                reserve_map_entry(&mut by_name, budget, "OpenUSD primvar names")?;
                push(&mut opinions, (name, PrimvarOpinions::default()), budget)?;
                by_name.insert(name, ordinal);
                ordinal
            };
            let opinion = &mut opinions[ordinal].1;
            if index_name.is_some() {
                opinion.indices.set(kind, property);
            } else {
                opinion.value.set(kind, property);
            }
        }

        let mut result = Self {
            normal: None,
            tangents: None,
            tangent_basis: None,
            uv: Vec::new(),
            color: None,
            opacity: None,
            color_space: ColorInterpretation::LinearColor,
        };
        for (row, (name, opinion)) in opinions.into_iter().enumerate() {
            checkpoint(row, context)?;
            let Some(property) = opinion.value.attribute() else {
                continue;
            };
            let indexed_by = Some(&opinion.indices);
            let attribute = &opinion.value;
            let default = Interpolation::Constant;
            match name {
                "normals" => {
                    result.normal = Primvar::read(
                        prim, attribute, indexed_by, default, topology, budget, context,
                    )?;
                }
                "tangents" => {
                    result.tangents = Tangents::read(
                        prim,
                        &opinion,
                        &property.type_name,
                        topology,
                        budget,
                        context,
                    )?;
                    if result.tangents.is_some() {
                        result.tangent_basis =
                            prim.value("baozi:tangentBasis").and_then(Value::text);
                    }
                }
                "displayColor" => {
                    result.color = Primvar::read(
                        prim, attribute, indexed_by, default, topology, budget, context,
                    )?;
                    if result.color.is_some() {
                        result.color_space = color_space(prim, property, context)?;
                    }
                }
                "displayOpacity" => {
                    result.opacity = Primvar::read(
                        prim, attribute, indexed_by, default, topology, budget, context,
                    )?;
                }
                _ => {
                    let uv = match Uv::width(name, &property.type_name) {
                        Some(2) => Primvar::read(
                            prim, attribute, indexed_by, default, topology, budget, context,
                        )?
                        .map(Uv::Vec2),
                        Some(3) => Primvar::read(
                            prim, attribute, indexed_by, default, topology, budget, context,
                        )?
                        .map(Uv::Vec3),
                        Some(_) => {
                            if attribute.value(prim, context)?.is_some() {
                                recover(
                                    prim,
                                    "usd.primvar",
                                    format_args!(
                                        "ignoring {} with unsupported UV type {}",
                                        property.name, property.type_name
                                    ),
                                    context,
                                )?;
                            }
                            None
                        }
                        None => None,
                    };
                    if let Some(uv) = uv {
                        push(&mut result.uv, (name, uv), budget)?;
                    }
                }
            }
        }
        if result.normal.is_none() {
            let normals = Opinion::find(prim, "normals", context)?;
            result.normal = Primvar::read(
                prim,
                &normals,
                None,
                Interpolation::Vertex,
                topology,
                budget,
                context,
            )?;
        }
        result
            .uv
            .sort_unstable_by_key(|&(name, _)| (name != "st", name));
        Ok(result)
    }

    pub(super) fn angular_normals(
        &self,
        projection: &Projection<'_>,
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
    ) -> Result<Option<TypedAttribute<[f32; 3]>>, ImportError> {
        if self
            .normal
            .as_ref()
            .is_some_and(|normal| normal.interpolation.domain() == AttributeDomain::Vertex)
        {
            return Ok(None);
        }
        let mut normals = self.allocate_normals(projection, budget)?;
        self.project_normals(normals.as_mut(), projection, context.cancellation())?;
        Ok(normals)
    }

    fn allocate_normals(
        &self,
        projection: &Projection<'_>,
        budget: &DecodeBudget,
    ) -> Result<Option<TypedAttribute<[f32; 3]>>, ImportError> {
        if let Some(normal) = &self.normal {
            let domain = normal.interpolation.domain();
            Ok(Some(TypedAttribute::new(
                domain,
                projection.allocate(domain, budget)?,
            )))
        } else {
            projection.allocate_faceted_normals(budget)
        }
    }

    fn project_normals(
        &self,
        normals: Option<&mut TypedAttribute<[f32; 3]>>,
        projection: &Projection<'_>,
        cancellation: &CancellationToken,
    ) -> Result<(), ImportError> {
        let Some(normals) = normals else {
            return Ok(());
        };
        if let Some(normal) = &self.normal {
            normal.project(projection, &mut normals.values, cancellation)
        } else {
            projection.faceted_normals(&mut normals.values, cancellation)
        }
    }

    fn project_tangents(
        &self,
        projection: &Projection<'_>,
        budget: &DecodeBudget,
        cancellation: &CancellationToken,
    ) -> Result<Option<TangentAttribute>, ImportError> {
        let Some(tangents) = &self.tangents else {
            return Ok(None);
        };
        let domain = tangents.interpolation().domain();
        let mut values = projection.allocate(domain, budget)?;
        let mut signed = true;
        projection.sample(
            domain,
            &mut values,
            |site| {
                let tangent = tangents.sample(&site);
                signed &= matches!(tangent[3], -1.0 | 1.0);
                tangent
            },
            cancellation,
        )?;
        let basis = match (signed, self.tangent_basis) {
            (false, _) | (_, Some("unknown")) => TangentBasis::Unknown,
            (true, None) => TangentBasis::SignInW,
            (true, Some(name)) => self
                .uv
                .iter()
                .position(|&(uv, _)| uv == name)
                .and_then(|set| u32::try_from(set).ok())
                .or_else(|| match name.strip_prefix("st") {
                    Some("") => Some(0),
                    Some(index) => index.parse().ok(),
                    None => None,
                })
                .map_or(TangentBasis::Unknown, TangentBasis::MikkTSpace),
        };
        Ok(Some(TangentAttribute::new(domain, values, basis)))
    }

    pub(super) fn apply(
        &self,
        primitive: &mut Primitive,
        projection: &Projection<'_>,
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let normals = if primitive.normals.is_none() {
            primitive.normals = self.allocate_normals(projection, budget)?;
            primitive.normals.as_mut()
        } else {
            None
        };
        primitive.tangents = self.project_tangents(projection, budget, context.cancellation())?;
        primitive.texcoords = budget.array(self.uv.len(), "OpenUSD texture coordinate channels")?;
        for &(name, ref uv) in &self.uv {
            context.check_cancelled()?;
            let (domain, values) = match uv {
                Uv::Vec2(uv) => {
                    let domain = uv.interpolation.domain();
                    (
                        domain,
                        TexcoordValues::Vec2(projection.allocate(domain, budget)?),
                    )
                }
                Uv::Vec3(uv) => {
                    let domain = uv.interpolation.domain();
                    (
                        domain,
                        TexcoordValues::Vec3(projection.allocate(domain, budget)?),
                    )
                }
            };
            let mut channel = TexcoordChannel::new(domain, values);
            channel.name = Some(owned_name(name, budget)?);
            primitive.texcoords.push(channel);
        }
        context.check_cancelled()?;
        let color = if self.color.is_some() || self.opacity.is_some() {
            let color_interpolation = self
                .color
                .as_ref()
                .map_or(Interpolation::Constant, |color| color.interpolation);
            let opacity_interpolation = self
                .opacity
                .as_ref()
                .map_or(Interpolation::Constant, |opacity| opacity.interpolation);
            let domain = color_interpolation.common(opacity_interpolation).domain();
            let values = projection.allocate(domain, budget)?;
            let mut channel = ColorChannel::new(domain, self.color_space, values);
            channel.name = Some(owned_name("displayColor", budget)?);
            primitive.colors = budget.array(1, "OpenUSD color channels")?;
            primitive.colors.push(channel);
            primitive.colors.first_mut()
        } else {
            None
        };

        #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
        let pool = context.thread_pool().filter(|pool| {
            self.uv.len() + usize::from(normals.is_some()) + usize::from(color.is_some()) > 1
                && projection.max_rows() >= PARALLEL_MIN_ROWS
                && pool.current_num_threads() > 1
        });
        let cancellation = context.cancellation();
        let texcoords = &mut primitive.texcoords;
        let project_normals = || self.project_normals(normals, projection, cancellation);
        let project_uv = |((_, uv), channel): (&(_, Uv<'_>), &mut TexcoordChannel)| match (
            uv,
            &mut channel.values,
        ) {
            (Uv::Vec2(uv), TexcoordValues::Vec2(values)) => {
                uv.project(projection, values, cancellation)
            }
            (Uv::Vec3(uv), TexcoordValues::Vec3(values)) => {
                uv.project(projection, values, cancellation)
            }
            _ => unreachable!("UV projection buffers have the declared dimensions"),
        };
        let project_color = || {
            let Some(channel) = color else {
                return Ok(());
            };
            projection.sample(
                channel.domain,
                &mut channel.values,
                |site| {
                    let [r, g, b] = self
                        .color
                        .as_ref()
                        .map_or([1.0; 3], |color| color.at(&site));
                    let [a] = self
                        .opacity
                        .as_ref()
                        .map_or([1.0], |opacity| opacity.at(&site));
                    [r, g, b, a]
                },
                cancellation,
            )
        };

        #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
        if let Some(pool) = pool {
            return project_in_pool(
                pool,
                project_normals,
                || {
                    self.uv
                        .par_iter()
                        .zip(texcoords.par_iter_mut())
                        .try_for_each(project_uv)
                },
                project_color,
            );
        }
        project_normals()?;
        for uv in self.uv.iter().zip(texcoords) {
            project_uv(uv)?;
        }
        project_color()
    }
}

#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
pub(super) fn project_in_pool(
    pool: &ThreadPool,
    normals: impl FnOnce() -> Result<(), ImportError> + Send,
    texcoords: impl FnOnce() -> Result<(), ImportError> + Send,
    color: impl FnOnce() -> Result<(), ImportError> + Send,
) -> Result<(), ImportError> {
    let (normals, (texcoords, color)) =
        pool.install(|| rayon::join(normals, || rayon::join(texcoords, color)));
    normals?;
    texcoords?;
    color
}

pub(crate) fn color_space(
    prim: &Prim<'_>,
    property: &Property<'_>,
    context: &mut ImportContext<'_>,
) -> Result<ColorInterpretation, ImportError> {
    let Some(space) = field(&property.fields, "colorSpace") else {
        return Ok(ColorInterpretation::LinearColor);
    };
    match space.text() {
        Some("lin_rec709" | "lin_srgb" | "raw" | "") => Ok(ColorInterpretation::LinearColor),
        Some("srgb_rec709" | "srgb") => Ok(ColorInterpretation::SrgbColor),
        name => {
            recover(
                prim,
                "usd.display_color_space",
                format_args!("displayColor colorSpace {name:?} is unsupported; using linear RGB"),
                context,
            )?;
            Ok(ColorInterpretation::LinearColor)
        }
    }
}
