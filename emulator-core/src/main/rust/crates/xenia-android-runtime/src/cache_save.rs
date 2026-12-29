//! When the runtime asks the host to save the driver pipeline cache (ADR-0013 decision 4,
//! contract section 3). The host does the writing on its cache worker thread; this module only
//! decides when to ask.

use core::sync::atomic::{AtomicU64, Ordering};

const NS_PER_SECOND: u64 = 1_000_000_000;

/// `xe_rt_stop_title` waits at most this long for the save before stopping the title.
pub const STOP_TIMEOUT_MS: u32 = 1500;
/// Pause and periodic saves only queue the request.
pub const QUEUE_ONLY: u32 = 0;
/// First periodic save, measured from the title's first frame report.
pub const FIRST_SAVE_AFTER_NS: u64 = 90 * NS_PER_SECOND;
/// Later periodic saves.
pub const SAVE_INTERVAL_NS: u64 = 300 * NS_PER_SECOND;

/// Periodic save schedule driven by frame reports. Lock-free: it runs on the frame path.
pub struct PeriodicSchedule {
    /// Monotonic time of the next save; 0 until the first frame report after a reset.
    next_due_ns: AtomicU64,
}

impl PeriodicSchedule {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            next_due_ns: AtomicU64::new(0),
        }
    }

    /// Forgets the current title: the next frame report starts a new 90 s wait.
    pub fn reset(&self) {
        self.next_due_ns.store(0, Ordering::Relaxed);
    }

    /// Records a frame report at `now_ns`; true when this caller should queue a save. Concurrent
    /// callers never both get true for the same due time.
    pub fn on_frame(&self, now_ns: u64) -> bool {
        let due = self.next_due_ns.load(Ordering::Relaxed);
        if due == 0 {
            let first = now_ns.saturating_add(FIRST_SAVE_AFTER_NS).max(1);
            let _ =
                self.next_due_ns
                    .compare_exchange(0, first, Ordering::Relaxed, Ordering::Relaxed);
            return false;
        }
        if now_ns < due {
            return false;
        }
        let next = now_ns.saturating_add(SAVE_INTERVAL_NS);
        self.next_due_ns
            .compare_exchange(due, next, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
    }
}

impl Default for PeriodicSchedule {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: u64 = NS_PER_SECOND;

    #[test]
    fn nothing_is_saved_before_90_s_after_the_first_frame() {
        let sched = PeriodicSchedule::new();
        let t0 = 5 * S;
        assert!(!sched.on_frame(t0));
        assert!(!sched.on_frame(t0 + 89 * S));
        assert!(sched.on_frame(t0 + 90 * S));
        assert!(!sched.on_frame(t0 + 90 * S));
    }

    #[test]
    fn later_saves_come_every_300_s() {
        let sched = PeriodicSchedule::new();
        assert!(!sched.on_frame(0));
        assert!(sched.on_frame(90 * S));
        assert!(!sched.on_frame(389 * S));
        assert!(sched.on_frame(390 * S));
        assert!(!sched.on_frame(500 * S));
        // A long gap (paused title) yields one save, not a burst.
        assert!(sched.on_frame(5000 * S));
        assert!(!sched.on_frame(5001 * S));
        assert!(sched.on_frame(5300 * S));
    }

    #[test]
    fn a_reset_restarts_the_first_wait() {
        let sched = PeriodicSchedule::new();
        assert!(!sched.on_frame(0));
        assert!(sched.on_frame(90 * S));
        sched.reset();
        assert!(!sched.on_frame(100 * S));
        assert!(!sched.on_frame(189 * S));
        assert!(sched.on_frame(190 * S));
    }

    #[test]
    fn a_frame_at_time_zero_still_arms_the_schedule() {
        let sched = PeriodicSchedule::new();
        assert!(!sched.on_frame(0));
        assert!(!sched.on_frame(1));
        assert!(sched.on_frame(FIRST_SAVE_AFTER_NS));
    }

    #[test]
    fn concurrent_frame_reports_queue_one_save_per_due_time() {
        let sched = PeriodicSchedule::new();
        assert!(!sched.on_frame(0));
        let saves: usize = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..4)
                .map(|_| scope.spawn(|| usize::from(sched.on_frame(100 * S))))
                .collect();
            workers.into_iter().map(|w| w.join().expect("join")).sum()
        });
        assert_eq!(saves, 1);
    }
}
