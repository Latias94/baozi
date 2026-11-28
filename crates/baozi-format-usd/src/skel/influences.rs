use baozi_core::InfluenceRows;
use baozi_import::{ByteReservation, DecodeBudget, ImportContext, ImportError};

use crate::{
    invalid,
    layer::{Value, field},
    mesh::Geometry,
    stage::Index,
    xform::{checkpoint, scalar},
};

use super::{JointOrder, scratch, token};

const JOINTS: &str = "primvars:skel:jointIndices";
const WEIGHTS: &str = "primvars:skel:jointWeights";
const JOINT_SELECTORS: &str = "primvars:skel:jointIndices:indices";
const WEIGHT_SELECTORS: &str = "primvars:skel:jointWeights:indices";

pub(super) struct Binding<'a, 'data> {
    indices: Rows<'a, 'data>,
    weights: Rows<'a, 'data>,
    width: usize,
    count: usize,
    constant: bool,
}

impl<'a, 'data> Binding<'a, 'data> {
    pub(super) fn read(
        index: &Index<'a, 'data>,
        row: usize,
        point_count: usize,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Option<Self>, ImportError> {
        let indices = authored(index, row, JOINTS);
        let weights = authored(index, row, WEIGHTS);
        let path = index.path(row);
        diagnose_binding_motion(index, row, &[JOINTS, WEIGHTS], ctx)?;
        let (indices, weights) = match (indices, weights) {
            (Some(indices), Some(weights)) => (indices, weights),
            (None, None) => return Ok(None),
            _ => {
                ctx.recover(
                    "usd.skel_influences",
                    format!("incomplete joint influences at {path}"),
                    None,
                )?;
                return Ok(None);
            }
        };
        diagnose_binding_motion(
            index,
            row,
            &[
                "primvars:skel:geomBindTransform",
                "primvars:skel:skinningMethod",
                "skel:joints",
            ],
            ctx,
        )?;
        diagnose_motion_on_prim(index, indices.0, JOINT_SELECTORS, ctx)?;
        diagnose_motion_on_prim(index, weights.0, WEIGHT_SELECTORS, ctx)?;
        if let Some((_, method)) = authored(index, row, "primvars:skel:skinningMethod")
            && method.text() != Some("classicLinear")
        {
            ctx.recover(
                "usd.skel_method",
                format!("unsupported skinning method {:?} at {path}", method.text()),
                None,
            )?;
            return Ok(None);
        }
        let Some(indices) = Rows::read(index, indices, JOINTS, JOINT_SELECTORS, path, ctx)? else {
            return Ok(None);
        };
        let Some(weights) = Rows::read(index, weights, WEIGHTS, WEIGHT_SELECTORS, path, ctx)?
        else {
            return Ok(None);
        };
        if indices.width != weights.width || indices.constant != weights.constant {
            return Err(invalid(format_args!(
                "joint indices and weights on {path} have different layouts"
            )));
        }
        let width = indices.width;
        let constant = indices.constant;
        let count = if constant { 1 } else { point_count };
        if indices.len() != count || weights.len() != count {
            return Err(invalid(format_args!(
                "joint influence rows on {path} do not match the authored point count or constant domain"
            )));
        }
        Ok(Some(Self {
            indices,
            weights,
            width,
            count,
            constant,
        }))
    }

    pub(super) fn apply(
        &self,
        geometry: &mut Geometry<'_>,
        remap: &JointRemap,
        path: &str,
        budget: &DecodeBudget,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let cells = self
            .count
            .checked_mul(self.width)
            .ok_or_else(|| invalid("source influence count overflows"))?;
        let (mut flattened, _bytes) = scratch(cells, "OpenUSD source influence rows", ctx)?;
        let mut first_non_unit = None;
        for point in 0..self.count {
            checkpoint(point, ctx)?;
            let indices = self.indices.row(point)?;
            let weights = self.weights.row(point)?;
            let mut sum = 0.0_f64;
            for (lane, (joint, weight)) in indices.iter().zip(weights).enumerate() {
                checkpoint(lane, ctx)?;
                let joint = remap.lookup(joint)?;
                let weight = scalar(weight)? as f32;
                if !weight.is_finite() || weight < 0.0 {
                    return Err(invalid(format_args!(
                        "invalid joint weight at source point {point} on {path}"
                    )));
                }
                sum += f64::from(weight);
                flattened.push((joint, weight));
            }
            if (sum - 1.0).abs() > 1e-6 && first_non_unit.is_none() {
                first_non_unit = Some((point, sum));
            }
        }
        if let Some((point, sum)) = first_non_unit {
            // USD applies skeleton placement after blending. Baozi's world-space palette
            // applies it to each influence, which is equivalent for unit sums.
            ctx.recover("usd.skel_weights", format!("joint weights at source point {point} on {path} sum to {sum}, which can change placement"), None)?;
        }
        if geometry.mesh.primitives.len() != geometry.source_points.len() {
            return Err(invalid(
                "projected meshes and joint source point maps disagree",
            ));
        }
        for (primitive, sources) in geometry
            .mesh
            .primitives
            .iter_mut()
            .zip(&geometry.source_points)
        {
            ctx.check_cancelled()?;
            if primitive.positions.len() != sources.len() {
                return Err(invalid(
                    "projected joint source point map has the wrong vertex count",
                ));
            }
            let offsets_len = sources
                .len()
                .checked_add(1)
                .ok_or_else(|| invalid("influence offset count overflows"))?;
            let cells = sources
                .len()
                .checked_mul(self.width)
                .filter(|&cells| cells <= u32::MAX as usize)
                .ok_or_else(|| invalid("projected influence count exceeds u32"))?;
            let mut offsets = budget.array(offsets_len, "OpenUSD influence offsets")?;
            let mut joints = budget.array(cells, "OpenUSD influence joint indices")?;
            let mut weights = budget.array(cells, "OpenUSD influence weights")?;
            offsets.push(0);
            for (vertex, &source) in sources.iter().enumerate() {
                checkpoint(vertex, ctx)?;
                let row = if self.constant { 0 } else { source as usize };
                if row >= self.count {
                    return Err(invalid(
                        "projected source point is outside the joint influence rows",
                    ));
                }
                let start = row * self.width;
                for (lane, &(joint, weight)) in
                    flattened[start..start + self.width].iter().enumerate()
                {
                    checkpoint(lane, ctx)?;
                    joints.push(joint);
                    weights.push(weight);
                }
                offsets.push(joints.len() as u32);
            }
            primitive.influences = Some(InfluenceRows::new(offsets, joints, weights));
        }
        Ok(())
    }
}

struct Rows<'a, 'data> {
    values: &'a [Value<'data>],
    selectors: Option<&'a [Value<'data>]>,
    width: usize,
    constant: bool,
}

