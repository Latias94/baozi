use super::*;

#[test]
fn numerical_backing_obeys_the_independent_evidence_hard_limit() {
    assert!(matches!(
        LedgerLimits::with_evidence_byte_limit(
            20,
            0,
            [(
                Dimension::AssetBytes,
                DimensionPolicy::reservable_bytes(20, 20, 20),
            )]
            .into_iter()
        ),
        Err(LedgerLimitsError::Evidence {
            cause: LedgerEvidenceError::LimitExceeded {
                purpose: LedgerEvidencePurpose::Dimensions,
                ..
            },
        })
    ));
}
