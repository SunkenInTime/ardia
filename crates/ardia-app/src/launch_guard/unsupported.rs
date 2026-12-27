use ardia_state::DataDir;
use ardia_state::launch_rescue::GuardNote;

pub(super) const RECORDS_FAILED_STARTS: bool = false;

pub(crate) fn note(_: &DataDir) -> Option<GuardNote> {
    None
}

#[cfg(test)]
mod tests {
    use crate::launch_guard::report_start_failure;
    use crate::launch_guard::start_failure_tests::left_and_sent_after_a_start;

    #[test]
    fn a_record_copied_from_a_windows_pc_is_left_alone() {
        assert_eq!(left_and_sent_after_a_start(report_start_failure), (true, 0));
    }
}
