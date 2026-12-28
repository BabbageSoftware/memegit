//! The line a native crash writes to the crash log on Windows (`crash.rs`), built in a buffer
//! on the stack: a crashed process may hold the allocator's lock, so nothing here allocates,
//! takes a lock or uses Rust's formatting machinery, and nothing here can panic (every write
//! past the buffer's end is dropped). Nothing here calls the system, so the same code is
//! compiled into the tests on every system (`platform/mod.rs` includes this file under
//! `cfg(all(test, not(windows)))`).
//!
//! Off Windows only the tests reach these functions.
#![cfg_attr(not(windows), allow(dead_code))]

/// Room for one line: the longest line [`crash_line`] writes is about 550 bytes (every
/// field at its widest and [`MAX_RETURNS`] offsets of 16 digits); a usual one about 330.
pub(in crate::platform) const LINE_BYTES: usize = 640;

/// The most return-address candidates a record lists.
pub(in crate::platform) const MAX_RETURNS: usize = 16;

/// The most bytes of stack read for return-address candidates, from the stack pointer up.
pub(in crate::platform) const MAX_STACK_READ: usize = 64 * 1024;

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
/// stable across runs), the thread it happened on and whether it is the main thread, that
/// thread's stack and stack pointer, and the return-address candidates read from the stack.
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
    /// Whether the thread is the one that installed the filter (the main thread); `None`
    /// when that thread's id is not known.
    pub main: Option<bool>,
    /// The thread's stack, lowest and highest address (`GetCurrentThreadStackLimits`);
    /// `None` when the system did not give them.
    pub stack: Option<(usize, usize)>,
    /// The stack pointer at the fault (the context's `Rsp`); `None` without a context.
    pub sp: Option<usize>,
    /// The return-address candidates ([`return_candidates`]); `None` when the stack was not
    /// read.
    pub returns: Option<Returns>,
}

/// Values read from the stack that point inside the app's executable, as offsets from its
/// base, in stack order (nearest the stack pointer first): return-address candidates. A
/// value that is a stale return address or a pointer to the executable's data is a
/// candidate too; nothing else of the stack is kept, so no bytes that may hold a secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::platform) struct Returns {
    /// The offsets; only the first `count` are set.
    pub offsets: [usize; MAX_RETURNS],
    /// How many there are, at most [`MAX_RETURNS`].
    pub count: usize,
}

/// The most regions [`readable_ranges`] asks the system about.
pub(in crate::platform) const MAX_REGION_QUERIES: usize = 8;

/// A region of memory as the system describes it (`VirtualQuery` on Windows): where it
/// starts, its size, and whether it may be read (committed, neither a guard page nor
/// no-access).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::platform) struct Region {
    /// Its first address.
    pub base: usize,
    /// Its size in bytes.
    pub size: usize,
    /// Whether it may be read.
    pub readable: bool,
}

/// The parts of a stack that may be read, as `[start, end)` pairs, lowest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::platform) struct ReadRanges {
    /// The ranges; only the first `count` are set.
    pub ranges: [(usize, usize); MAX_REGION_QUERIES],
    /// How many there are.
    pub count: usize,
}

/// Which parts of the stack above `sp` may be read: the window from `sp` (rounded up to a
/// word) towards the stack's highest address, at most [`MAX_STACK_READ`] bytes and never
/// outside `stack` (lowest, highest), cut to the regions `query` says are readable. `query`
/// describes the region holding an address; it is asked at most [`MAX_REGION_QUERIES`] times,
/// first at the window's start, then at the end of each region, so an unreadable region is
/// skipped upward. It stops at the window's end, when `query` answers `None`, or when the
/// region given does not hold the address asked about. `None`, with no query, when `sp` is
/// not inside `stack`.
pub(in crate::platform) fn readable_ranges(
    sp: usize,
    stack: (usize, usize),
    mut query: impl FnMut(usize) -> Option<Region>,
) -> Option<ReadRanges> {
    let (low, high) = stack;
    if sp < low || sp >= high {
        return None;
    }
    let start = sp.checked_next_multiple_of(size_of::<usize>())?;
    let end = high.min(start.saturating_add(MAX_STACK_READ));
    let mut found = ReadRanges {
        ranges: [(0, 0); MAX_REGION_QUERIES],
        count: 0,
    };
    let mut at = start;
    for _ in 0..MAX_REGION_QUERIES {
        if at >= end {
            break;
        }
        let Some(region) = query(at) else {
            break;
        };
        let region_end = region.base.saturating_add(region.size);
        if region.base > at || region_end <= at {
            break;
        }
        if region.readable {
            found.ranges[found.count] = (at, region_end.min(end));
            found.count += 1;
        }
        at = region_end;
    }
    Some(found)
}

