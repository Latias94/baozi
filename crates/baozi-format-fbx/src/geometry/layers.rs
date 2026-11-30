use std::fmt::Write as _;

use baozi_core::{
    AttributeDomain, ColorChannel, ColorInterpretation, CustomAttribute, CustomAttributeData,
    Primitive, TangentAttribute, TangentBasis, TexcoordChannel, TexcoordValues, TypedAttribute,
};
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use super::{MeshSource, Projection, checkpoint, edges::Edges, projection::Sample};
use crate::{invalid, tree::FbxNode};

mod values;

use values::{Fields, LayerSource, Mapping, Scalars, Vectors, recoverable};

#[derive(Clone, Copy)]
enum Kind {
    Normal,
    Tangent,
    Binormal,
    Uv,
    Color,
    Material,
    Smoothing,
}

impl Kind {
    fn is_vector(self) -> bool {
        matches!(
            self,
            Self::Normal | Self::Tangent | Self::Binormal | Self::Uv | Self::Color
        )
    }

    fn from_name(name: &str) -> Option<Self> {
        match name {
            "LayerElementNormal" => Some(Self::Normal),
            "LayerElementTangent" => Some(Self::Tangent),
            "LayerElementBinormal" => Some(Self::Binormal),
            "LayerElementUV" => Some(Self::Uv),
            "LayerElementColor" => Some(Self::Color),
            "LayerElementMaterial" => Some(Self::Material),
            "LayerElementSmoothing" => Some(Self::Smoothing),
            _ => None,
        }
    }

    fn fields(self) -> Fields {
        let (data, indices): (_, &[_]) = match self {
            Self::Normal => ("Normals", &["NormalsIndex", "NormalIndex"]),
            Self::Tangent => ("Tangents", &["TangentsIndex", "TangentIndex"]),
            Self::Binormal => ("Binormals", &["BinormalsIndex", "BinormalIndex"]),
            Self::Uv => ("UV", &["UVIndex"]),
            Self::Color => ("Colors", &["ColorIndex", "ColorsIndex"]),
            Self::Material => ("Materials", &["MaterialIndex", "MaterialsIndex"]),
            Self::Smoothing => ("Smoothing", &["SmoothingIndex"]),
        };
        Fields {
            data,
            indices,
            // Material slots are stored inline. Some exporters also omit ColorIndex for
            // direct color values while declaring IndexToDirect.
            implicit_direct: matches!(self, Self::Material | Self::Color),
        }
    }
}

pub(super) struct Layers<'a> {
    pub(super) edges: Option<Edges>,
    normals: Vec<Vectors<'a, 3>>,
    tangents: Vec<Vectors<'a, 3>>,
    bitangents: Vec<Vectors<'a, 3>>,
    texcoords: Vec<Vectors<'a, 2>>,
    colors: Vec<Vectors<'a, 4>>,
    materials: Option<Scalars>,
    smoothing: SmoothingLayers,
    primary_tangent: Option<usize>,
    primary_bitangent: Option<usize>,
}

