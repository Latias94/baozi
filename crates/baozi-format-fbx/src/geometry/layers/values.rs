use baozi_core::AttributeDomain;
use baozi_import::{DecodeBudget, ImportContext, ImportError, ImportErrorKind};

use super::super::{MeshSource, checkpoint, edges::Edges, projection::Sample};
use crate::{invalid, tree::FbxNode};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mapping {
    Vertex,
    Corner,
    Face,
    Edge,
    Constant,
}

impl Mapping {
    pub(super) fn from_node(node: &FbxNode<'_>) -> Option<Self> {
        match node.child("MappingInformationType")?.text(0)? {
            "ByVertice" | "ByVertex" | "ByControlPoint" => Some(Self::Vertex),
            "ByPolygonVertex" => Some(Self::Corner),
            "ByPolygon" => Some(Self::Face),
            "ByEdge" => Some(Self::Edge),
            "AllSame" => Some(Self::Constant),
            _ => None,
        }
    }

    pub(super) fn domain(self) -> AttributeDomain {
        match self {
            Self::Vertex | Self::Constant => AttributeDomain::Vertex,
            Self::Corner | Self::Edge => AttributeDomain::Corner,
            Self::Face => AttributeDomain::Face,
        }
    }

    fn row(self, sample: Sample) -> Option<usize> {
        match self {
            Self::Vertex => Some(sample.point),
            Self::Corner => Some(sample.corner),
            Self::Face => Some(sample.face),
            Self::Edge => sample.edge,
            Self::Constant => Some(0),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Fields {
    pub(super) data: &'static str,
    pub(super) indices: &'static [&'static str],
    pub(super) implicit_direct: bool,
}

pub(super) struct LayerSource<'a> {
    pub(super) mesh: &'a MeshSource,
    pub(super) edges: Option<&'a Edges>,
    pub(super) budget: &'a DecodeBudget,
}

struct Layout {
    mapping: Mapping,
    indices: Option<Vec<i64>>,
}

impl Layout {
    fn read(
        node: &FbxNode<'_>,
        fields: Fields,
        count: usize,
        source: &LayerSource<'_>,
        context: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let mapping = Mapping::from_node(node).ok_or_else(|| {
            match node
                .child("MappingInformationType")
                .and_then(|node| node.text(0))
            {
                Some(value) => invalid(format_args!(
                    "unsupported MappingInformationType '{value:.48}'"
                )),
                None => invalid("missing MappingInformationType"),
            }
        })?;
        let rows = match mapping {
            Mapping::Vertex => source.mesh.control_point_count(),
            Mapping::Corner => source.mesh.polygon_vertices.len(),
            Mapping::Face => source.mesh.polygon_ends.len(),
            Mapping::Constant => 1,
            Mapping::Edge => {
                source
                    .edges
                    .ok_or_else(|| invalid("ByEdge requires an Edges table"))?
                    .count
            }
        };
        let indexed = match node
            .child("ReferenceInformationType")
            .and_then(|node| node.text(0))
        {
            Some("Direct") => false,
            Some("IndexToDirect" | "Index") => true,
            Some(value) => {
                return Err(invalid(format_args!(
                    "unsupported ReferenceInformationType '{value:.48}'"
                )));
            }
            None => return Err(invalid("missing ReferenceInformationType")),
        };
        let slot_node = fields.indices.iter().find_map(|field| node.child(field));
        let indices = match (indexed, slot_node) {
            (true, Some(indices)) => Some(indices.integers(source.budget, context)?),
            (true, None) if !fields.implicit_direct => {
                return Err(invalid("IndexToDirect requires an index array"));
            }
            _ => None,
        };
        if indices.as_ref().map_or(count, Vec::len) < rows {
            return Err(invalid(format_args!(
                "{} has fewer entries than its mapping requires ({rows})",
                fields.data
            )));
        }
        if let Some(indices) = &indices {
            for (row, &index) in indices[..rows].iter().enumerate() {
                checkpoint(row, context)?;
                if !usize::try_from(index).is_ok_and(|index| index < count) {
                    return Err(invalid(format_args!(
                        "{} index {index} at row {row} is outside its direct array",
                        fields.data
                    )));
                }
            }
        }
        Ok(Self { mapping, indices })
    }

    fn index(&self, sample: Sample) -> Option<usize> {
        let row = self.mapping.row(sample)?;
        Some(
            self.indices
                .as_ref()
                .map_or(row, |indices| indices[row] as usize),
        )
    }
}

pub(super) struct Scalars {
    layout: Layout,
    values: Vec<i64>,
}

impl Scalars {
    pub(super) fn read_smoothing(
        node: &FbxNode<'_>,
        fields: Fields,
        source: &LayerSource<'_>,
        context: &ImportContext<'_>,
    ) -> Result<Option<Self>, ImportError> {
        let Some(data) = node
            .child(fields.data)
            .filter(|node| node.numeric_len() != 0)
        else {
            return Ok(None);
        };
        if Mapping::from_node(node) == Some(Mapping::Edge)
            && source.edges.is_none()
            && node
                .child("ReferenceInformationType")
                .and_then(|node| node.text(0))
                == Some("Direct")
        {
            // MotionBuilder may omit Edges when every smoothing flag is hard.
            let mut values = data.integers(source.budget, context)?;
            for (row, &value) in values.iter().enumerate() {
                checkpoint(row, context)?;
                if value != 0 {
                    return Err(invalid("nonzero ByEdge smoothing requires an Edges table"));
                }
            }
            values.truncate(1);
            return Ok(Some(Self {
                layout: Layout {
                    mapping: Mapping::Constant,
                    indices: None,
                },
                values,
            }));
        }
        Self::read(node, fields, source, context, |value| {
            (i64::from(i32::MIN)..=i64::from(u32::MAX)).contains(&value)
        })
        .map(Some)
    }

