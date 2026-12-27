//! The line a native crash writes to the crash log on Windows (`crash.rs`), built in a buffer
//! on the stack: a crashed process may hold the allocator's lock, so nothing here allocates,
//! takes a lock or uses Rust's formatting machinery, and nothing here can panic (every write
//! past the buffer's end is dropped). Nothing here calls the system, so the same code is
//! compiled into the tests on every system (`platform/mod.rs` includes this file under
//! `cfg(all(test, not(windows)))`).
//!
//! Off Windows only the tests reach these functions.
#![cfg_attr(not(windows), allow(dead_code))]

/// Room for one line: the longest line [`crash_line`] writes is about 130 bytes.
pub(in crate::platform) const LINE_BYTES: usize = 192;

/// A UTC time as the system gives it (`SYSTEMTIME`'s fields, in their order of size).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::platform) struct Clock {
    /// The year, as 2026.
    pub year: u16,
    /// The month, 1 to 12.
    pub month: u16,
    /// The day of the month, 1 to 31.
    pub day: u16,
    /// The hour, 0 to 23.
    pub hour: u16,
    /// The minute, 0 to 59.
    pub minute: u16,
    /// The second, 0 to 59.
    pub second: u16,
    /// The millisecond, 0 to 999.
    pub millisecond: u16,
}

/// What a native crash tells: the exception's code, the address it happened at, the base
/// address of the app's executable (the address minus the base is the place in the program,
/// stable across runs) and the thread it happened on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::platform) struct NativeCrash {
    /// The exception's code (`EXCEPTION_RECORD::ExceptionCode`), as 0xC0000005 for an access
    /// violation.
    pub code: u32,
    /// Where it happened (`EXCEPTION_RECORD::ExceptionAddress`).
    pub address: usize,
    /// The executable's base address (`GetModuleHandleW(NULL)`).
    pub base: usize,
    /// The thread's id (`GetCurrentThreadId`).
    pub thread: u32,
}

/// A buffer being filled from its start; a write that does not fit is dropped.
struct Line<'a> {
    /// The bytes.
    buf: &'a mut [u8],
    /// How many are written.
    len: usize,
}

impl Line<'_> {
    /// Appends one byte, when there is room.
    fn byte(&mut self, b: u8) {
        if let Some(slot) = self.buf.get_mut(self.len) {
            *slot = b;
            self.len += 1;
        }
    }

    /// Appends `text`, as much of it as fits.
    fn text(&mut self, text: &[u8]) {
        for b in text {
            self.byte(*b);
        }
    }

    /// Appends `value` in decimal, padded with zeros to at least `width` digits.
    fn decimal(&mut self, value: u64, width: usize) {
        let mut digits = [0u8; 20];
        let mut count = 0;
        let mut rest = value;
        while (rest > 0 || count < width.max(1)) && count < digits.len() {
            digits[count] = b'0' + (rest % 10) as u8;
            rest /= 10;
            count += 1;
        }
        for d in digits[..count].iter().rev() {
            self.byte(*d);
        }
    }

    /// Appends `value` as `0x` and `digits` upper-case hexadecimal digits (the low ones).
    fn hex(&mut self, value: u64, digits: u32) {
        self.text(b"0x");
        for i in (0..digits.min(16)).rev() {
            let nibble = ((value >> (i * 4)) & 0xF) as u8;
            self.byte(if nibble < 10 {
                b'0' + nibble
            } else {
                b'A' + nibble - 10
            });
        }
    }
}

