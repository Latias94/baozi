//! Decode COLLADA input layouts and gather the attributes of each corner.
//! Triangles and polylist share the same interleaved index tuples. The topology
//! reader supplies face boundaries, while this layer interprets semantic offsets.

use baozi_core::{
    AttributeDomain, ColorChannel, ColorInterpretation, Primitive, TangentAttribute, TangentBasis,
    TexcoordChannel, TexcoordValues, TypedAttribute,
};
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::{
    copy_text, fragment, invalid,
    source::{self, Source},
    xml::{Document, Element},
};

use super::{UNMAPPED, checkpoint};

struct Entry<'a> {
    id: &'a str,
    element: Element<'a>,
    decoded: Option<Source<'a>>,
}

pub(super) struct Sources<'a> {
    doc: &'a Document<'a>,
    entries: Vec<Entry<'a>>,
}

impl<'a> Sources<'a> {
    pub(super) fn new(
        mesh: Element<'a>,
        doc: &'a Document<'a>,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let mut entries = budget.array(
            mesh.children_named("source").count(),
            "COLLADA mesh sources",
        )?;
        for (index, element) in mesh.children_named("source").enumerate() {
            checkpoint(index, ctx)?;
            let id = element
                .attr("id")
                .ok_or_else(|| invalid("mesh source is missing its ID"))?;
            entries.push(Entry {
                id,
                element,
                decoded: None,
            });
        }
        entries.sort_unstable_by_key(|entry| entry.id);
        Ok(Self { doc, entries })
    }

    fn load(
        &mut self,
        id: &str,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<usize, ImportError> {
        let index = self
            .entries
            .binary_search_by(|entry| entry.id.cmp(id))
            .map_err(|_| invalid(format_args!("mesh source #{id} does not exist")))?;
        let entry = &mut self.entries[index];
        if entry.decoded.is_none() {
            let doc = self.doc;
            entry.decoded = Some(source::read_with(entry.element, budget, ctx, |id| {
                doc.get(id)
            })?);
        }
        Ok(index)
    }

    fn get(&self, index: usize) -> &Source<'a> {
        self.entries[index]
            .decoded
            .as_ref()
            .expect("the layout has loaded this source")
    }
}

const XYZ: &[&[&str]] = &[&["X"], &["Y"], &["Z"]];
const XYZW: &[&[&str]] = &[&["X"], &["Y"], &["Z"], &["W"]];
const STP: &[&[&str]] = &[&["S", "U"], &["T", "V"], &["P", "W"]];
const RGBA: &[&[&str]] = &[&["R"], &["G"], &["B"], &["A"]];

pub(super) struct PositionInput {
    source: usize,
    components: Components,
}

pub(super) struct Projection {
    pub(super) indices: Vec<u32>,
    pub(super) control_points: Vec<u32>,
    pub(super) positions: Vec<[f64; 3]>,
}

impl PositionInput {
    pub(super) fn read(
        vertices: Element<'_>,
        sources: &mut Sources<'_>,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let mut inputs = vertices
            .children_named("input")
            .filter(|input| input.attr("semantic") == Some("POSITION"));
        let input = inputs
            .next()
            .ok_or_else(|| invalid("vertices is missing its POSITION input"))?;
        if inputs.next().is_some() {
            return Err(invalid("vertices has duplicate POSITION inputs"));
        }
        let source = sources.load(reference(input)?, budget, ctx)?;
        let components = Components::read(sources.get(source), "POSITION", 3, XYZ)?;
        Ok(Self { source, components })
    }

    pub(super) fn count(&self, sources: &Sources<'_>) -> usize {
        sources.get(self.source).count()
    }

    fn row(&self, sources: &Sources<'_>, index: usize) -> Result<[f64; 3], ImportError> {
        let row = sources.get(self.source).float_row(index)?;
        Ok(self.components.lanes::<3>().map(|lane| row[lane]))
    }

    pub(super) fn all_rows(
        &self,
        sources: &Sources<'_>,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<Vec<[f64; 3]>, ImportError> {
        let count = self.count(sources);
        let mut positions = budget.array(count, "COLLADA control point positions")?;
        for index in 0..count {
            checkpoint(index, ctx)?;
            positions.push(self.row(sources, index)?);
        }
        Ok(positions)
    }

