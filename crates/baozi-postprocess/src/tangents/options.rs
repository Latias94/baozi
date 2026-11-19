use baozi_core::AttributeDomain;

/// Treatment of authored tangent streams on the selected primitive.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ExistingTangents {
    /// Preserve the caller's Scene if any Tangent stream already exists.
    #[default]
    Preserve,
    /// Generate when absent or replace one authored Tangent stream. Multiple streams reject.
    Replace,
}

/// Normal dependency selection for each primitive in a tangent operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TangentNormalSelection {
    /// Select the authored Normal in this domain on every primitive.
    Domain(AttributeDomain),
    /// Select the sole supported Normal stream separately on each primitive.
    /// Multiple eligible streams reject with a typed ambiguity.
    UniquePerPrimitive,
}

/// Field selection for the Triangle UV Derivative v1 algorithm.
///
/// The selected Normal and Texcoord domains are independent. Normals may use Vertex, Corner or
/// Face; Texcoords may use Vertex or Corner. Reads preserve their source indexing; this operation
/// requires an explicit selection policy and UV set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TangentOptions {
    pub normal_selection: TangentNormalSelection,
    pub uv_set: u32,
    pub uv_domain: AttributeDomain,
    pub existing: ExistingTangents,
}

impl TangentOptions {
    pub const fn new(
        normal_domain: AttributeDomain,
        uv_set: u32,
        uv_domain: AttributeDomain,
    ) -> Self {
        Self {
            normal_selection: TangentNormalSelection::Domain(normal_domain),
            uv_set,
            uv_domain,
            existing: ExistingTangents::Preserve,
        }
    }

    pub const fn unique_normal(uv_set: u32, uv_domain: AttributeDomain) -> Self {
        Self {
            normal_selection: TangentNormalSelection::UniquePerPrimitive,
            uv_set,
            uv_domain,
            existing: ExistingTangents::Preserve,
        }
    }
}
