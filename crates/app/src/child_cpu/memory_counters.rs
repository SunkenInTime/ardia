pub(crate) fn bytes_from_memory_counters(
    returned_cb: usize,
    ex2_size: usize,
    private_working_set: u64,
    private_usage: u64,
) -> u64 {
    if returned_cb >= ex2_size {
        private_working_set
    } else {
        private_usage
    }
}
