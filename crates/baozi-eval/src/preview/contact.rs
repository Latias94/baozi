use crate::audit::{ContactAnalysis, ContactClassification, ContactTriangleRef};
use crate::occurrence::MeshPlacements;

use super::raster::mix;

pub(super) fn body_index(
    analysis: &ContactAnalysis,
    source: MeshPlacements<'_>,
    placement: usize,
) -> usize {
    let key = (source.instance.map(|(id, _)| id), source.mesh, placement);
    let bodies = &analysis.report.bodies;
    // Visual and contact occurrences can select different instances. An unmatched
    // visual has no triangle evidence and still reflects incomplete extraction.
    bodies
        .binary_search_by_key(&key, |body| {
            (body.instance, body.mesh, body.placement_index)
        })
        .unwrap_or(bodies.len())
}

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