impl<'a, 'data> Rows<'a, 'data> {
    fn read(
        index: &Index<'a, 'data>,
        (owner, value): (usize, &'a Value<'data>),
        name: &str,
        indices_name: &str,
        path: &str,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Option<Self>, ImportError> {
        let prim = index.nth(owner);
        let property = prim
            .property(name)
            .expect("inherited skinning property exists");
        let constant = match field(&property.fields, "interpolation") {
            None => true,
            Some(value) => match value.text() {
                Some("constant") => true,
                Some("vertex") => false,
                interpolation => {
                    ctx.recover(
                        "usd.skel_influences",
                        format!("unsupported interpolation {interpolation:?} for {name} at {path}"),
                        None,
                    )?;
                    return Ok(None);
                }
            },
        };
        let width = match field(&property.fields, "elementSize") {
            None => 1,
            Some(value) => value
                .integer()
                .and_then(|width| usize::try_from(width).ok())
                .filter(|&width| width > 0)
                .ok_or_else(|| invalid(format_args!("invalid {name} elementSize at {path}")))?,
        };
        let Value::Array(values) = value else {
            return Err(invalid(format_args!("{name} at {path} must be an array")));
        };
        if values.len() % width != 0 {
            return Err(invalid(format_args!(
                "{name} rows at {path} do not match elementSize"
            )));
        }
        let selectors = match prim.value(indices_name) {
            None | Some(Value::None) => None,
            Some(Value::Array(values)) => Some(values.as_slice()),
            _ => {
                return Err(invalid(format_args!(
                    "{indices_name} at {path} must be an array"
                )));
            }
        };
        Ok(Some(Self {
            values,
            selectors,
            width,
            constant,
        }))
    }

    fn len(&self) -> usize {
        self.selectors
            .map_or(self.values.len() / self.width, <[_]>::len)
    }

    fn row(&self, point: usize) -> Result<&[Value<'data>], ImportError> {
        let table_row = if let Some(selectors) = self.selectors {
            index(
                &selectors[point],
                self.values.len() / self.width,
                "joint primvar",
            )?
        } else {
            point
        };
        let start = table_row * self.width;
        Ok(&self.values[start..start + self.width])
    }
}

pub(super) enum JointRemap {
    SkeletonOrder(usize),
    MeshOrder {
        joints: Vec<u32>,
        _bytes: ByteReservation,
    },
}

impl JointRemap {
    pub(super) fn read(
        authored: Option<&Value<'_>>,
        order: JointOrder<'_, '_>,
        ctx: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let tokens = match authored {
            None | Some(Value::None) => return Ok(Self::SkeletonOrder(order.len())),
            Some(Value::Array(tokens)) => tokens,
            _ => return Err(invalid("skel:joints must be a token array")),
        };
        let (mut joints, bytes) = scratch(tokens.len(), "OpenUSD mesh joint order", ctx)?;
        for (i, name) in tokens.iter().enumerate() {
            checkpoint(i, ctx)?;
            let name = token(name)?;
            let joint = order.find(name).ok_or_else(|| {
                invalid(format_args!(
                    "mesh joint {name:?} is absent from its skeleton"
                ))
            })?;
            joints.push(joint as u32);
        }
        Ok(Self::MeshOrder {
            joints,
            _bytes: bytes,
        })
    }