/// Writes the crash log's record of `crash` at `time` into `out` and returns how many bytes
/// it took: one line, ending in a line break, as
/// `[2026-12-27T10:00:00.123Z] native crash: code 0xC0000005 at 0x00007FF6A1B2C3D4, module
/// base 0x00007FF6A1B00000, thread 1234` (on one line). Without a time the bracket says
/// `time unknown`. Addresses take as many digits as a pointer has.
pub(in crate::platform) fn crash_line(
    out: &mut [u8; LINE_BYTES],
    time: Option<Clock>,
    crash: NativeCrash,
) -> usize {
    let pointer_digits = usize::BITS / 4;
    let mut line = Line {
        buf: &mut out[..],
        len: 0,
    };
    line.byte(b'[');
    match time {
        Some(t) => {
            line.decimal(u64::from(t.year), 4);
            line.byte(b'-');
            line.decimal(u64::from(t.month), 2);
            line.byte(b'-');
            line.decimal(u64::from(t.day), 2);
            line.byte(b'T');
            line.decimal(u64::from(t.hour), 2);
            line.byte(b':');
            line.decimal(u64::from(t.minute), 2);
            line.byte(b':');
            line.decimal(u64::from(t.second), 2);
            line.byte(b'.');
            line.decimal(u64::from(t.millisecond), 3);
            line.byte(b'Z');
        }
        None => line.text(b"time unknown"),
    }
    line.text(b"] native crash: code ");
    line.hex(u64::from(crash.code), 8);
    line.text(b" at ");
    line.hex(crash.address as u64, pointer_digits);
    line.text(b", module base ");
    line.hex(crash.base as u64, pointer_digits);
    line.text(b", thread ");
    line.decimal(u64::from(crash.thread), 1);
    // The line break always fits: it takes the last byte when the line is too long.
    let end = line.len.min(LINE_BYTES - 1);
    out[end] = b'\n';
    end + 1
}

#[cfg(test)]
mod tests {
    use super::{Clock, LINE_BYTES, Line, NativeCrash, crash_line};

    /// The text [`crash_line`] writes for `time` and `crash`.
    fn line_text(time: Option<Clock>, crash: NativeCrash) -> String {
        let mut out = [0u8; LINE_BYTES];
        let len = crash_line(&mut out, time, crash);
        String::from_utf8(out[..len].to_vec()).unwrap()
    }

    /// An access violation at a known place.
    const CRASH: NativeCrash = NativeCrash {
        code: 0xC000_0005,
        address: 0x7FF6_A1B2_C3D4,
        base: 0x7FF6_A1B0_0000,
        thread: 1234,
    };

    /// The hexadecimal digits are the value's, upper case, padded to the width asked.
    #[test]
    fn hex_is_padded_upper_case_and_exact() {
        let mut buf = [0u8; 48];
        let mut line = Line {
            buf: &mut buf,
            len: 0,
        };
        line.hex(0xC000_0005, 8);
        line.byte(b' ');
        line.hex(0xab, 4);
        line.byte(b' ');
        line.hex(u64::MAX, 16);
        let len = line.len;
        assert_eq!(&buf[..len], b"0xC0000005 0x00AB 0xFFFFFFFFFFFFFFFF");
    }

    /// Decimal digits are padded with zeros to the width asked, and zero is one digit.
    #[test]
    fn decimal_is_padded() {
        let mut buf = [0u8; 48];
        let mut line = Line {
            buf: &mut buf,
            len: 0,
        };
        for (value, width) in [(0, 1), (7, 2), (2026, 4), (5, 3), (u64::MAX, 1)] {
            line.decimal(value, width);
            line.byte(b'|');
        }
        let len = line.len;
        assert_eq!(
            &buf[..len],
            b"0|07|2026|005|18446744073709551615|".as_slice()
        );
    }

    /// The whole line, with and without a time; addresses as wide as a pointer.
    #[test]
    fn the_line_names_code_address_base_and_thread() {
        let time = Clock {
            year: 2026,
            month: 12,
            day: 7,
            hour: 9,
            minute: 5,
            second: 3,
            millisecond: 42,
        };
        let pad = (usize::BITS / 4) as usize;
        let address = format!("0x{:0pad$X}", CRASH.address);
        let base = format!("0x{:0pad$X}", CRASH.base);
        assert_eq!(
            line_text(Some(time), CRASH),
            format!(
                "[2026-12-07T09:05:03.042Z] native crash: code 0xC0000005 at {address}, \
                 module base {base}, thread 1234\n"
            )
        );
        assert!(line_text(None, CRASH).starts_with("[time unknown] native crash: code "));
    }

    /// A write past the end is dropped, never a panic; the line still ends in a break.
    #[test]
    fn a_full_buffer_drops_the_rest() {
        let mut buf = [0u8; 4];
        let mut line = Line {
            buf: &mut buf,
            len: 0,
        };
        line.text(b"abcdef");
        line.hex(1, 16);
        assert_eq!((line.len, &buf), (4, b"abcd"));
        let biggest = NativeCrash {
            code: u32::MAX,
            address: usize::MAX,
            base: usize::MAX,
            thread: u32::MAX,
        };
        let text = line_text(None, biggest);
        assert!(text.len() < LINE_BYTES && text.ends_with('\n'), "{text}");
    }
}
