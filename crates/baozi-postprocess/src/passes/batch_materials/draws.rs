use std::{borrow::Cow, collections::HashMap};

use baozi_core::{MaterialId, Primitive, TopologyKind};

use super::{MergeRules, PassContext, PostProcessError, checkpoint, ordered_decals};
use crate::passes::{
    bounds::primitive_bounds,
    optimize_meshes::{append_draw, matching_draws},
};

pub(super) struct Draw<'a> {
    pub(super) source: usize,
    primitive: Cow<'a, Primitive>,
}

impl Draw<'_> {
    pub(super) fn finish(self, context: &PassContext<'_>) -> Result<Primitive, PostProcessError> {
        let refresh_bounds = matches!(self.primitive, Cow::Owned(_));
        let mut draw = self.primitive.into_owned();
        if refresh_bounds {
            draw.bounds = primitive_bounds(&draw, false, context)?.0;
        }
        Ok(draw)
    }
}

pub(super) struct DrawBatches<'a> {
    pub(super) draws: Vec<Draw<'a>>,
    active: HashMap<Option<MaterialId>, Vec<usize>>,
    packed_blends: &'a [bool],
}

impl<'a> DrawBatches<'a> {
    pub(super) fn new(packed_blends: &'a [bool]) -> Self {
        Self {
            draws: Vec::new(),
            active: HashMap::new(),
            packed_blends,
        }
    }

    pub(super) fn push(
        &mut self,
        source: usize,
        primitive: Cow<'a, Primitive>,
        rules: &MergeRules<'_>,
        context: &PassContext<'_>,
        mut compatible_source: impl FnMut(usize) -> Result<bool, PostProcessError>,
    ) -> Result<Option<usize>, PostProcessError> {
        context.check_cancelled()?;
        if rules.ordered_draw(&primitive) {
            self.active.clear();
            if ordered_decals::can_append(&primitive, self.packed_blends)
                && is_triangle_draw(&primitive)
                && let Some(previous) = self.draws.last_mut()
                && matching_draws(&previous.primitive, &primitive)
                && rules.fits(&previous.primitive, &primitive)
                && compatible_source(previous.source)?
            {
                append_draw(previous.primitive.to_mut(), &primitive, context)?;
                return Ok(Some(previous.source));
            }
        } else if is_triangle_draw(&primitive) {
            self.active.try_reserve(1)?;
            let active = self.active.entry(primitive.material).or_default();
            for (candidate, &index) in active.iter().enumerate() {
                checkpoint(Some(context), candidate)?;
                let batch = &mut self.draws[index];
                if matching_draws(&batch.primitive, &primitive)
                    && rules.fits(&batch.primitive, &primitive)
                    && compatible_source(batch.source)?
                {
                    append_draw(batch.primitive.to_mut(), &primitive, context)?;
                    if !has_room(&batch.primitive, rules) {
                        active.remove(candidate);
                    }
                    return Ok(Some(batch.source));
                }
            }
            if has_room(&primitive, rules) {
                active.try_reserve(1)?;
                active.push(self.draws.len());
            }
        }
        self.draws.try_reserve(1)?;
        self.draws.push(Draw { source, primitive });
        Ok(None)
    }
}

fn has_room(draw: &Primitive, rules: &MergeRules<'_>) -> bool {
    let vertices = draw.positions.len();
    vertices < rules.max_vertices && u32::try_from(vertices).is_ok()
}

pub(super) fn is_triangle_draw(draw: &Primitive) -> bool {
    draw.topology == TopologyKind::Triangles && draw.corner_count() != 0
}