    fn lookup(&self, joint: &Value<'_>) -> Result<u32, ImportError> {
        match self {
            Self::SkeletonOrder(len) => Ok(index(joint, *len, "joint influence")? as u32),
            Self::MeshOrder { joints, .. } => {
                Ok(joints[index(joint, joints.len(), "joint influence")?])
            }
        }
    }
}

fn authored<'a, 'data>(
    index: &Index<'a, 'data>,
    row: usize,
    name: &str,
) -> Option<(usize, &'a Value<'data>)> {
    index
        .inherited(row, name)
        .filter(|(_, value)| !matches!(value, Value::None))
}

fn diagnose_binding_motion<const N: usize>(
    index: &Index<'_, '_>,
    row: usize,
    names: &[&str; N],
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    let mut pending = [true; N];
    for ancestor in std::iter::successors(Some(row), |&row| index.parent(row)) {
        let mut resolved = [false; N];
        for (i, property) in index.nth(ancestor).properties.iter().enumerate() {
            checkpoint(i, ctx)?;
            let authored = property.name.as_ref();
            let name = binding_name(authored);
            let Some(slot) = names.iter().position(|&candidate| candidate == name) else {
                continue;
            };
            if !pending[slot] {
                continue;
            }
            if authored == name {
                resolved[slot] |= property.value.is_some();
            } else if property.value.as_ref().is_some_and(super::has_value) {
                binding_motion_loss(name, index.path(ancestor), ctx)?;
                // The stronger dynamic opinion owns this diagnostic even if its default is absent.
                pending[slot] = false;
            }
        }
        for (pending, resolved) in pending.iter_mut().zip(resolved) {
            *pending &= !resolved;
        }
        if !pending.contains(&true) {
            break;
        }
    }
    Ok(())
}

fn diagnose_motion_on_prim(
    index: &Index<'_, '_>,
    row: usize,
    name: &str,
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    for (i, property) in index.nth(row).properties.iter().enumerate() {
        checkpoint(i, ctx)?;
        if property.name != name
            && binding_name(&property.name) == name
            && property.value.as_ref().is_some_and(super::has_value)
        {
            return binding_motion_loss(name, index.path(row), ctx);
        }
    }
    Ok(())
}

fn binding_name(name: &str) -> &str {
    name.strip_suffix(".timeSamples")
        .or_else(|| name.strip_suffix(".connect"))
        .unwrap_or(name)
}

fn binding_motion_loss(
    name: &str,
    path: &str,
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    ctx.recover(
        "usd.skel_binding_animation",
        format!("animated or connected {name} at {path} is outside the runtime profile"),
        None,
    )
}

fn index(value: &Value<'_>, length: usize, label: &str) -> Result<usize, ImportError> {
    value
        .integer()
        .and_then(|index| usize::try_from(index).ok())
        .filter(|&index| index < length)
        .ok_or_else(|| invalid(format_args!("{label} index is out of range")))
}
