use baozi_core::{CancellationToken, KinematicJointKind, Node};

use crate::checkpoint;
use crate::occurrence::{Label, LabelBudget, Labels};

use super::PreviewError;
use super::budget::reserve;
use super::scene::SceneInput;

pub(super) const LEGEND_ROWS: usize = 10;
pub(super) const LEGEND_SELECTION_BYTES: usize =
    size_of::<LegendOrder>() + size_of::<Legend<'static>>();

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
        let labels = Labels::build(input.visual_sources(), budget, |_| true)?;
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

    pub(super) fn len(&self) -> usize {
        self.labels.iter().len()
    }

    pub(super) fn legend(
        &self,
        order: LegendOrder,
        cancellation: Option<&CancellationToken>,
    ) -> Result<Legend<'_>, PreviewError> {
        let mut rows = [None; LEGEND_ROWS];
        if self.len() <= LEGEND_ROWS {
            for (row, (source, label)) in rows.iter_mut().zip(self.labels.iter()) {
                *row = Some((label, self.color(source)));
            }
        } else {
            for (index, (source, label)) in self.labels.iter().enumerate() {
                checkpoint(cancellation, index)?;
                if let Some(row) = order.0.iter().position(|part| part.source == source) {
                    rows[row] = Some((label, self.color(source)));
                }
            }
        }
        Ok(Legend {
            rows,
            total: self.len(),
        })
    }
}

type LegendEntry<'a> = (Label<'a>, [u8; 3]);

pub(super) struct Legend<'a> {
    rows: [Option<LegendEntry<'a>>; LEGEND_ROWS],
    pub(super) total: usize,
}

impl Legend<'_> {
    pub(super) fn entries(&self) -> impl Iterator<Item = LegendEntry<'_>> {
        self.rows.iter().flatten().copied()
    }
}

#[derive(Clone, Copy)]
struct RankedPart {
    source: usize,
    articulated: bool,
    area: f64,
    indexed: bool,
}

pub(super) struct LegendOrder([RankedPart; LEGEND_ROWS]);

impl Default for LegendOrder {
    fn default() -> Self {
        Self(
            [RankedPart {
                source: usize::MAX,
                articulated: false,
                area: -1.0,
                indexed: true,
            }; LEGEND_ROWS],
        )
    }
}

impl LegendOrder {
    pub(super) fn consider(
        &mut self,
        source: usize,
        owner: Option<&Node>,
        bounds: Option<([f64; 3], [f64; 3])>,
    ) {
        let articulated = owner
            .and_then(|node| node.joint.as_ref())
            .is_some_and(|joint| joint.kind != KinematicJointKind::Fixed);
        let indexed = owner
            .and_then(|node| node.name.as_deref())
            .and_then(|name| name.rsplit_once(['_', '-']))
            .is_some_and(|(_, suffix)| {
                !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit())
            });
        let area = bounds.map_or(0.0, |(min, max)| {
            let mut extent: [f64; 3] = std::array::from_fn(|i| max[i] - min[i]);
            extent.sort_unstable_by(f64::total_cmp);
            // The largest box face also ranks thin shells whose bounding volumes vanish.
            if extent[1] == 0.0 {
                0.0
            } else {
                extent[1] * extent[2]
            }
        });
        let position = self.0.partition_point(|part| {
            part.articulated
                .cmp(&articulated)
                .then_with(|| part.area.total_cmp(&area))
                .then_with(|| indexed.cmp(&part.indexed))
                .is_ge()
        });
        if position < LEGEND_ROWS {
            self.0.copy_within(position..LEGEND_ROWS - 1, position + 1);
            self.0[position] = RankedPart {
                source,
                articulated,
                area,
                indexed,
            };
        }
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
