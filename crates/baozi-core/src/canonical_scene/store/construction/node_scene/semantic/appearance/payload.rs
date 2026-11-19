//! Small borrowed iterators project inline domain values in snapshot order.
//! Absent optional factor groups emit canonical positive zero; authored component bits remain exact.

use std::fmt;
use std::iter::FusedIterator;
use std::ops::Range;

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum MaterialFactorBits {
    F32(u32),
    F64(u64),
}

#[derive(Clone)]
#[must_use = "the factor iterator must be consumed or deliberately discarded"]
pub(in crate::canonical_scene::store) struct NodeSceneAppearanceMaterialFactors<'scene> {
    factors: &'scene MaterialFactors,
    remaining: Range<usize>,
}

impl<'scene> NodeSceneAppearanceMaterialFactors<'scene> {
    pub(super) fn new(factors: &'scene MaterialFactors) -> Self {
        Self {
            factors,
            remaining: 0..MATERIAL_FACTOR_SCALARS,
        }
    }

    pub(in crate::canonical_scene::store) fn finish(self) -> NodeSceneSemanticResult<()> {
        exhausted(self.remaining)
    }
}

impl Iterator for NodeSceneAppearanceMaterialFactors<'_> {
    type Item = MaterialFactorBits;

    fn next(&mut self) -> Option<Self::Item> {
        self.remaining
            .next()
            .map(|index| factor_bits(self.factors, index))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.remaining.size_hint()
    }
}

impl DoubleEndedIterator for NodeSceneAppearanceMaterialFactors<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.remaining
            .next_back()
            .map(|index| factor_bits(self.factors, index))
    }
}

impl ExactSizeIterator for NodeSceneAppearanceMaterialFactors<'_> {}
impl FusedIterator for NodeSceneAppearanceMaterialFactors<'_> {}

impl fmt::Debug for NodeSceneAppearanceMaterialFactors<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_list().entries(self.clone()).finish()
    }
}

fn factor_bits(factors: &MaterialFactors, index: usize) -> MaterialFactorBits {
    let scalar = match index {
        0 => factors.emission().factor().x,
        1 => factors.emission().factor().y,
        2 => factors.emission().factor().z,
        3..=5 => factors
            .pbr_metallic_roughness()
            .map_or(0.0, |value| value.base_color().0[index - 3]),
        6 => {
            let alpha = factors
                .pbr_metallic_roughness()
                .map_or(0.0, |value| value.base_color().1);
            return MaterialFactorBits::F64(alpha.to_bits());
        }
        7 => factors
            .pbr_metallic_roughness()
            .map_or(0.0, |value| value.metallic()),
        8 => factors
            .pbr_metallic_roughness()
            .map_or(0.0, |value| value.roughness()),
        9..=16 => factors
            .pbr_specular_glossiness()
            .map_or(0.0, |value| match index {
                9 => value.diffuse().r,
                10 => value.diffuse().g,
                11 => value.diffuse().b,
                12 => value.diffuse().a,
                13 => value.specular().x,
                14 => value.specular().y,
                15 => value.specular().z,
                _ => value.glossiness(),
            }),
        17..=30 => factors.legacy().map_or(0.0, |value| match index {
            17 => value.ambient().x,
            18 => value.ambient().y,
            19 => value.ambient().z,
            20 => value.diffuse().x,
            21 => value.diffuse().y,
            22 => value.diffuse().z,
            23 => value.specular().x,
            24 => value.specular().y,
            25 => value.specular().z,
            26 => value.emissive().x,
            27 => value.emissive().y,
            28 => value.emissive().z,
            29 => value.shininess(),
            _ => value.opacity(),
        }),
        31 => factors.clearcoat().map_or(0.0, |value| value.factor()),
        32 => factors.clearcoat().map_or(0.0, |value| value.roughness()),
        33 => factors.transmission().map_or(0.0, |value| value.factor()),
        34 => factors.thickness().map_or(0.0, |value| value.thickness()),
        35 => factors.sheen().map_or(0.0, |value| value.color().x),
        36 => factors.sheen().map_or(0.0, |value| value.color().y),
        37 => factors.sheen().map_or(0.0, |value| value.color().z),
        38 => factors.sheen().map_or(0.0, |value| value.roughness()),
        39 => factors.emission().strength().unwrap_or(0.0),
        _ => unreachable!("the private factor iterator selects only the declared transcript width"),
    };
    MaterialFactorBits::F32(scalar.to_bits())
}

#[derive(Clone)]
#[must_use = "the binding scalar iterator must be consumed or deliberately discarded"]
pub(in crate::canonical_scene::store) struct NodeSceneAppearanceBindingScalars<'scene> {
    binding: &'scene StoredBinding,
    remaining: Range<usize>,
}

impl<'scene> NodeSceneAppearanceBindingScalars<'scene> {
    pub(super) fn new(binding: &'scene StoredBinding) -> Self {
        Self {
            binding,
            remaining: 0..BINDING_SEMANTIC_SCALARS,
        }
    }

    pub(in crate::canonical_scene::store) fn finish(self) -> NodeSceneSemanticResult<()> {
        exhausted(self.remaining)
    }
}

impl Iterator for NodeSceneAppearanceBindingScalars<'_> {
    type Item = f32;

    fn next(&mut self) -> Option<Self::Item> {
        self.remaining
            .next()
            .map(|index| binding_scalar(self.binding, index))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.remaining.size_hint()
    }
}

impl DoubleEndedIterator for NodeSceneAppearanceBindingScalars<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.remaining
            .next_back()
            .map(|index| binding_scalar(self.binding, index))
    }
}

impl ExactSizeIterator for NodeSceneAppearanceBindingScalars<'_> {}
impl FusedIterator for NodeSceneAppearanceBindingScalars<'_> {}

impl fmt::Debug for NodeSceneAppearanceBindingScalars<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_list().entries(self.clone()).finish()
    }
}

fn binding_scalar(binding: &StoredBinding, index: usize) -> f32 {
    match index {
        0 => binding.transform.offset().x,
        1 => binding.transform.offset().y,
        2 => binding.transform.rotation_radians(),
        3 => binding.transform.scale().x,
        4 => binding.transform.scale().y,
        5 => binding.strength.get(),
        _ => {
            unreachable!("the private binding iterator selects only the declared transcript width")
        }
    }
}

fn exhausted(remaining: Range<usize>) -> NodeSceneSemanticResult<()> {
    if !remaining.is_empty() {
        return Err(invariant(
            "appearance scalar iterator ended before its declared transcript width",
        ));
    }
    Ok(())
}
