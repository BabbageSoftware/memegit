//! The CPU time the calling thread has used, for the time budgets of reads that run on the
//! calling thread: in this one test program a thousand other tests run beside them, so the
//! wall clock also counts the time the thread waits for a core. A budget timed this way
//! measures only work done on the calling thread: a read moved to another thread or a
//! child process would no longer be measured, so each user says its read stays on it.

use std::time::Duration;

/// CPU time the calling thread has used (`CLOCK_THREAD_CPUTIME_ID`).
#[cfg(unix)]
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

/// CPU time the calling thread has used (`GetThreadTimes`: kernel plus user time, counted
/// in steps of the scheduler's tick).
#[cfg(windows)]
pub(crate) fn thread_cpu_time() -> Duration {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};
    let zero = || FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut created, mut exited, mut kernel, mut user) = (zero(), zero(), zero(), zero());
    // SAFETY: the calling thread's pseudo handle and valid pointers to `FILETIME`s of this
    // function's own.
    let ok = unsafe {
        GetThreadTimes(
            GetCurrentThread(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    };
    assert_ne!(ok, 0, "GetThreadTimes");
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    // In units of 100 ns.
    Duration::from_nanos((ticks(kernel) + ticks(user)) * 100)
}