    pub(super) fn project(
        &self,
        sources: &Sources<'_>,
        points: impl ExactSizeIterator<Item = u32> + Clone,
        remap: &mut [u32],
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<Projection, ImportError> {
        let mut indices = budget.array(points.len(), "COLLADA primitive indices")?;
        let mut vertices = 0;
        for (corner, point) in points.clone().enumerate() {
            checkpoint(corner, ctx)?;
            let mapped = remap.get_mut(point as usize).ok_or_else(|| {
                invalid(format_args!(
                    "POSITION index {point} is outside its accessor count"
                ))
            })?;
            if *mapped == UNMAPPED {
                *mapped = vertices;
                vertices += 1;
            }
            indices.push(*mapped);
        }
        let vertices = vertices as usize;
        budget.count_geometry(vertices, 0)?;
        let mut positions = budget.array(vertices, "COLLADA positions")?;
        let mut control_points = budget.array(vertices, "COLLADA control points")?;
        // First-use ordering allows materializing each point once. Clear only
        // the touched remap entries so the table can serve the next primitive.
        for (corner, (&mapped, point)) in indices.iter().zip(points).enumerate() {
            checkpoint(corner, ctx)?;
            if mapped as usize == control_points.len() {
                positions.push(self.row(sources, point as usize)?);
                control_points.push(point);
                remap[point as usize] = UNMAPPED;
            }
        }
        Ok(Projection {
            indices,
            control_points,
            positions,
        })
    }
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Semantic {
    Normal,
    Texcoord,
    Color,
    Tangent,
    Bitangent,
}

impl Semantic {
    fn read(name: &str) -> Option<Self> {
        Some(match name {
            "NORMAL" => Self::Normal,
            "TEXCOORD" => Self::Texcoord,
            "COLOR" => Self::Color,
            "TEXTANGENT" | "TANGENT" => Self::Tangent,
            "TEXBINORMAL" | "BINORMAL" => Self::Bitangent,
            _ => return None,
        })
    }

    fn components(self, source: &Source<'_>, name: &str) -> Result<Components, ImportError> {
        let (minimum, names) = match self {
            Self::Normal | Self::Bitangent => (3, XYZ),
            Self::Tangent => (3, XYZW),
            Self::Texcoord => (2, STP),
            Self::Color => (3, RGBA),
        };
        Components::read(source, name, minimum, names)
    }

    fn channel(self) -> bool {
        matches!(self, Self::Texcoord | Self::Color)
    }
}

struct Components {
    lanes: [usize; 4],
    width: usize,
}

impl Components {
    fn read(
        source: &Source<'_>,
        semantic: &str,
        minimum: usize,
        names: &[&[&str]],
    ) -> Result<Self, ImportError> {
        let width = source.width();
        if !source.is_float() || !(minimum..=names.len()).contains(&width) {
            return Err(invalid(format_args!(
                "{semantic} needs a float accessor with {minimum} to {} visible components",
                names.len(),
            )));
        }
        let mut lanes = [0, 1, 2, 3];
        let mut named = 0;
        for (component, aliases) in names.iter().take(width).enumerate() {
            let mut lane = None;
            for alias in *aliases {
                lane = lane.or(source.lane(alias)?);
            }
            if let Some(lane) = lane {
                lanes[component] = lane;
                named += 1;
            }
        }
        // Partially named accessors would mix semantic and positional order.
        // Use one convention for the entire row.
        if named != 0 && named != width {
            return Err(invalid(format_args!(
                "incomplete named components in {semantic} accessor"
            )));
        }
        Ok(Self { lanes, width })
    }

    fn lanes<const N: usize>(&self) -> [usize; N] {
        std::array::from_fn(|index| self.lanes[index])
    }
}

struct Input<'a> {
    name: &'a str,
    semantic: Semantic,
    set: u32,
    offset: usize,
    source: usize,
    components: Components,
}

pub(super) struct Layout<'a> {
    pub(super) stride: usize,
    pub(super) position_offset: usize,
    attributes: Vec<Input<'a>>,
}