    pub(super) fn read(
        node: &FbxNode<'_>,
        fields: Fields,
        source: &LayerSource<'_>,
        context: &ImportContext<'_>,
        valid: impl Fn(i64) -> bool,
    ) -> Result<Self, ImportError> {
        let data = node
            .child(fields.data)
            .ok_or_else(|| invalid(format_args!("missing {} array", fields.data)))?;
        let layout = Layout::read(node, fields, data.numeric_len(), source, context)?;
        let values = data.integers(source.budget, context)?;
        for (row, &value) in values.iter().enumerate() {
            checkpoint(row, context)?;
            if !valid(value) {
                return Err(invalid(format_args!(
                    "{} value {value} at row {row} is out of range",
                    fields.data
                )));
            }
        }
        Ok(Self { layout, values })
    }

    pub(super) fn mapping(&self) -> Mapping {
        self.layout.mapping
    }

    pub(super) fn at(&self, sample: Sample) -> Option<i64> {
        Some(self.values[self.layout.index(sample)?])
    }
}

pub(super) struct Vectors<'a, const N: usize> {
    layout: Layout,
    values: Vec<f64>,
    pub(super) w: Option<Vec<f64>>,
    pub(super) name: Option<&'a str>,
    pub(super) id: u32,
    original_index: usize,
}

impl<'a, const N: usize> Vectors<'a, N> {
    pub(super) fn read(
        node: &'a FbxNode<'_>,
        original_index: usize,
        fields: Fields,
        source: &LayerSource<'_>,
        context: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let data = node
            .child(fields.data)
            .ok_or_else(|| invalid(format_args!("missing {} array", fields.data)))?;
        let scalars = data.numeric_len();
        if !scalars.is_multiple_of(N) {
            return Err(invalid(format_args!(
                "{} must contain {N}-component tuples",
                fields.data
            )));
        }
        let layout = Layout::read(node, fields, scalars / N, source, context)?;
        if layout.mapping == Mapping::Edge
            && source.edges.is_some_and(|edges| !edges.covers_corners)
        {
            return Err(invalid(
                "ByEdge has a polygon edge without a unique entry in Edges",
            ));
        }
        let values = floats(data, source.budget, context)?;
        let name = node
            .child("Name")
            .and_then(|name| name.text(0))
            .filter(|name| !name.is_empty());
        let id = u32::try_from(node.integer(0).unwrap_or(0))
            .map_err(|_| invalid("layer typed index is out of range"))?;
        Ok(Self {
            layout,
            values,
            w: None,
            name,
            id,
            original_index,
        })
    }

    pub(super) fn sort_key(&self) -> (u32, usize) {
        (self.id, self.original_index)
    }

    pub(super) fn mapping(&self) -> Mapping {
        self.layout.mapping
    }

    pub(super) fn at(&self, sample: Sample) -> [f32; N] {
        let index = self
            .layout
            .index(sample)
            .expect("vector mapping covers its projected domain");
        std::array::from_fn(|lane| self.values[index * N + lane] as f32)
    }

    pub(super) fn w_at(&self, sample: Sample) -> Option<f32> {
        let w = self.w.as_ref()?;
        Some(w[self.layout.index(sample)?] as f32)
    }

    pub(super) fn read_w(
        &mut self,
        node: &FbxNode<'_>,
        budget: &DecodeBudget,
        context: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let Some(w) = node.child("TangentsW") else {
            return Ok(());
        };
        self.w = recoverable(w, context, |context| {
            if w.numeric_len() != self.values.len() / N {
                return Err(invalid("expected one TangentsW value per direct tangent"));
            }
            floats(w, budget, context)
        })?;
        Ok(())
    }
}

fn floats(
    node: &FbxNode<'_>,
    budget: &DecodeBudget,
    context: &ImportContext<'_>,
) -> Result<Vec<f64>, ImportError> {
    let values = node.floats(budget, context)?;
    for (row, &value) in values.iter().enumerate() {
        checkpoint(row, context)?;
        if !(value as f32).is_finite() {
            return Err(invalid(format_args!(
                "{} component {row} cannot be represented as f32",
                node.name
            )));
        }
    }
    Ok(values)
}

pub(super) fn recoverable<T>(
    node: &FbxNode<'_>,
    context: &mut ImportContext<'_>,
    read: impl FnOnce(&ImportContext<'_>) -> Result<T, ImportError>,
) -> Result<Option<T>, ImportError> {
    match read(context) {
        Ok(value) => Ok(Some(value)),
        Err(error) if matches!(error.kind(), ImportErrorKind::InvalidData { .. }) => {
            let message = match node.integer(0) {
                Some(id) => format!("{} {id}: {error}", node.name),
                None => format!("{}: {error}", node.name),
            };
            context.recover("fbx.geometry.layer", message, None)?;
            Ok(None)
        }
        Err(error) => Err(error),
    }
}
