use super::*;

struct Owner;
impl OperationOwner for Owner {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Progress;
impl ProgressPhase for Progress {
    fn order(self) -> u32 {
        0
    }
    fn stable_id(self) -> &'static str {
        "final"
    }
}
impl ProgressUnit for Progress {
    fn stable_id(self) -> &'static str {
        "work"
    }
}

#[test]
fn terminal_capture_rejects_progress_credit_that_disagrees_with_its_actual_buffer() {
    for overcounted in [false, true] {
        let limits = LedgerLimits::new(
            0,
            [(0_u8, crate::DimensionPolicy::counter(1, 1))].into_iter(),
        )
        .unwrap();
        let mut coordinator = OperationCoordinator::<Owner, Progress, Progress, u8>::try_new(
            OperationControl::default().with_progress_observer(|_| ProgressDecision::Continue),
            limits,
        )
        .unwrap();
        {
            let (mut poll, mut progress, mut ledger) =
                coordinator.view().into_exclusive_progress_and_ledger();
            progress
                .report_progress(
                    &mut poll,
                    &mut ledger.storage_view(),
                    Progress,
                    Progress,
                    1,
                    None,
                )
                .unwrap();
        }
        let actual = crate::ledger::capacity_bytes(&coordinator.progress).unwrap();
        assert_eq!(coordinator.progress_evidence_bytes, actual);
        let expected_administration = coordinator.known_administrative_bytes().unwrap();
        coordinator.progress_evidence_bytes = if overcounted { actual + 1 } else { actual - 1 };
        let (_, cause) = coordinator.take_terminal_resource_usage(0, 0).unwrap();
        assert_eq!(cause, Some(LedgerCause::StateShapeMismatch));
        assert_eq!(
            coordinator.ledger.known_administrative_bytes(actual),
            Some(expected_administration)
        );
    }
}
