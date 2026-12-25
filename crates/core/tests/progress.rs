//! Reading Git's progress lines and pacing the updates.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use memegit_core::write::progress::{Progress, Throttle, parse_line};

fn progress(phase: &str, percent: Option<u8>) -> Option<Progress> {
    Some(Progress {
        phase: phase.to_string(),
        percent,
    })
}

#[test]
fn parse_line_reads_phase_and_percent() {
    let cases = [
        (
            "Receiving objects:  45% (450/1000)",
            progress("Receiving objects", Some(45)),
        ),
        (
            "Resolving deltas: 100% (10/10), done.",
            progress("Resolving deltas", Some(100)),
        ),
        (
            "remote: Counting objects: 3, done.",
            progress("Counting objects", None),
        ),
        (
            "remote: Compressing objects:  50% (1/2)",
            progress("Compressing objects", Some(50)),
        ),
        (
            "Receiving objects:  12% (120/1000), 1.20 MiB | 2.40 MiB/s",
            progress("Receiving objects", Some(12)),
        ),
        (
            "Writing objects: 100% (2/2), 136 bytes | 136.00 KiB/s, done.",
            progress("Writing objects", Some(100)),
        ),
        (
            "Enumerating objects: 5, done.",
            progress("Enumerating objects", None),
        ),
        (
            "Updating files:   0% (0/3)",
            progress("Updating files", Some(0)),
        ),
        (
            "remote: Enumerating objects: 7",
            progress("Enumerating objects", None),
        ),
    ];
    for (line, expected) in cases {
        assert_eq!(parse_line(line), expected, "{line:?}");
    }
}

#[test]
fn parse_line_ignores_non_progress_text() {
    let lines = [
        "",
        "remote: ",
        "remote: Welcome to our server! Visit http://example.com",
        "remote: Counting objects",
        "remote: Counting objects:",
        "remote: Counting objects: lots",
        "remote: Counting objects: 50%% fake",
        "remote: Receiving objects: 450% (1/2)",
        "remote: Receiving objects: 99999999999999999999999% (1/2)",
        "Receiving objects:  45%abc",
        "Receiving objects 45%",
        "receiving objects: 45%",
        "Total 3 (delta 0), reused 0 (delta 0), pack-reused 0",
        "To file:///tmp/remote.git",
        " * [new branch]      main -> main",
        "fatal: repository 'x' does not exist",
        "Cloning into 'x'...",
        "hint: Need to specify how to reconcile divergent branches.",
        "remote: remote: Counting objects: 3, done.",
        "Receiving objects:\u{1b}[K 45%",
        "Résolution des deltas: 100% (10/10)",
        "Receiving objects: ٤٥%",
    ];
    for line in lines {
        assert_eq!(parse_line(line), None, "{line:?}");
    }
}

#[test]
fn parse_line_never_panics_on_arbitrary_or_huge_input() {
    let huge = format!("Receiving objects: {}%", "9".repeat(1 << 20));
    assert_eq!(parse_line(&huge), None);
    let long_tail = format!("Receiving objects:  45% {}", "x".repeat(1 << 20));
    assert_eq!(
        parse_line(&long_tail),
        progress("Receiving objects", Some(45))
    );
    // Every byte value, and every prefix of a real line cut anywhere, including inside
    // multi-byte characters made valid by lossy decoding.
    let mut seed: u32 = 1;
    for _ in 0..20_000 {
        let len = (seed % 64) as usize;
        let bytes: Vec<u8> = (0..len)
            .map(|_| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                (seed >> 16) as u8
            })
            .collect();
        let _ = parse_line(&String::from_utf8_lossy(&bytes));
        let mut prefixed = b"remote: Receiving objects: ".to_vec();
        prefixed.extend(&bytes);
        let _ = parse_line(&String::from_utf8_lossy(&prefixed));
    }
    let real = "remote: Résolving deltas: 100% (10/10), done. ✓";
    for end in (0..=real.len()).filter(|i| real.is_char_boundary(*i)) {
        let _ = parse_line(&real[..end]);
    }
}

#[test]
fn throttle_delivers_at_most_ten_per_second_and_always_the_last() {
    let seen = RefCell::new(Vec::new());
    let mut throttle = Throttle::new(|p: Progress| seen.borrow_mut().push(p.percent));
    let start = Instant::now();
    // 1,000 updates over one second: one every millisecond.
    for i in 0..1000u32 {
        let at = start + Duration::from_millis(u64::from(i));
        throttle.push_at(
            Progress {
                phase: "Receiving objects".into(),
                percent: Some((i / 10) as u8),
            },
            at,
        );
    }
    let before_flush = seen.borrow().len();
    assert_eq!(before_flush, 10, "{:?}", seen.borrow());
    throttle.flush();
    let seen = seen.borrow();
    assert_eq!(seen.len(), 11);
    assert_eq!(seen.first(), Some(&Some(0)));
    assert_eq!(seen.last(), Some(&Some(99)), "the last update is delivered");
}

#[test]
fn throttle_flush_with_nothing_held_back_delivers_nothing() {
    let count = RefCell::new(0);
    let mut throttle = Throttle::new(|_: Progress| *count.borrow_mut() += 1);
    throttle.flush();
    assert_eq!(*count.borrow(), 0);
    throttle.push(Progress {
        phase: "Counting objects".into(),
        percent: None,
    });
    throttle.flush();
    throttle.flush();
    assert_eq!(*count.borrow(), 1, "delivered at once, nothing held back");
}

/// B142: an update held back is delivered once the interval has passed even when no
/// other update follows, so a quiet stretch does not show a stale value.
#[test]
fn a_trailing_throttle_delivers_what_it_held_back_after_a_quiet_stretch() {
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = seen.clone();
    let mut throttle = Throttle::trailing(move |p: Progress| sink.lock().unwrap().push(p.percent));
    let update = |percent| Progress {
        phase: "Receiving objects".into(),
        percent: Some(percent),
    };
    throttle.push(update(1));
    throttle.push(update(2));
    throttle.push(update(3));
    assert_eq!(*seen.lock().unwrap(), [Some(1)]);
    let deadline = Instant::now() + Duration::from_secs(5);
    while seen.lock().unwrap().len() < 2 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(*seen.lock().unwrap(), [Some(1), Some(3)]);
    // Nothing is left for the end, and nothing is delivered twice.
    throttle.flush();
    std::thread::sleep(Throttle::<fn(Progress)>::INTERVAL * 2);
    assert_eq!(*seen.lock().unwrap(), [Some(1), Some(3)]);
}

/// B142, review: a transfer's worth of updates (two seconds of them, many held back)
/// starts one timer thread, and dropping the throttle ends it.
#[test]
fn a_trailing_throttle_starts_one_timer_for_a_whole_transfer() {
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = seen.clone();
    let mut throttle = Throttle::trailing(move |p: Progress| sink.lock().unwrap().push(p.percent));
    let started = Instant::now();
    let mut percent = 0u8;
    while started.elapsed() < Duration::from_secs(2) {
        throttle.push(Progress {
            phase: "Receiving objects".into(),
            percent: Some(percent),
        });
        percent = (percent + 1) % 100;
        // Bursts and quiet stretches, so the timer delivers many times.
        let pause = if percent.is_multiple_of(10) { 250 } else { 5 };
        std::thread::sleep(Duration::from_millis(pause));
    }
    assert_eq!(throttle.timers_started(), 1);
    assert!(seen.lock().unwrap().len() > 5);
    let ended = Instant::now();
    drop(throttle);
    assert!(
        ended.elapsed() < Duration::from_secs(1),
        "drop waited on the timer"
    );
}