impl<'a> Layers<'a> {
    pub(super) fn read(
        geometry: &'a FbxNode<'_>,
        mesh: &MeshSource,
        budget: &DecodeBudget,
        context: &mut ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let mut counts = [0; 7];
        let mut needs_edges = false;
        for (index, node) in geometry.children.iter().enumerate() {
            checkpoint(index, context)?;
            if let Some(kind) = Kind::from_name(node.name) {
                counts[kind as usize] += 1;
                needs_edges |= Mapping::from_node(node) == Some(Mapping::Edge)
                    && node
                        .child(kind.fields().data)
                        .is_some_and(|data| data.numeric_len() != 0);
            }
        }
        let edges = if needs_edges && let Some(node) = geometry.child("Edges") {
            recoverable(node, context, |context| {
                Edges::read(node, mesh, budget, context)
            })?
        } else {
            None
        };
        let mut layers = Self {
            edges,
            normals: budget.array(counts[Kind::Normal as usize], "FBX normal layers")?,
            tangents: budget.array(counts[Kind::Tangent as usize], "FBX tangent layers")?,
            bitangents: budget.array(counts[Kind::Binormal as usize], "FBX binormal layers")?,
            texcoords: budget.array(counts[Kind::Uv as usize], "FBX UV layers")?,
            colors: budget.array(counts[Kind::Color as usize], "FBX color layers")?,
            materials: None,
            smoothing: SmoothingLayers::default(),
            primary_tangent: None,
            primary_bitangent: None,
        };
        for (index, node) in geometry.children.iter().enumerate() {
            checkpoint(index, context)?;
            let Some(kind) = Kind::from_name(node.name) else {
                continue;
            };
            let fields = kind.fields();
            if kind.is_vector() {
                let empty_direct = match node.child(fields.data) {
                    Some(data) => data.numeric_len() == 0,
                    None => {
                        matches!(kind, Kind::Uv | Kind::Color) || mesh.polygon_vertices.is_empty()
                    }
                };
                if empty_direct
                    && !fields
                        .indices
                        .iter()
                        .any(|name| node.child(name).is_some_and(|data| data.numeric_len() != 0))
                {
                    continue;
                }
            }
            let source = LayerSource {
                mesh,
                edges: layers.edges.as_ref(),
                budget,
            };
            match kind {
                Kind::Normal => {
                    if let Some(layer) = recoverable(node, context, |context| {
                        Vectors::read(node, index, fields, &source, context)
                    })? {
                        layers.normals.push(layer);
                    }
                }
                Kind::Tangent => {
                    if let Some(mut layer) = recoverable(node, context, |context| {
                        Vectors::read(node, index, fields, &source, context)
                    })? {
                        layer.read_w(node, budget, context)?;
                        layers.tangents.push(layer);
                    }
                }
                Kind::Binormal => {
                    if let Some(layer) = recoverable(node, context, |context| {
                        Vectors::read(node, index, fields, &source, context)
                    })? {
                        layers.bitangents.push(layer);
                    }
                }
                Kind::Uv => {
                    if let Some(layer) = recoverable(node, context, |context| {
                        Vectors::read(node, index, fields, &source, context)
                    })? {
                        layers.texcoords.push(layer);
                    }
                }
                Kind::Color => {
                    if let Some(layer) = recoverable(node, context, |context| {
                        Vectors::read(node, index, fields, &source, context)
                    })? {
                        layers.colors.push(layer);
                    }
                }
                Kind::Material => {
                    if layers.materials.is_some() {
                        context.recover(
                            "fbx.geometry.layer",
                            "multiple LayerElementMaterial layers",
                            None,
                        )?;
                    } else {
                        layers.materials = recoverable(node, context, |context| {
                            Scalars::read(node, fields, &source, context, |value| {
                                value == -1 || u32::try_from(value).is_ok()
                            })
                        })?;
                    }
                }
                Kind::Smoothing => {
                    if let Some(Some(layer)) = recoverable(node, context, |context| {
                        Scalars::read_smoothing(node, fields, &source, context)
                    })? {
                        let slot = match layer.mapping() {
                            Mapping::Face | Mapping::Constant => &mut layers.smoothing.face,
                            Mapping::Edge => &mut layers.smoothing.edge,
                            Mapping::Corner => &mut layers.smoothing.corner,
                            Mapping::Vertex => &mut layers.smoothing.vertex,
                        };
                        if slot.is_some() {
                            context.recover(
                                "fbx.geometry.layer",
                                "multiple LayerElementSmoothing layers for the same output domain",
                                None,
                            )?;
                        } else {
                            *slot = Some(layer);
                        }
                    }
                }
            }
        }
        layers.normals.sort_unstable_by_key(Vectors::sort_key);
        layers.tangents.sort_unstable_by_key(Vectors::sort_key);
        layers.bitangents.sort_unstable_by_key(Vectors::sort_key);
        layers.texcoords.sort_unstable_by_key(Vectors::sort_key);
        layers.colors.sort_unstable_by_key(Vectors::sort_key);
        let uv = layers.texcoords.first();
        let (tangent, bitangent) = axis_references(geometry, uv.map(|uv| uv.id), context)?;
        layers.primary_tangent = tangent.select(&layers.tangents, uv);
        layers.primary_bitangent = bitangent.select(&layers.bitangents, uv);
        Ok(layers)
    }

