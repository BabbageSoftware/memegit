//! The prompt pipe's name rule (`src/pipe_name.rs`), which the helper and the core apply on
//! Windows before they open or create a pipe. Pure text, so it is tested on every system.

#[path = "../src/pipe_name.rs"]
mod pipe_name;

use pipe_name::{LOCAL_PIPE_PREFIX, MAX_PIPE_NAME, is_local_pipe_name};

#[test]
fn a_local_pipe_with_a_plain_name_is_accepted() {
    assert!(is_local_pipe_name(
        r"\\.\pipe\memegit-0123456789abcdef0123456789abcdef"
    ));
    assert!(is_local_pipe_name(r"\\.\pipe\A_b-9"));
}

#[test]
fn another_computers_pipe_is_refused() {
    assert!(!is_local_pipe_name(r"\\server\pipe\memegit-0123"));
    assert!(!is_local_pipe_name(r"\\192.168.0.1\pipe\memegit-0123"));
    assert!(!is_local_pipe_name(r"\\localhost\pipe\memegit-0123"));
}

#[test]
fn every_other_form_of_the_prefix_is_refused() {
    for name in [
        r"\\?\pipe\memegit",
        r"//./pipe/memegit",
        r"\\.\PIPE\memegit",
        r"\\.\pipe/memegit",
        r"\??\pipe\memegit",
        r"\Device\NamedPipe\memegit",
        r"\\.\pipe",
        "memegit",
        "",
    ] {
        assert!(!is_local_pipe_name(name), "{name}");
    }
}

#[test]
fn a_name_that_could_be_read_as_another_path_is_refused() {
    for name in [
        r"\\.\pipe\",
        r"\\.\pipe\..\server\pipe\x",
        r"\\.\pipe\a\b",
        r"\\.\pipe\a/b",
        r"\\.\pipe\.",
        r"\\.\pipe\..",
        r"\\.\pipe\a.b",
        r"\\.\pipe\a b",
        r"\\.\pipe\a ",
        r"\\.\pipe\a:b",
        "\\\\.\\pipe\\a\0b",
        "\\\\.\\pipe\\é",
    ] {
        assert!(!is_local_pipe_name(name), "{name:?}");
    }
}

#[test]
fn the_whole_name_is_at_most_256_characters() {
    let longest = format!(
        "{LOCAL_PIPE_PREFIX}{}",
        "a".repeat(MAX_PIPE_NAME - LOCAL_PIPE_PREFIX.len())
    );
    assert_eq!(longest.len(), 256);
    assert!(is_local_pipe_name(&longest));
    assert!(!is_local_pipe_name(&format!("{longest}a")));
}
