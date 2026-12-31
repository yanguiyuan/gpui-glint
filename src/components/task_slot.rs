//! Ownership and stale-result protection for replaceable GPUI reads.
use gpui::Task;

/// A single in-flight operation. Start with [Self::begin], attach the spawned
/// task, then call [Self::finish] **before** applying its result (including errors).
/// Keep a separate slot per independent operation. A generation is local to its slot.
///
/// Cancelling drops the GPUI task. Blocking I/O already running on another thread
/// may still complete, so do not use replacement to serialize writes.
#[derive(Default)]
pub struct TaskSlot {
    generation: u64,
    loading: bool,
    task: Option<Task<()>>,
}

impl TaskSlot {
    /// Invalidate any previous operation, even if it had the same parameters.
    #[must_use]
    pub fn begin(&mut self) -> u64 {
        self.cancel();
        self.generation = self.generation.wrapping_add(1);
        self.loading = true;
        self.generation
    }

    /// Ignore late attachments without displacing a more recent task.
    pub fn attach(&mut self, generation: u64, task: Task<()>) {
        if self.is_current(generation) && self.task.is_none() {
            self.task = Some(task);
        }
    }

    pub fn is_loading(&self) -> bool {
        self.loading
    }

    pub fn is_current(&self, generation: u64) -> bool {
        self.loading && self.generation == generation
    }

    /// Accept a result at most once, leaving any newer operation untouched.
    #[must_use]
    pub fn finish(&mut self, generation: u64) -> bool {
        if !self.is_current(generation) {
            return false;
        }
        self.cancel();
        true
    }

    pub fn cancel(&mut self) {
        self.loading = false;
        self.task = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_completion_cannot_clear_new_load() {
        let mut slot = TaskSlot::default();
        let old = slot.begin();
        slot.attach(old, Task::ready(()));
        let new = slot.begin();
        slot.attach(old, Task::ready(()));
        assert!(slot.task.is_none());
        slot.attach(new, Task::ready(()));
        assert!(!slot.finish(old));
        assert!(slot.is_loading() && slot.task.is_some());
        assert!(slot.finish(new));
        assert!(!slot.is_loading() && slot.task.is_none());
        assert!(!slot.finish(new));
    }

    #[test]
    fn cancellation_invalidates_pending_attachments() {
        let mut slot = TaskSlot::default();
        let id = slot.begin();
        slot.cancel();
        slot.attach(id, Task::ready(()));
        assert!(!slot.finish(id));
        assert!(!slot.is_loading() && slot.task.is_none());
    }
}
