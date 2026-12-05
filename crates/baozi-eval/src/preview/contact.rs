use crate::audit::{ContactAnalysis, ContactClassification, ContactTriangleRef};

use super::raster::mix;

#[derive(Clone, Copy)]
pub(super) enum ContactPaint {
    Neutral,
    Contact,
    NearGap,
    Unknown,
    Crossing,
    Contained,
}

impl ContactPaint {
    pub(super) fn admitted(
        analysis: &ContactAnalysis,
        triangle: ContactTriangleRef,
    ) -> Option<Self> {
        use ContactClassification::*;
        let mark = analysis.triangle_mark(triangle);
        if mark.is_none() && analysis.extracted_body(triangle.body_index) {
            return None;
        }
        if mark == Some(Intersecting) {
            return Some(Self::Crossing);
        }
        Some(
            match mark
                .unwrap_or_default()
                .max(analysis.body_classification(triangle.body_index))
            {
                Intersecting => Self::Contained,
                Unknown => Self::Unknown,
                NearGap => Self::NearGap,
                Contact => Self::Contact,
                Disjoint => Self::Neutral,
            },
        )
    }

    pub(super) fn color(self, x: usize, y: usize, clay: [u8; 3]) -> [u8; 3] {
        match self {
            Self::Neutral => clay,
            Self::Contact => [30, 205, 170],
            Self::NearGap => [255, 177, 38],
            Self::Unknown => [238, 58, 220],
            Self::Crossing => [255, 44, 53],
            Self::Contained => mix(
                clay,
                [255, 44, 53],
                if (x + y) % 10 < 4 { 0.78 } else { 0.35 },
            ),
        }
    }
}
