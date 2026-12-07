use baozi_core::ColorInterpretation;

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
    pub(super) fn bytes(budget: LabelBudget) -> Option<usize> {
        budget
            .bytes()?
            .checked_add(budget.occurrences.checked_mul(size_of::<[u8; 3]>())?)
    }

    pub(super) fn build(input: &SceneInput<'a>, budget: LabelBudget) -> Result<Self, PreviewError> {
        let labels = Labels::build(input.scene, input.pose, budget, input.cancellation)?;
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
    // Step through OKLCH hues by the golden angle and alternate lightness for neighboring IDs.
    let hue = std::f64::consts::TAU * (0.06 + rank as f64 * 0.618_033_988_749_895).fract();
    let lightness = [0.76, 0.67, 0.86][rank % 3] + ((rank / 3 % 11) as f64 - 5.0) * 0.006;
    let (sin, cos) = hue.sin_cos();
    let mut chroma = 0.18;
    let rgb = loop {
        let (a, b) = (chroma * cos, chroma * sin);
        let l = (lightness + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
        let m = (lightness - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
        let s = (lightness - 0.089_484_177_5 * a - 1.291_485_548 * b).powi(3);
        let rgb = [
            4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s,
            -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s,
            -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701 * s,
        ];
        if rgb.iter().all(|channel| (0.0..=1.0).contains(channel)) {
            break rgb;
        }
        chroma *= 0.85;
    };
    ColorInterpretation::linear_to_srgb_rgb(rgb.map(|channel| channel as f32))
        .map(|channel| (channel * 255.0).round() as u8)
}