impl<'a> Layout<'a> {
    pub(super) fn read(
        element: Element<'a>,
        vertices: Element<'a>,
        count: usize,
        sources: &mut Sources<'a>,
        budget: &DecodeBudget,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Option<Self>, ImportError> {
        if count == 0 && element.child("input").is_none() {
            return Ok(None);
        }
        let mut position_offset = None;
        let mut stride = 1;
        // Offsets may repeat or leave gaps. Even unsupported semantics still
        // occupy their authored lanes in each index tuple.
        for input in element.children_named("input") {
            let offset = source::number(input, "offset", Some(0))?;
            stride = stride.max(
                offset
                    .checked_add(1)
                    .ok_or_else(|| invalid("mesh input offset overflow"))?,
            );
            if input.attr("semantic") == Some("VERTEX") {
                if position_offset.replace(offset).is_some() {
                    return Err(invalid("primitive has duplicate VERTEX inputs"));
                }
                if Some(reference(input)?) != vertices.attr("id") {
                    return Err(invalid("VERTEX input must reference this mesh's vertices"));
                }
            }
        }
        let position_offset =
            position_offset.ok_or_else(|| invalid("primitive is missing its VERTEX input"))?;
        let max_attributes = element.children_named("input").count() - 1
            + vertices.children_named("input").count()
            - 1;
        let mut attributes = budget.array(max_attributes, "COLLADA primitive input layout")?;
        // The VERTEX index addresses every input bundled under vertices,
        // not just POSITION. Direct primitive inputs have their own offsets.
        for input in vertices.children_named("input") {
            if input.attr("semantic") != Some("POSITION")
                && let Some(input) = read_attribute(input, position_offset, sources, budget, ctx)?
            {
                attributes.push(input);
            }
        }
        for input in element.children_named("input") {
            if input.attr("semantic") != Some("VERTEX") {
                let offset = source::number(input, "offset", Some(0))?;
                if let Some(input) = read_attribute(input, offset, sources, budget, ctx)? {
                    attributes.push(input);
                }
            }
        }
        attributes.sort_unstable_by_key(|input| (input.semantic, input.set));
        if attributes
            .windows(2)
            .any(|pair| (pair[0].semantic, pair[0].set) == (pair[1].semantic, pair[1].set))
        {
            return Err(invalid(
                "duplicate semantic and set in the primitive input layout",
            ));
        }
        let mut kept = 0;
        let mut last = None;
        for index in 0..attributes.len() {
            let input = &attributes[index];
            if !input.semantic.channel() && last == Some(input.semantic) {
                ctx.recover(
                    "collada.mesh_attribute_set",
                    format!(
                        "COLLADA {} set {} has no additional direction channel",
                        input.name, input.set
                    ),
                    None,
                )?;
                continue;
            }
            last = Some(input.semantic);
            attributes.swap(kept, index);
            kept += 1;
        }
        attributes.truncate(kept);
        Ok(Some(Self {
            stride,
            position_offset,
            attributes,
        }))
    }

    pub(super) fn project(
        &self,
        part: &mut Primitive,
        sources: &Sources<'_>,
        tuples: std::slice::ChunksExact<'_, u32>,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<(), ImportError> {
        part.texcoords = budget.array(
            self.attributes
                .iter()
                .filter(|input| input.semantic == Semantic::Texcoord)
                .count(),
            "COLLADA UV channels",
        )?;
        part.colors = budget.array(
            self.attributes
                .iter()
                .filter(|input| input.semantic == Semantic::Color)
                .count(),
            "COLLADA color channels",
        )?;
        // Keep independently indexed UVs and normals at corners so position
        // deduplication cannot erase seams.
        let corner = AttributeDomain::Corner;
        for input in &self.attributes {
            let source = sources.get(input.source);
            let mut rows = Rows {
                input,
                source,
                tuples: tuples.clone(),
                budget,
                ctx,
            };
            match input.semantic {
                Semantic::Normal => {
                    part.normals = Some(TypedAttribute::new(corner, rows.collect::<3, 3>([0.; 3])?))
                }
                Semantic::Bitangent => {
                    part.bitangents =
                        Some(TypedAttribute::new(corner, rows.collect::<3, 3>([0.; 3])?))
                }
                Semantic::Tangent => {
                    part.tangents = Some(TangentAttribute::new(
                        corner,
                        rows.rgba()?,
                        TangentBasis::Unknown,
                    ))
                }
                Semantic::Texcoord => {
                    let values = match input.components.width {
                        2 => TexcoordValues::Vec2(rows.collect::<2, 2>([0.; 2])?),
                        _ => TexcoordValues::Vec3(rows.collect::<3, 3>([0.; 3])?),
                    };
                    let mut channel = TexcoordChannel::new(corner, values);
                    channel.name = Some(copy_text(&format!("TEXCOORD_{}", input.set), ctx)?);
                    part.texcoords.push(channel);
                }
                Semantic::Color => {
                    let mut channel =
                        ColorChannel::new(corner, ColorInterpretation::LinearColor, rows.rgba()?);
                    channel.name = Some(copy_text(&format!("COLOR_{}", input.set), ctx)?);
                    part.colors.push(channel);
                }
            }
        }
        Ok(())
    }
}

fn read_attribute<'a>(
    input: Element<'a>,
    offset: usize,
    sources: &mut Sources<'a>,
    budget: &DecodeBudget,
    ctx: &mut ImportContext<'_>,
) -> Result<Option<Input<'a>>, ImportError> {
    let name = input
        .attr("semantic")
        .ok_or_else(|| invalid("mesh input is missing its semantic"))?;
    if matches!(name, "POSITION" | "VERTEX") {
        return Err(invalid(
            "POSITION belongs to vertices and VERTEX belongs to a primitive",
        ));
    }
    let id = reference(input)?;
    let Some(semantic) = Semantic::read(name) else {
        ctx.recover(
            "collada.mesh_semantic",
            format!("unsupported COLLADA mesh input semantic {name}"),
            None,
        )?;
        return Ok(None);
    };
    let set = u32::try_from(source::number(input, "set", Some(0))?)
        .map_err(|_| invalid("mesh input set exceeds u32"))?;
    let source = sources.load(id, budget, ctx)?;
    let components = semantic.components(sources.get(source), name)?;
    Ok(Some(Input {
        name,
        semantic,
        set,
        offset,
        source,
        components,
    }))
}

