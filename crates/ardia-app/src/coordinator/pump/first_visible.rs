use super::AppCoordinator;

impl AppCoordinator {
    pub(crate) fn once_a_window_is_visible(
        &self,
        job: impl FnOnce(&AppCoordinator) + Send + 'static,
    ) {
        let mut waiting = self.until_window_visible.lock();
        if let Some(waiting) = waiting.as_mut() {
            waiting.push(crate::counted::Counted::new(Box::new(job)));
            return;
        }
        drop(waiting);
        job(self);
    }
}
