//! Counts the saves whose result is not out yet; the daemon exits only
//! after them (ADR 0032).

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

#[derive(Default)]
pub struct PendingSaves {
    count: Mutex<usize>,
    changed: Condvar,
}

/// One save in [`PendingSaves`], until it is dropped.
pub struct PendingSave(Arc<PendingSaves>);

impl PendingSaves {
    #[must_use]
    pub fn add(self: &Arc<Self>) -> PendingSave {
        *self.lock() += 1;
        PendingSave(Arc::clone(self))
    }

    /// Waits until there are none, at most `limit`; `false` if some are left.
    #[must_use]
    pub fn wait(&self, limit: Duration) -> bool {
        let (count, _) = self
            .changed
            .wait_timeout_while(self.lock(), limit, |count| *count > 0)
            .unwrap_or_else(PoisonError::into_inner);
        *count == 0
    }

    fn lock(&self) -> MutexGuard<'_, usize> {
        self.count.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for PendingSave {
    fn drop(&mut self) {
        *self.0.lock() -= 1;
        self.0.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_for_all_and_gives_up_at_the_limit() {
        let saves = Arc::new(PendingSaves::default());
        assert!(saves.wait(Duration::ZERO), "nothing to wait for");
        let (first, second) = (saves.add(), saves.add());
        assert!(!saves.wait(Duration::from_millis(50)));
        drop(first);
        assert!(!saves.wait(Duration::from_millis(50)));
        let last = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            drop(second);
        });
        assert!(saves.wait(Duration::from_secs(15)));
        last.join().unwrap();
    }
}
