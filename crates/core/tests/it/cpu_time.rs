//! The CPU time the calling thread has used, for the time budgets of reads that run on the
//! calling thread: in this one test program a thousand other tests run beside them, so the
//! wall clock also counts the time the thread waits for a core. A budget timed this way
//! measures only work done on the calling thread: a read moved to another thread or a
//! child process would no longer be measured, so each user says its read stays on it.

use std::time::Duration;

/// CPU time the calling thread has used (`CLOCK_THREAD_CPUTIME_ID`).
pub(crate) fn thread_cpu_time() -> Duration {
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: a valid pointer to a `timespec` of this function's own.
    let ok = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut now) };
    assert_eq!(ok, 0, "clock_gettime");
    Duration::new(now.tv_sec as u64, now.tv_nsec as u32)
}