    pub(super) fn material_slot(
        &self,
        face: usize,
        source: &MeshSource,
        warned: &mut bool,
        context: &mut ImportContext<'_>,
    ) -> Result<Option<usize>, ImportError> {
        let Some(materials) = &self.materials else {
            return Ok(Some(0));
        };
        if matches!(materials.mapping(), Mapping::Face | Mapping::Constant) {
            let slot = materials.at(Sample {
                face,
                ..Sample::default()
            });
            return Ok(slot.and_then(|slot| usize::try_from(slot).ok()));
        }
        let mut corners = source.corners(face);
        let first = corners.next().expect("material faces contain a corner");
        let sample = |corner| Sample::corner(source, self.edges.as_ref(), face, corner);
        let mut slot = materials.at(sample(first));
        for (index, corner) in corners.enumerate() {
            checkpoint(index, context)?;
            if materials.at(sample(corner)) != slot {
                slot = None;
                break;
            }
        }
        if slot.is_none() && !*warned {
            *warned = true;
            context.recover("fbx.geometry.material", format!("LayerElementMaterial polygon {face} has no single material slot across its corners"), None)?;
        }
        // Retain the default slot after recovery. An authored -1 still has no slot.
        Ok(slot.map_or(Some(0), |slot| usize::try_from(slot).ok()))
    }

    pub(super) fn project(
        &self,
        projection: &Projection<'_>,
        primitive: &mut Primitive,
    ) -> Result<(), ImportError> {
        let output = projection.output;
        let budget = output.budget();
        let normal = self.normals.first();
        let bitangent = self.primary_bitangent.map(|index| &self.bitangents[index]);
        let tangent = self.primary_tangent.map(|index| &self.tangents[index]);
        for (layer, target) in [
            (normal, &mut primitive.normals),
            (bitangent, &mut primitive.bitangents),
        ] {
            if let Some(layer) = layer {
                let domain = layer.mapping().domain();
                let target = target.get_or_insert_with(|| TypedAttribute::new(domain, Vec::new()));
                projection.collect(domain, &mut target.values, |sample| layer.at(sample))?;
            }
        }
        if let Some(tangent) = tangent {
            project_tangents(
                tangent,
                normal.zip(bitangent),
                projection,
                &mut primitive.tangents,
            )?;
        }

        output.reserve(
            &mut primitive.texcoords,
            self.texcoords.len(),
            "FBX UV channels",
        )?;
        for (index, layer) in self.texcoords.iter().enumerate() {
            projection.check_cancelled()?;
            let domain = layer.mapping().domain();
            let channel = output.slot(&mut primitive.texcoords, index, |_| {
                Ok(TexcoordChannel::new(
                    domain,
                    TexcoordValues::Vec2(Vec::new()),
                ))
            })?;
            let TexcoordValues::Vec2(values) = &mut channel.values else {
                unreachable!("FBX UV layers always have two lanes");
            };
            projection.collect(domain, values, |sample| layer.at(sample))?;
            if let Some((name, budget)) = layer.name.zip(budget) {
                channel.name = Some(attribute_name(name, None, budget)?);
            }
        }
        output.reserve(
            &mut primitive.colors,
            self.colors.len(),
            "FBX color channels",
        )?;
        for (index, layer) in self.colors.iter().enumerate() {
            projection.check_cancelled()?;
            let domain = layer.mapping().domain();
            let channel = output.slot(&mut primitive.colors, index, |_| {
                Ok(ColorChannel::new(
                    domain,
                    ColorInterpretation::LinearColor,
                    Vec::new(),
                ))
            })?;
            projection.collect(domain, &mut channel.values, |sample| layer.at(sample))?;
            if let Some((name, budget)) = layer.name.zip(budget) {
                channel.name = Some(attribute_name(name, None, budget)?);
            }
        }

        let extra_vectors = self.normals.len() - usize::from(normal.is_some())
            + self.tangents.len()
            - usize::from(tangent.is_some())
            + self.bitangents.len()
            - usize::from(bitangent.is_some());
        // Edge smoothing belongs to the corner's outgoing edge. A missing edge is hard.
        let custom_smoothing = [
            ("fbx.edge_smoothing", self.smoothing.edge.as_ref()),
            ("fbx.corner_smoothing", self.smoothing.corner.as_ref()),
            ("fbx.vertex_smoothing", self.smoothing.vertex.as_ref()),
        ];
        let extra_smoothing = custom_smoothing
            .iter()
            .filter(|(_, layer)| layer.is_some())
            .count();
        output.reserve(
            &mut primitive.custom_attributes,
            extra_vectors + extra_smoothing,
            "FBX custom attributes",
        )?;
        let mut custom_index = 0;
        for (prefix, layers, primary) in [
            ("fbx.normal.", self.normals.as_slice(), normal.map(|_| 0)),
            (
                "fbx.tangent.",
                self.tangents.as_slice(),
                self.primary_tangent,
            ),
            (
                "fbx.binormal.",
                self.bitangents.as_slice(),
                self.primary_bitangent,
            ),
        ] {
            for (index, layer) in layers.iter().enumerate() {
                projection.check_cancelled()?;
                if Some(index) == primary {
                    continue;
                }
                let domain = layer.mapping().domain();
                let lanes = if layer.w.is_some() { 4 } else { 3 };
                let attribute =
                    output.slot(&mut primitive.custom_attributes, custom_index, |budget| {
                        let name = attribute_name(prefix, Some(layer.id), budget)?;
                        Ok(CustomAttribute::new(
                            name,
                            domain,
                            lanes,
                            CustomAttributeData::F32(Vec::new()),
                        ))
                    })?;
                custom_index += 1;
                let CustomAttributeData::F32(values) = &mut attribute.data else {
                    unreachable!("FBX custom vector values are floats");
                };
                if lanes == 4 {
                    projection.collect_lanes::<4, _>(domain, values, |sample| {
                        let [x, y, z] = layer.at(sample);
                        [x, y, z, layer.w_at(sample).unwrap_or(0.0)]
                    })?;
                } else {
                    projection.collect_lanes(domain, values, |sample| layer.at(sample))?;
                }
            }
        }
        if let Some(layer) = &self.smoothing.face {
            projection.collect(
                AttributeDomain::Face,
                primitive.smoothing_groups.get_or_insert_with(Vec::new),
                |sample| layer.at(sample).unwrap_or(0) as u32,
            )?;
        }
        for (name, layer) in custom_smoothing
            .into_iter()
            .filter_map(|(name, layer)| layer.map(|layer| (name, layer)))
        {
            let domain = layer.mapping().domain();
            let attribute =
                output.slot(&mut primitive.custom_attributes, custom_index, |budget| {
                    let name = attribute_name(name, None, budget)?;
                    Ok(CustomAttribute::new(
                        name,
                        domain,
                        1,
                        CustomAttributeData::U32(Vec::new()),
                    ))
                })?;
            custom_index += 1;
            let CustomAttributeData::U32(values) = &mut attribute.data else {
                unreachable!("FBX smoothing values are integers");
            };
            projection.collect(domain, values, |sample| {
                layer.at(sample).unwrap_or(0) as u32
            })?;
        }
        Ok(())
    }
}

