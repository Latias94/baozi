use super::*;

#[test]
fn ledger_limits_reject_consumed_policy_above_attempted_policy() {
    assert_eq!(
        LedgerLimits::new(
            4,
            [(Dimension::Records, DimensionPolicy::counter(3, 4))].into_iter()
        ),
        Err(LedgerLimitsError::ConsumedLimitExceedsAttempted {
            dimension: Dimension::Records,
            consumed_limit: 4,
            attempted_limit: 3,
        })
    );
}
