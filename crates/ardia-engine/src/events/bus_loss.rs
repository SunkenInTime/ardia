impl super::EventBus {
    pub(crate) fn record_loss(&self, count: u64, resync: bool) {
        if count == 0 {
            return;
        }
        let queues = {
            let registry = self.inner.registry.read();
            if registry.closed {
                return;
            }
            registry.queues.clone()
        };
        for queue in queues {
            let stamp = queue.stamp_now();
            let mut state = queue.state.lock();
            if state.finished {
                continue;
            }
            let was_empty = state.is_empty();
            state.loss.record(count, resync);
            state.dropped_stamp = stamp;
            drop(state);
            if was_empty {
                queue.wake();
            }
        }
    }
}
