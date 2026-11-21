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
fn previously_rejected_control_is_observed_at_the_new_invocation_checkpoint() {
    let mut control = OperationControl::default().with_deadline(std::time::Instant::now());
    assert_eq!(control.checkpoint(), Err(ControlCause::DeadlineExceeded));
    let limits = LedgerLimits::new(0, &[(0_u8, crate::DimensionPolicy::counter(1, 1))]).unwrap();
    let mut coordinator =
        OperationCoordinator::<Owner, Progress, Progress, _>::try_new(control, limits).unwrap();
    assert_eq!(coordinator.recorded_control_cause(), None);
    assert_eq!(coordinator.poll(), Err(ControlCause::DeadlineExceeded));
    assert_eq!(
        coordinator.recorded_control_cause(),
        Some(ControlCause::DeadlineExceeded)
    );
}
