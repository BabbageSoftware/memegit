//! Windows: one line in the crash log when the process meets an exception that nothing
//! handles (an access violation in `unsafe` code, an illegal instruction, …), which a panic
//! hook never sees. The filter runs in a crashed process: it allocates nothing, takes no
//! lock and formats into a buffer on the stack (`crash_line.rs`); it writes with `WriteFile`
//! to a handle opened at install time and returns `EXCEPTION_CONTINUE_SEARCH`, so Windows
//! Error Reporting still runs and the process still ends as it would have.
//!
//! The line also says whether the thread is the main one, gives its stack's bounds and the
//! stack pointer at the fault, and up to 16 return-address candidates: words read from the
//! stack, between the stack pointer and the stack's top (at most 64 KiB), that point into
//! the executable, written as offsets from its base. No other stack content is written: it
//! may hold secrets.
//!
//! Its stack use is bounded: one frame of about 1.5 KiB (the 640-byte line, the record with
//! its 16 offsets, a few words), plus what the system calls below take. After a stack overflow (`0xC00000FD`) the
//! thread has only what the system keeps back for its handlers, so install asks for
//! [`STACK_GUARANTEE`] on the installing thread, the main thread, where 0.2.2 overflowed.

use std::ffi::c_void;
use std::os::windows::io::{FromRawHandle, IntoRawHandle};
use std::sync::atomic::{AtomicPtr, AtomicU32, AtomicUsize, Ordering};

use windows_sys::Win32::Foundation::{HANDLE, SYSTEMTIME};
use windows_sys::Win32::Storage::FileSystem::{FlushFileBuffers, WriteFile};
use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS, SetUnhandledExceptionFilter,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::GetSystemTime;
use windows_sys::Win32::System::Threading::{
    GetCurrentThreadId, GetCurrentThreadStackLimits, SetThreadStackGuarantee,
};

use super::crash_line::{
    Clock, LINE_BYTES, NativeCrash, crash_line, image_size, return_candidates,
};

/// The crash log's handle, opened for appending at install; null until then. Never closed:
/// the process keeps it to its end. An atomic, so the filter reads it without a lock.
static LOG: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

/// The id of the thread that installed the filter (the main thread); 0 until then, which no
/// thread has.
static MAIN_THREAD: AtomicU32 = AtomicU32::new(0);

/// The size of the executable's image once loaded, read from its header at install; 0 when
/// not known (then the stack is not read).
static IMAGE_SIZE: AtomicUsize = AtomicUsize::new(0);

/// The stack the system keeps back on the installing thread for exception handling after a
/// stack overflow: 20 KiB, what Rust's own runtime asks for its overflow message, which runs
/// before this filter. Raised to it, never lowered.
const STACK_GUARANTEE: u32 = 0x5000;

/// How many bytes of the executable's header are read for its size: its first page, which is
/// always mapped.
const HEADER_BYTES: usize = 4096;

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
    // SAFETY: no arguments.
    MAIN_THREAD.store(unsafe { GetCurrentThreadId() }, Ordering::Release);
    if let Some(base) = module_base() {
        // SAFETY: `base` is the executable's module, whose first page (its headers) stays
        // mapped, read-only, for the life of the process.
        let header = unsafe { std::slice::from_raw_parts(base as *const u8, HEADER_BYTES) };
        IMAGE_SIZE.store(image_size(header).unwrap_or(0), Ordering::Release);
    }
    // Asked with 0 first: the call then only reports the current guarantee, which may
    // already be larger.
    let mut current: u32 = 0;
    // SAFETY: `current` is a `u32` the call reads and writes.
    if unsafe { SetThreadStackGuarantee(&mut current) } != 0 && current < STACK_GUARANTEE {
        let mut wanted = STACK_GUARANTEE;
        // SAFETY: as above. A failure leaves the system's default, which is ignored.
        unsafe { SetThreadStackGuarantee(&mut wanted) };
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
/// address, the executable's base address, the thread, the stack and the time to the crash
/// log, then lets the search go on (`EXCEPTION_CONTINUE_SEARCH`). Only system calls that are
/// safe in a crashed process; every failure is ignored.
unsafe extern "system" fn on_crash(info: *const EXCEPTION_POINTERS) -> i32 {
    let log: HANDLE = LOG.load(Ordering::Acquire);
    if log.is_null() {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    let mut code: u32 = 0;
    let mut address: usize = 0;
    let mut sp: Option<usize> = None;
    if !info.is_null() {
        // SAFETY: Windows passes the exception's pointers, valid for the filter's run; the
        // context is checked for null before it is read.
        let context = unsafe { (*info).ContextRecord };
        if !context.is_null() {
            // SAFETY: as above; `context` is not null, and Windows aligns it.
            sp = stack_pointer(unsafe { &*context });
        }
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
    let main = match MAIN_THREAD.load(Ordering::Acquire) {
        0 => None,
        id => Some(id == thread),
    };
    let (mut low, mut high) = (0usize, 0usize);
    // SAFETY: two `usize`s the call fills; it returns nothing and cannot fail. The filter
    // runs on the thread that met the exception, so these are that thread's bounds.
    unsafe { GetCurrentThreadStackLimits(&mut low, &mut high) };
    let stack = (low < high).then_some((low, high));
    let image = IMAGE_SIZE.load(Ordering::Acquire);
    let returns = match (sp, stack) {
        (Some(sp), Some(stack)) => return_candidates(sp, stack, (base, image), |at| {
            // SAFETY: `return_candidates` asks only for aligned words between the stack
            // pointer at the fault and the top of this thread's stack: committed stack, of
            // the frames this filter runs below.
            unsafe { std::ptr::read_volatile(at as *const usize) }
        }),
        _ => None,
    };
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
        main,
        stack,
        sp,
        returns,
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

/// The stack pointer in `context`, the exception's context as Windows passed it: `Rsp` on
/// x64.
#[cfg(target_arch = "x86_64")]
fn stack_pointer(context: &CONTEXT) -> Option<usize> {
    Some(context.Rsp as usize)
}

/// The stack pointer in `context`, the exception's context as Windows passed it: `Sp` on
/// Arm64.
#[cfg(target_arch = "aarch64")]
fn stack_pointer(context: &CONTEXT) -> Option<usize> {
    Some(context.Sp as usize)
}

/// The stack pointer in `context`: not read on other targets.
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
fn stack_pointer(_context: &CONTEXT) -> Option<usize> {
    None
}