#[derive(Default)]
struct SmoothingLayers {
    face: Option<Scalars>,
    edge: Option<Scalars>,
    corner: Option<Scalars>,
    vertex: Option<Scalars>,
}

#[derive(Default)]
struct AxisReference {
    primary: Option<u32>,
    bound_to_other_uv: bool,
}

impl AxisReference {
    fn select(&self, layers: &[Vectors<'_, 3>], uv: Option<&Vectors<'_, 2>>) -> Option<usize> {
        if let Some(id) = self.primary {
            return layers.iter().position(|layer| layer.id == id);
        }
        if self.bound_to_other_uv {
            return None;
        }
        if let Some(uv) = uv {
            if let Some(index) = layers
                .iter()
                .position(|layer| uv.name.is_some() && uv.name == layer.name)
            {
                return Some(index);
            }
            if let Some(index) = layers.iter().position(|layer| layer.id == uv.id) {
                return Some(index);
            }
        }
        (!layers.is_empty()).then_some(0)
    }
}

fn axis_references(
    geometry: &FbxNode<'_>,
    primary_uv: Option<u32>,
    context: &ImportContext<'_>,
) -> Result<(AxisReference, AxisReference), ImportError> {
    let mut tangent = AxisReference::default();
    let mut bitangent = AxisReference::default();
    let Some(primary_uv) = primary_uv else {
        return Ok((tangent, bitangent));
    };
    for (index, node) in geometry.children.iter().enumerate() {
        checkpoint(index, context)?;
        if node.name != "Layer" {
            continue;
        }
        let mut uv = None;
        let mut tangent_id = None;
        let mut bitangent_id = None;
        for (index, element) in node.children.iter().enumerate() {
            checkpoint(index, context)?;
            if element.name != "LayerElement" {
                continue;
            }
            let kind = element
                .child("Type")
                .and_then(|kind| kind.text(0))
                .and_then(Kind::from_name);
            let id = element
                .child("TypedIndex")
                .and_then(|node| node.integer(0))
                .and_then(|id| u32::try_from(id).ok());
            match kind {
                Some(Kind::Uv) => uv = id,
                Some(Kind::Tangent) => tangent_id = id,
                Some(Kind::Binormal) => bitangent_id = id,
                _ => {}
            }
        }
        if uv == Some(primary_uv) {
            tangent.primary = tangent.primary.or(tangent_id);
            bitangent.primary = bitangent.primary.or(bitangent_id);
        } else if uv.is_some() {
            tangent.bound_to_other_uv |= tangent_id.is_some();
            bitangent.bound_to_other_uv |= bitangent_id.is_some();
        }
    }
    Ok((tangent, bitangent))
}

fn project_tangents(
    tangents: &Vectors<'_, 3>,
    axes: Option<(&Vectors<'_, 3>, &Vectors<'_, 3>)>,
    projection: &Projection<'_>,
    target: &mut Option<TangentAttribute>,
) -> Result<(), ImportError> {
    let domain = if let Some((normals, bitangents)) = axes {
        let mut mappings = [tangents.mapping(), normals.mapping(), bitangents.mapping()]
            .into_iter()
            .filter(|&mapping| mapping != Mapping::Constant)
            .map(Mapping::domain);
        let first = mappings.next().unwrap_or(AttributeDomain::Vertex);
        if mappings.all(|domain| domain == first) {
            first
        } else {
            AttributeDomain::Corner
        }
    } else {
        tangents.mapping().domain()
    };
    let tangent = target
        .get_or_insert_with(|| TangentAttribute::new(domain, Vec::new(), TangentBasis::Unknown));
    let mut signed = true;
    projection.collect(domain, &mut tangent.values, |sample| {
        let xyz = tangents.at(sample);
        let authored_w = tangents.w_at(sample);
        // Exporters may report an inconsistent W. Prefer the explicit tangent frame.
        let sign = axes
            .and_then(|(n, b)| tangent_sign(n.at(sample), xyz, b.at(sample)))
            .or(authored_w.filter(|w| matches!(w, -1.0 | 1.0)));
        signed &= sign.is_some();
        [xyz[0], xyz[1], xyz[2], sign.or(authored_w).unwrap_or(0.0)]
    })?;
    tangent.basis = if signed && !tangent.values.is_empty() {
        TangentBasis::SignInW
    } else {
        TangentBasis::Unknown
    };
    Ok(())
}

fn tangent_sign(normal: [f32; 3], tangent: [f32; 3], bitangent: [f32; 3]) -> Option<f32> {
    let [nx, ny, nz] = normal.map(f64::from);
    let [tx, ty, tz] = tangent.map(f64::from);
    let [bx, by, bz] = bitangent.map(f64::from);
    let determinant =
        (ny * tz - nz * ty) * bx + (nz * tx - nx * tz) * by + (nx * ty - ny * tx) * bz;
    (determinant != 0.0).then(|| determinant.signum() as f32)
}

fn attribute_name(
    prefix: &str,
    id: Option<u32>,
    budget: &DecodeBudget,
) -> Result<String, ImportError> {
    let capacity = prefix
        .len()
        .checked_add(if id.is_some() { 10 } else { 0 })
        .ok_or_else(|| invalid("FBX attribute name length overflow"))?;
    budget.charge_arrays(&[(capacity, 1)])?;
    let mut name = String::new();
    name.try_reserve_exact(capacity)
        .map_err(|_| ImportError::allocation("FBX attribute name", capacity))?;
    name.push_str(prefix);
    if let Some(id) = id {
        write!(&mut name, "{id}").expect("writing to a reserved string cannot fail");
    }
    Ok(name)
}
