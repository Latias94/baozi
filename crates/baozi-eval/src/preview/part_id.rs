use crate::checkpoint;
use crate::occurrence::{Label, LabelBudget, Labels};

use super::PreviewError;
use super::budget::reserve;
use super::scene::SceneInput;

pub(super) struct PartIds<'a> {
    labels: Labels<'a>,
    colors: Vec<[u8; 3]>,
}

impl<'a> PartIds<'a> {
    pub(super) const MAX_COLORS: usize = 1 << 24;

    pub(super) fn bytes(budget: LabelBudget) -> Option<usize> {
        budget
            .bytes()?
            .checked_add(budget.occurrences.checked_mul(size_of::<[u8; 3]>())?)
    }

    pub(super) fn build(input: &SceneInput<'a>, budget: LabelBudget) -> Result<Self, PreviewError> {
        let labels = Labels::build(input.scene, input.pose, budget, input.cancellation, |_| {
            true
        })?;
        let mut colors = Vec::new();
        reserve(&mut colors, budget.occurrences)?;
        colors.resize(budget.occurrences, [0; 3]);
        for (rank, (source, _)) in labels.iter().enumerate() {
            checkpoint(input.cancellation, rank)?;
            colors[source] = palette_color(rank);
        }
        Ok(Self { labels, colors })
    }

    pub(super) fn color(&self, source: usize) -> [u8; 3] {
        self.colors[source]
    }

    pub(super) fn legend(&self) -> impl ExactSizeIterator<Item = (Label<'_>, [u8; 3])> {
        self.labels
            .iter()
            .map(|(source, label)| (label, self.color(source)))
    }
}

fn palette_color(rank: usize) -> [u8; 3] {
    // An odd stride permutes RGB8 without repeats. The golden-ratio step spreads consecutive ranks.
    let rgb = (rank as u32)
        .wrapping_mul(0x9e_37_79)
        .wrapping_add(0xef_90_70);
    let [_, r, g, b] = rgb.to_be_bytes();
    [r, g, b]
}
