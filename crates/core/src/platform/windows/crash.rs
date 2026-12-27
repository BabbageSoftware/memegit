//! Windows: one line in the crash log when the process meets an exception that nothing
//! handles (an access violation in `unsafe` code, an illegal instruction, …), which a panic
//! hook never sees. The filter runs in a crashed process: it allocates nothing, takes no
//! lock and formats into a buffer on the stack (`crash_line.rs`); it writes with `WriteFile`
//! to a handle opened at install time and returns `EXCEPTION_CONTINUE_SEARCH`, so Windows
//! Error Reporting still runs and the process still ends as it would have.

use std::ffi::c_void;
use std::os::windows::io::{FromRawHandle, IntoRawHandle};
use std::sync::atomic::{AtomicPtr, Ordering};

use windows_sys::Win32::Foundation::{HANDLE, SYSTEMTIME};
use windows_sys::Win32::Storage::FileSystem::{FlushFileBuffers, WriteFile};
use windows_sys::Win32::System::Diagnostics::Debug::{
    EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS, SetUnhandledExceptionFilter,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::GetSystemTime;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;

use super::crash_line::{Clock, LINE_BYTES, NativeCrash, crash_line};

/// The crash log's handle, opened for appending at install; null until then. Never closed:
/// the process keeps it to its end. An atomic, so the filter reads it without a lock.
static LOG: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

/// [`super::super::record_native_crashes`]: keeps `log`'s handle and sets [`on_crash`] as
/// the process's unhandled-exception filter. A second call keeps the first file and closes
/// the one it is given.
pub(in crate::platform) fn record_native_crashes(log: std::fs::File) {
    let handle: HANDLE = log.into_raw_handle();
    if LOG
        .compare_exchange(
            std::ptr::null_mut(),
            handle,
            Ordering::AcqRel,
            Ordering::Acquire,
        )
        .is_err()
    {
        // SAFETY: the handle was just taken out of a `File` and nothing else owns it.
        drop(unsafe { std::fs::File::from_raw_handle(handle) });
        return;
    }
    // SAFETY: `on_crash` has the filter's signature and lives as long as the program; the
    // filter it replaces is not called (none is set before `run` installs this one).
    unsafe { SetUnhandledExceptionFilter(Some(on_crash)) };
}

/// [`super::super::module_base`]: the executable's base address, from
/// `GetModuleHandleW(NULL)`; `None` if the call answers null.
pub(in crate::platform) fn module_base() -> Option<usize> {
    // SAFETY: a null name asks for the executable's own module; no reference is taken.
    let base = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
    (base != 0).then_some(base)
}

/// The unhandled-exception filter: appends one line naming the exception's code and
/// address, the executable's base address, the thread and the time to the crash log, then
/// lets the search go on (`EXCEPTION_CONTINUE_SEARCH`). Only system calls that are safe in
/// a crashed process; every failure is ignored.
unsafe extern "system" fn on_crash(info: *const EXCEPTION_POINTERS) -> i32 {
    let log: HANDLE = LOG.load(Ordering::Acquire);
    if log.is_null() {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    let mut code: u32 = 0;
    let mut address: usize = 0;
    if !info.is_null() {
        // SAFETY: Windows passes the exception's pointers, valid for the filter's run;
        // each is checked for null before it is read.
        let record = unsafe { (*info).ExceptionRecord };
        if !record.is_null() {
            // SAFETY: as above; `record` is not null.
            let (raw_code, raw_address) =
                unsafe { ((*record).ExceptionCode, (*record).ExceptionAddress) };
            // An NTSTATUS is read as its bits, as Windows prints it (0xC0000005).
            code = raw_code as u32;
            address = raw_address as usize;
        }
    }
    // SAFETY: a null name asks for the executable's own module; no reference is taken.
    let base = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
    // SAFETY: no arguments.
    let thread = unsafe { GetCurrentThreadId() };
    let mut now = SYSTEMTIME::default();
    // SAFETY: `now` is a `SYSTEMTIME` the call fills.
    unsafe { GetSystemTime(&mut now) };
    let time = Clock {
        year: now.wYear,
        month: now.wMonth,
        day: now.wDay,
        hour: now.wHour,
        minute: now.wMinute,
        second: now.wSecond,
        millisecond: now.wMilliseconds,
    };
    let crash = NativeCrash {
        code,
        address,
        base,
        thread,
    };
    let mut line = [0u8; LINE_BYTES];
    let len = crash_line(&mut line, Some(time), crash);
    let mut written: u32 = 0;
    // SAFETY: `log` is the handle opened at install and never closed; `line` holds `len`
    // bytes (at most `LINE_BYTES`); no overlapped structure: the handle was opened for
    // appending without `FILE_FLAG_OVERLAPPED`, so the write goes at the file's end.
    unsafe {
        WriteFile(
            log,
            line.as_ptr(),
            len as u32,
            &mut written,
            std::ptr::null_mut(),
        );
        FlushFileBuffers(log);
    }
    EXCEPTION_CONTINUE_SEARCH
}