/// The return-address candidates on a stack: the words in the [`readable_ranges`] above
/// `sp` (asking `query` about regions), each value inside the module at `module` (base, size)
/// kept as its offset from the base, up to [`MAX_RETURNS`], in stack order. `read` reads the
/// word at an address; it is called only for aligned addresses inside those ranges. `None`,
/// with nothing read, when `sp` is not inside `stack`, the module's size is not known, or no
/// part of the window is readable.
pub(in crate::platform) fn return_candidates(
    sp: usize,
    stack: (usize, usize),
    module: (usize, usize),
    query: impl FnMut(usize) -> Option<Region>,
    mut read: impl FnMut(usize) -> usize,
) -> Option<Returns> {
    const WORD: usize = size_of::<usize>();
    let (base, size) = module;
    if size == 0 {
        return None;
    }
    let ranges = readable_ranges(sp, stack, query)?;
    if ranges.count == 0 {
        return None;
    }
    let mut returns = Returns {
        offsets: [0; MAX_RETURNS],
        count: 0,
    };
    for &(start, end) in &ranges.ranges[..ranges.count] {
        let mut at = start;
        while returns.count < MAX_RETURNS && at.checked_add(WORD).is_some_and(|next| next <= end) {
            let value = read(at);
            if value >= base && value - base < size {
                returns.offsets[returns.count] = value - base;
                returns.count += 1;
            }
            at += WORD;
        }
    }
    Some(returns)
}

