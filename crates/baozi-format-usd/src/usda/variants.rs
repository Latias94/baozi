use baozi_import::{ImportError, ImportLimits};

use crate::layer::{Layer, MAX_VARIANT_DEPTH, Prim, Variant, VariantSet, push};

use super::{Parser, paths::PrimPath};

impl<'a> Parser<'a, '_, '_> {
    pub(super) fn variant_set(
        &mut self,
        depth: usize,
        owner: &PrimPath<'_, 'a>,
    ) -> Result<VariantSet<'a>, ImportError> {
        let name = self.string()?;
        self.expect(b'=')?;
        self.expect(b'{')?;
        let mut variants = Vec::new();
        let variant_depth = std::iter::successors(Some(owner), |path| path.outer).count();
        while !self.eat(b'}')? {
            ImportLimits::check_count("USDA variant nesting", variant_depth, MAX_VARIANT_DEPTH)?;
            self.count_prim(depth)?;
            let selection = self.string()?;
            let fields = self.metadata()?;
            self.expect(b'{')?;
            let mut layer = Layer::default();
            push(&mut layer.prims, Prim::variant_root(fields), self.budget)?;
            self.prim_body(&mut layer, 0, depth, Some(owner))?;
            push(&mut variants, Variant { selection, layer }, self.budget)?;
        }
        Ok(VariantSet { name, variants })
    }
}
