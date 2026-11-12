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

/// Explicit field selection for the Triangle UV Derivative v1 algorithm.
///
/// The selected Normal and Texcoord domains are independent. Normals may use Vertex, Corner or
/// Face; Texcoords may use Vertex or Corner. Reads preserve their source indexing; this operation
/// never guesses a preferred domain or UV set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TangentOptions {
    pub normal_domain: AttributeDomain,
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
            normal_domain,
            uv_set,
            uv_domain,
            existing: ExistingTangents::Preserve,
        }
    }
}