/// The size of the loaded image whose first bytes are `header` (the PE header's
/// `SizeOfImage`), or `None` when `header` is not a PE header or is too short to hold it.
pub(in crate::platform) fn image_size(header: &[u8]) -> Option<usize> {
    let u32_at = |at: usize| -> Option<u32> {
        let bytes = header.get(at..at.checked_add(4)?)?;
        Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    };
    if header.get(..2)? != b"MZ" {
        return None;
    }
    let pe = usize::try_from(u32_at(0x3c)?).ok()?;
    if u32_at(pe)? != 0x0000_4550 {
        return None;
    }
    let optional = pe.checked_add(24)?;
    let magic = header.get(optional..optional.checked_add(2)?)?;
    if magic != [0x0b, 0x01] && magic != [0x0b, 0x02] {
        return None;
    }
    // At the same offset in PE32 and PE32+.
    let size = usize::try_from(u32_at(optional.checked_add(56)?)?).ok()?;
    (size != 0).then_some(size)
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

    /// Appends `value` as `0x` and its upper-case hexadecimal digits, with no leading zero.
    fn hex_short(&mut self, value: u64) {
        let digits = (u64::BITS - value.leading_zeros()).div_ceil(4).max(1);
        self.hex(value, digits);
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
/// base 0x00007FF6A1B00000, thread 1234, main thread, stack 0x000000A1B2000000 to
/// 0x000000A1B2800000, sp 0x000000A1B27FE3F0, returns +0x2C3D4 +0x1F00A` (on one line).
/// Without a time the bracket says `time unknown`. Addresses take as many digits as a pointer
/// has; the returns are offsets from the module base. What is not known says so:
/// `main thread unknown`, `stack unknown`, `sp unknown`, `returns not read`; `returns none`
/// when the stack was read and held none.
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
    line.text(match crash.main {
        Some(true) => b", main thread",
        Some(false) => b", not the main thread",
        None => b", main thread unknown",
    });
    match crash.stack {
        Some((low, high)) => {
            line.text(b", stack ");
            line.hex(low as u64, pointer_digits);
            line.text(b" to ");
            line.hex(high as u64, pointer_digits);
        }
        None => line.text(b", stack unknown"),
    }
    match crash.sp {
        Some(sp) => {
            line.text(b", sp ");
            line.hex(sp as u64, pointer_digits);
        }
        None => line.text(b", sp unknown"),
    }
    match crash.returns {
        Some(returns) if returns.count > 0 => {
            line.text(b", returns");
            for offset in returns.offsets.iter().take(returns.count) {
                line.text(b" +");
                line.hex_short(*offset as u64);
            }
        }
        Some(_) => line.text(b", returns none"),
        None => line.text(b", returns not read"),
    }
    // The line break always fits: it takes the last byte when the line is too long.
    let end = line.len.min(LINE_BYTES - 1);
    out[end] = b'\n';
    end + 1
}

#[cfg(test)]
mod tests {
    use super::{
        Clock, LINE_BYTES, Line, MAX_REGION_QUERIES, MAX_RETURNS, MAX_STACK_READ, NativeCrash,
        ReadRanges, Region, Returns, crash_line, image_size, readable_ranges, return_candidates,
    };

    /// The text [`crash_line`] writes for `time` and `crash`.
    fn line_text(time: Option<Clock>, crash: NativeCrash) -> String {
        let mut out = [0u8; LINE_BYTES];
        let len = crash_line(&mut out, time, crash);
        String::from_utf8(out[..len].to_vec()).unwrap()
    }

    /// An access violation at a known place, with nothing known of the stack.
    const CRASH: NativeCrash = NativeCrash {
        code: 0xC000_0005,
        address: 0x7FF6_A1B2_C3D4,
        base: 0x7FF6_A1B0_0000,
        thread: 1234,
        main: None,
        stack: None,
        sp: None,
        returns: None,
    };

    /// `offsets` as [`Returns`].
    fn returns(offsets: &[usize]) -> Returns {
        let mut all = [0; MAX_RETURNS];
        all[..offsets.len()].copy_from_slice(offsets);
        Returns {
            offsets: all,
            count: offsets.len(),
        }
    }

    /// A word-sized value as `usize`, for the 64-bit addresses below on any host.
    const W: usize = size_of::<usize>();

    /// A system that says all memory is one readable region.
    fn all_readable(_: usize) -> Option<Region> {
        Some(Region {
            base: 0,
            size: usize::MAX,
            readable: true,
        })
    }

    /// A system with `regions` (sorted, adjoining): the one holding an address, recording
    /// each address asked about in `asked`.
    fn regions_of(
        regions: &[Region],
        asked: &std::cell::RefCell<Vec<usize>>,
    ) -> impl FnMut(usize) -> Option<Region> {
        move |at| {
            asked.borrow_mut().push(at);
            regions
                .iter()
                .find(|r| r.base <= at && at - r.base < r.size)
                .copied()
        }
    }

    /// `pairs` as [`ReadRanges`].
    fn ranges(pairs: &[(usize, usize)]) -> ReadRanges {
        let mut all = [(0, 0); MAX_REGION_QUERIES];
        all[..pairs.len()].copy_from_slice(pairs);
        ReadRanges {
            ranges: all,
            count: pairs.len(),
        }
    }

    /// One committed region holding the whole window: the window is read, cut to the
    /// stack's top and to `MAX_STACK_READ`; one query.
    #[test]
    fn a_readable_region_gives_the_window() {
        let asked = std::cell::RefCell::new(Vec::new());
        let stack = [Region {
            base: 0x10_0000,
            size: 0x10_0000,
            readable: true,
        }];
        let found = readable_ranges(
            0x1F_F001,
            (0x10_0000, 0x20_0000),
            regions_of(&stack, &asked),
        );
        assert_eq!(found, Some(ranges(&[(0x1F_F000 + W, 0x20_0000)])));
        assert_eq!(*asked.borrow(), vec![0x1F_F000 + W]);
        let deep = readable_ranges(0x10_0000, (0x10_0000, 0x20_0000), all_readable);
        assert_eq!(
            deep,
            Some(ranges(&[(0x10_0000, 0x10_0000 + MAX_STACK_READ)]))
        );
    }

    /// An unreadable region at the stack pointer (reserved, a guard page) is skipped upward,
    /// region by region; readable ones after it are read, each cut to its own end.
    #[test]
    fn unreadable_regions_are_skipped_upward() {
        let asked = std::cell::RefCell::new(Vec::new());
        let regions = [
            Region {
                base: 0x1000,
                size: 0x2000,
                readable: false,
            },
            Region {
                base: 0x3000,
                size: 0x1000,
                readable: false,
            },
            Region {
                base: 0x4000,
                size: 0x1000,
                readable: true,
            },
            Region {
                base: 0x5000,
                size: 0x1000,
                readable: false,
            },
            Region {
                base: 0x6000,
                size: 0x2000,
                readable: true,
            },
        ];
        let found = readable_ranges(0x1800, (0x1000, 0x8000), regions_of(&regions, &asked));
        assert_eq!(found, Some(ranges(&[(0x4000, 0x5000), (0x6000, 0x8000)])));
        assert_eq!(
            *asked.borrow(),
            vec![0x1800, 0x3000, 0x4000, 0x5000, 0x6000]
        );
    }

    /// At most `MAX_REGION_QUERIES` queries; nothing readable within them reads nothing.
    #[test]
    fn region_queries_are_bounded() {
        let asked = std::cell::RefCell::new(Vec::new());
        let pages: Vec<Region> = (0..64)
            .map(|k| Region {
                base: 0x1000 * (k + 1),
                size: 0x1000,
                readable: false,
            })
            .collect();
        let found = readable_ranges(0x1000, (0x1000, 0x41000), regions_of(&pages, &asked));
        assert_eq!(found, Some(ranges(&[])));
        assert_eq!(asked.borrow().len(), MAX_REGION_QUERIES);
        // And then no word is read, and the returns are "not read".
        let mut reads = 0;
        let returns = return_candidates(
            0x1000,
            (0x1000, 0x41000),
            (0x1000, 0x1000),
            regions_of(&pages, &asked),
            |_| {
                reads += 1;
                0
            },
        );
        assert_eq!((returns, reads), (None, 0));
    }

    /// A failed query, or an answer that does not hold the address asked about, stops the
    /// walk; a stack pointer outside the stack asks nothing.
    #[test]
    fn a_bad_answer_stops_the_walk() {
        let asked = std::cell::RefCell::new(Vec::new());
        let gap = [Region {
            base: 0x1000,
            size: 0x1000,
            readable: true,
        }];
        let found = readable_ranges(0x1000, (0x1000, 0x8000), regions_of(&gap, &asked));
        assert_eq!(found, Some(ranges(&[(0x1000, 0x2000)])));
        assert_eq!(*asked.borrow(), vec![0x1000, 0x2000]);
        let elsewhere = |_: usize| {
            Some(Region {
                base: 0x9000,
                size: 0x1000,
                readable: true,
            })
        };
        assert_eq!(
            readable_ranges(0x1000, (0x1000, 0x8000), elsewhere),
            Some(ranges(&[]))
        );
        let empty = |_: usize| {
            Some(Region {
                base: 0x1000,
                size: 0,
                readable: true,
            })
        };
        assert_eq!(
            readable_ranges(0x1000, (0x1000, 0x8000), empty),
            Some(ranges(&[]))
        );
        asked.borrow_mut().clear();
        assert_eq!(
            readable_ranges(0x500, (0x1000, 0x8000), regions_of(&gap, &asked)),
            None
        );
        assert!(asked.borrow().is_empty());
    }

    /// Words are read only inside the readable ranges, and candidates keep stack order
    /// across them.
    #[test]
    fn candidates_come_only_from_readable_ranges() {
        let asked = std::cell::RefCell::new(Vec::new());
        let regions = [
            Region {
                base: 0x1000,
                size: 0x1000,
                readable: true,
            },
            Region {
                base: 0x2000,
                size: 0x1000,
                readable: false,
            },
            Region {
                base: 0x3000,
                size: 0x1000,
                readable: true,
            },
        ];
        let module = (0x7000_0000, 0x1000);
        let mut read_at = Vec::new();
        let found = return_candidates(
            0x1FF0,
            (0x1000, 0x4000),
            module,
            regions_of(&regions, &asked),
            |at| {
                read_at.push(at);
                match at {
                    0x1FF8 => 0x7000_0010,
                    0x3008 => 0x7000_0020,
                    _ => 0,
                }
            },
        )
        .unwrap();
        assert_eq!(&found.offsets[..found.count], &[0x10, 0x20][..]);
        assert!(
            read_at
                .iter()
                .all(|at| (0x1FF0..0x2000).contains(at) || (0x3000..0x4000).contains(at))
        );
        assert_eq!(read_at.len(), 2 + 0x1000 / W);
    }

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
                 module base {base}, thread 1234, main thread unknown, stack unknown, \
                 sp unknown, returns not read\n"
            )
        );
        assert!(line_text(None, CRASH).starts_with("[time unknown] native crash: code "));
    }

    /// With everything known: the line's beginning is the one 0.2.2 wrote, byte for byte,
    /// and the main thread, the stack's bounds, the stack pointer and the offsets follow it,
    /// the offsets in the order given, short and upper case.
    #[test]
    fn the_line_adds_the_thread_the_stack_and_the_returns() {
        let pad = (usize::BITS / 4) as usize;
        let hex = |v: usize| format!("0x{v:0pad$X}");
        let crash = NativeCrash {
            code: 0xC000_00FD,
            main: Some(true),
            stack: Some((0xE3_C1A0_0000, 0xE3_C220_0000)),
            sp: Some(0xE3_C1A0_1FF0),
            returns: Some(returns(&[0xBA_8213, 0x5, 0x1B3_91C7])),
            ..CRASH
        };
        let text = line_text(None, crash);
        let beginning = format!(
            "[time unknown] native crash: code 0xC00000FD at {}, module base {}, thread 1234",
            hex(CRASH.address),
            hex(CRASH.base)
        );
        assert_eq!(
            text,
            format!(
                "{beginning}, main thread, stack {} to {}, sp {}, \
                 returns +0xBA8213 +0x5 +0x1B391C7\n",
                hex(0xE3_C1A0_0000),
                hex(0xE3_C220_0000),
                hex(0xE3_C1A0_1FF0)
            )
        );
        let other = NativeCrash {
            main: Some(false),
            returns: Some(returns(&[])),
            ..crash
        };
        let text = line_text(None, other);
        assert!(
            text.contains(", thread 1234, not the main thread, stack "),
            "{text}"
        );
        assert!(text.ends_with(", returns none\n"), "{text}");
    }

    /// The stack is read from the stack pointer up, a word at a time, inside the stack's
    /// bounds and at most `MAX_STACK_READ` bytes; values inside the module become offsets,
    /// in stack order; others are skipped.
    #[test]
    fn candidates_are_the_module_values_from_the_stack_pointer_up() {
        let (low, high) = (0x10_0000, 0x20_0000);
        let module = (0x7FF0_0000, 0x10_0000);
        // Word `k` above the start holds `values[k]`; the rest hold 0.
        let sp = 0x1F_FF00 + 3; // not aligned: reading starts at the next word
        let start = 0x1F_FF00 + W;
        let values = [
            0x7FF0_0000 + 0x1234,        // inside: offset 0x1234
            0x42,                        // outside
            0x7FF0_0000 - 1,             // just below the module
            0x7FF0_0000 + 0x10_0000 - 1, // the module's last byte
            0x7FF0_0000 + 0x10_0000,     // just past it
            0x7FF0_0000,                 // the base itself: offset 0
        ];
        let mut read_at = Vec::new();
        let found = return_candidates(sp, (low, high), module, all_readable, |at| {
            read_at.push(at);
            values.get((at - start) / W).copied().unwrap_or(0)
        })
        .expect("sp is inside the stack");
        assert_eq!(&found.offsets[..found.count], &[0x1234, 0xF_FFFF, 0][..]);
        // Every word from the start to the stack's highest address, and none past it.
        assert_eq!(read_at.first(), Some(&start));
        assert_eq!(read_at.last(), Some(&(high - W)));
        assert!(
            read_at
                .iter()
                .all(|at| at % W == 0 && *at >= sp && at + W <= high)
        );
    }

    /// At most `MAX_RETURNS` candidates are kept, and reading stops once they are found; on
    /// a deep stack at most `MAX_STACK_READ` bytes are read.
    #[test]
    fn candidates_and_reads_are_bounded() {
        let module = (0x1000, 0x1000);
        let mut reads = 0;
        let found = return_candidates(0x10_0000, (0, 0x100_0000), module, all_readable, |at| {
            reads += 1;
            0x1000 + at % 0x1000
        })
        .unwrap();
        assert_eq!((found.count, reads), (MAX_RETURNS, MAX_RETURNS));
        let mut read_at = Vec::new();
        let found = return_candidates(0x10_0000, (0, 0x100_0000), module, all_readable, |at| {
            read_at.push(at);
            7
        })
        .unwrap();
        assert_eq!(found.count, 0);
        assert_eq!(read_at.len(), MAX_STACK_READ / W);
        assert_eq!(read_at.last(), Some(&(0x10_0000 + MAX_STACK_READ - W)));
    }

    /// Nothing is read when the stack pointer is outside the stack, when the module's size
    /// is not known, or when the stack's bounds are reversed.
    #[test]
    fn candidates_are_not_read_outside_the_stack() {
        let reads = std::cell::Cell::new(0);
        let read = |_: usize| {
            reads.set(reads.get() + 1);
            0x1000
        };
        let module = (0x1000, 0x1000);
        assert_eq!(
            return_candidates(0x50, (0x100, 0x200), module, all_readable, read),
            None
        );
        assert_eq!(
            return_candidates(0x200, (0x100, 0x200), module, all_readable, read),
            None
        );
        assert_eq!(
            return_candidates(0x150, (0x200, 0x100), module, all_readable, read),
            None
        );
        assert_eq!(
            return_candidates(0x150, (0x100, 0x200), (0x1000, 0), all_readable, read),
            None
        );
        assert_eq!(reads.get(), 0);
        // A stack pointer in the last word reads that word only.
        let found =
            return_candidates(0x200 - W, (0x100, 0x200), module, all_readable, read).unwrap();
        assert_eq!((found.count, reads.get()), (1, 1));
    }

    /// The image's size comes from a PE header's `SizeOfImage`, in PE32+ and PE32; anything
    /// else, or a header too short to hold it, gives `None`.
    #[test]
    fn the_image_size_is_read_from_the_pe_header() {
        let header = |magic: u16, size: u32| {
            let mut h = vec![0u8; 0x200];
            h[..2].copy_from_slice(b"MZ");
            h[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
            h[0x80..0x84].copy_from_slice(b"PE\0\0");
            h[0x98..0x9a].copy_from_slice(&magic.to_le_bytes());
            h[0x98 + 56..0x98 + 60].copy_from_slice(&size.to_le_bytes());
            h
        };
        assert_eq!(image_size(&header(0x20b, 0x2A2_3000)), Some(0x2A2_3000));
        assert_eq!(image_size(&header(0x10b, 0x5000)), Some(0x5000));
        assert_eq!(image_size(&header(0x20b, 0)), None);
        assert_eq!(image_size(&header(0x107, 0x5000)), None);
        assert_eq!(image_size(&header(0x20b, 0x5000)[..0x98 + 58]), None);
        let mut no_mz = header(0x20b, 0x5000);
        no_mz[0] = b'Z';
        assert_eq!(image_size(&no_mz), None);
        let mut no_pe = header(0x20b, 0x5000);
        no_pe[0x81] = b'X';
        assert_eq!(image_size(&no_pe), None);
        let mut far = header(0x20b, 0x5000);
        far[0x3c..0x40].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(image_size(&far), None);
        assert_eq!(image_size(b"M"), None);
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
            main: Some(false),
            stack: Some((usize::MAX, usize::MAX)),
            sp: Some(usize::MAX),
            returns: Some(Returns {
                offsets: [usize::MAX; MAX_RETURNS],
                count: MAX_RETURNS,
            }),
        };
        let text = line_text(None, biggest);
        assert!(text.len() < LINE_BYTES && text.ends_with('\n'), "{text}");
    }
}
