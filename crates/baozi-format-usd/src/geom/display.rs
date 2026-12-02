use baozi_core::Primitive;
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::layer::Prim;
use crate::stage::display_primvars::{apply_color, read_color, read_opacity};

pub(super) fn apply(
    prim: &Prim<'_>,
    primitive: &mut Primitive,
    budget: &DecodeBudget,
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    let color = read_color(prim, ctx)?;
    let opacity = read_opacity(prim, ctx)?;
    apply_color(primitive, color, opacity, budget, ctx)
}