fn reference(input: Element<'_>) -> Result<&str, ImportError> {
    fragment(
        input
            .attr("source")
            .ok_or_else(|| invalid("mesh input is missing its source"))?,
    )
}

struct Rows<'a, 'xml, 'tuples, 'ctx> {
    input: &'a Input<'xml>,
    source: &'a Source<'xml>,
    tuples: std::slice::ChunksExact<'tuples, u32>,
    budget: &'a DecodeBudget,
    ctx: &'a ImportContext<'ctx>,
}

impl Rows<'_, '_, '_, '_> {
    fn collect<const N: usize, const OUT: usize>(
        &mut self,
        defaults: [f32; OUT],
    ) -> Result<Vec<[f32; OUT]>, ImportError> {
        let mut values = self
            .budget
            .array(self.tuples.len(), "COLLADA corner attributes")?;
        let lanes = self.input.components.lanes::<N>();
        for (corner, tuple) in self.tuples.by_ref().enumerate() {
            checkpoint(corner, self.ctx)?;
            let row = self.source.float_row(tuple[self.input.offset] as usize)?;
            let mut components = defaults;
            for (component, lane) in components.iter_mut().zip(lanes) {
                *component = row[lane] as f32;
                if !component.is_finite() {
                    return Err(invalid(format_args!(
                        "{} component is outside the f32 range",
                        self.input.name
                    )));
                }
            }
            values.push(components);
        }
        Ok(values)
    }

    fn rgba(&mut self) -> Result<Vec<[f32; 4]>, ImportError> {
        match self.input.components.width {
            3 => self.collect::<3, 4>([0., 0., 0., 1.]),
            _ => self.collect::<4, 4>([0.; 4]),
        }
    }
}
