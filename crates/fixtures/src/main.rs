//! `memegit-fixtures`: writes the benchmark repositories that every speed
//! gate is measured against. A build tool, not part of the shipped app.
//!
//! Both fixtures are written through one streamed `git fast-import` with
//! fixed dates and seeded content, so a seed always yields the same hashes.
//! A fixture is built in `<dir>.partial` and renamed into place when done;
//! an existing repository at `<dir>` is kept as it is.

// Every item here has a doc comment, and this keeps it so: `missing_docs` in every build,
// the clippy lint whenever clippy runs.
#![deny(missing_docs, clippy::missing_docs_in_private_items)]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::str::FromStr;
use std::time::Instant;

/// The usage text, printed (as the error) for a wrong command line; it lists each
/// option's default.
const USAGE: &str = "usage:
  memegit-fixtures history <dir> [--commits 100000] [--merge-ratio 0.2] [--max-live 30] [--refs 2000] [--seed 1]
  memegit-fixtures tree <dir> [--files 50000] [--depth 6] [--modified 200] [--seed 1]";

/// Author date of the first commit; each later commit is one minute after.
const START_TIME: u64 = 1_700_000_000;
/// The made-up authors commits are spread over (names and `example.com` addresses).
const AUTHORS: [(&str, &str); 6] = [
    ("Avery Quill", "avery@example.com"),
    ("Brook Harlan", "brook@example.com"),
    ("Casey Morrow", "casey@example.com"),
    ("Devon Ash", "devon@example.com"),
    ("Emery Vale", "emery@example.com"),
    ("Finley Rook", "finley@example.com"),
];
/// The folders under `src/` the history's source files live in.
const MODULES: [&str; 16] = [
    "app", "auth", "cache", "cli", "config", "db", "graph", "http", "io", "jobs", "log", "net",
    "parse", "render", "store", "util",
];
/// Source files per module, so the history has 16 × 25 = 400 source files.
const FILES_PER_MODULE: usize = 25;
/// The words feature branch names are made from (`feature/<topic>-<n>`).
const TOPICS: [&str; 12] = [
    "login",
    "search",
    "export",
    "sync",
    "theme",
    "cache",
    "retry",
    "upload",
    "audit",
    "billing",
    "onboarding",
    "metrics",
];
/// The text file rewritten by the commit tagged `DIFF_TAG`: it starts with
/// `BIG_FILE_LINES` lines and that commit doubles it.
const BIG_FILE: &str = "data/big.txt";
/// How many lines `BIG_FILE` starts with.
const BIG_FILE_LINES: usize = 1000;
/// The tag on the commit that rewrites `BIG_FILE`: the diff of 2,000 changed lines the
/// speed gates measure.
const DIFF_TAG: &str = "fixture/diff-2000";

/// A failure is the message printed after `memegit-fixtures: `.
type Result<T> = std::result::Result<T, String>;

/// Runs the command line; a failure prints its message to standard error and exits 1.
fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("memegit-fixtures: {message}");
            ExitCode::FAILURE
        }
    }
}

/// `history <dir> [options]` or `tree <dir> [options]`; anything else is the usage.
fn run(args: &[String]) -> Result<()> {
    let [kind, dir, flags @ ..] = args else {
        return Err(USAGE.to_string());
    };
    let dir = Path::new(dir);
    match kind.as_str() {
        "history" => {
            let options = HistoryOptions::parse(flags)?;
            generate(dir, |path| write_history(path, &options))
        }
        "tree" => {
            let options = TreeOptions::parse(flags)?;
            generate(dir, |path| write_tree(path, &options))
        }
        _ => Err(USAGE.to_string()),
    }
}

// ---------------------------------------------------------------- options

/// `--name value` pairs, each name allowed at most once.
fn parse_flags(flags: &[String], known: &[&str]) -> Result<BTreeMap<String, String>> {
    let mut values = BTreeMap::new();
    let mut rest = flags.iter();
    while let Some(flag) = rest.next() {
        let name = flag
            .strip_prefix("--")
            .filter(|name| known.contains(name))
            .ok_or_else(|| format!("unknown option {flag}\n{USAGE}"))?;
        let value = rest.next().ok_or_else(|| format!("{flag} needs a value"))?;
        if values.insert(name.to_string(), value.clone()).is_some() {
            return Err(format!("{flag} given twice"));
        }
    }
    Ok(values)
}

/// The value of option `name` parsed as `T`, or `default` when it was not given.
fn flag<T: FromStr>(values: &BTreeMap<String, String>, name: &str, default: T) -> Result<T> {
    match values.get(name) {
        None => Ok(default),
        Some(text) => text
            .parse()
            .map_err(|_| format!("--{name}: invalid value {text:?}")),
    }
}

/// The options of `history`, checked by `parse`.
struct HistoryOptions {
    /// How many commits, at least 2.
    commits: usize,
    /// The share of commits that are merges, 0 to 0.45.
    merge_ratio: f64,
    /// The most branches open at once, `main` included; at least 2.
    max_live: usize,
    /// How many refs (branches and tags) the repository ends with; more than `max_live`
    /// and at most `commits + 1`.
    refs: usize,
    /// The random seed: the same seed gives the same hashes.
    seed: u64,
}

impl HistoryOptions {
    /// Reads `--commits`, `--merge-ratio`, `--max-live`, `--refs` and `--seed`, with their
    /// defaults, and refuses a combination the generator cannot honour.
    fn parse(flags: &[String]) -> Result<Self> {
        let values = parse_flags(
            flags,
            &["commits", "merge-ratio", "max-live", "refs", "seed"],
        )?;
        let options = HistoryOptions {
            commits: flag(&values, "commits", 100_000)?,
            merge_ratio: flag(&values, "merge-ratio", 0.2)?,
            max_live: flag(&values, "max-live", 30)?,
            refs: flag(&values, "refs", 2000)?,
            seed: flag(&values, "seed", 1)?,
        };
        if options.commits < 2 {
            return Err("--commits must be at least 2".to_string());
        }
        // Every merge consumes a branch that a non-merge commit started.
        if !(0.0..=0.45).contains(&options.merge_ratio) {
            return Err("--merge-ratio must be between 0 and 0.45".to_string());
        }
        if options.max_live < 2 {
            return Err("--max-live must be at least 2".to_string());
        }
        // Live branches plus the diff tag always get a ref.
        if options.refs < options.max_live + 1 {
            return Err("--refs must be greater than --max-live".to_string());
        }
        if options.refs > options.commits + 1 {
            return Err("--refs exceeds what --commits can carry".to_string());
        }
        Ok(options)
    }
}

/// The options of `tree`, checked by `parse`.
struct TreeOptions {
    /// How many files, at least 1.
    files: usize,
    /// The deepest folder level, at least 1; the first file is always that deep.
    depth: usize,
    /// How many files are changed on disk after the checkout, at most `files`.
    modified: usize,
    /// The random seed: the same seed gives the same tree.
    seed: u64,
}

impl TreeOptions {
    /// Reads `--files`, `--depth`, `--modified` and `--seed`, with their defaults, and
    /// refuses values out of range.
    fn parse(flags: &[String]) -> Result<Self> {
        let values = parse_flags(flags, &["files", "depth", "modified", "seed"])?;
        let options = TreeOptions {
            files: flag(&values, "files", 50_000)?,
            depth: flag(&values, "depth", 6)?,
            modified: flag(&values, "modified", 200)?,
            seed: flag(&values, "seed", 1)?,
        };
        if options.files == 0 || options.depth == 0 {
            return Err("--files and --depth must be at least 1".to_string());
        }
        if options.modified > options.files {
            return Err("--modified cannot exceed --files".to_string());
        }
        Ok(options)
    }
}

// ---------------------------------------------------------------- random

/// SplitMix64: small, seedable, and stable across platforms and releases.
struct Rng(u64);

impl Rng {
    /// The next 64 random bits.
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        mix(self.0)
    }

    /// Uniform in `[0, 1)`.
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// A value in `0..n` (`n` at least 1); the slight bias of a modulo does not matter here.
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    /// `k` distinct values from `0..n`, ascending.
    fn sample(&mut self, n: usize, k: usize) -> Vec<usize> {
        let mut pool: Vec<usize> = (0..n).collect();
        for i in 0..k {
            let j = i + self.below(n - i);
            pool.swap(i, j);
        }
        pool.truncate(k);
        pool.sort_unstable();
        pool
    }
}

/// SplitMix64's finaliser: spreads the bits of `value`.
fn mix(value: u64) -> u64 {
    let mut z = value;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// A fixed hash of three numbers, for file contents that depend only on their inputs.
fn hash3(a: u64, b: u64, c: u64) -> u64 {
    mix(mix(mix(a) ^ b) ^ c)
}

// ---------------------------------------------------------------- git

/// The one list of a clean Git environment, shared with the core's tests.
#[path = "../../core/tests/common/clean_git_env.rs"]
mod clean_git_env;

/// `git -C dir` with an environment built from nothing: the core's tests' list
/// ([`clean_git_env::clean_git_env`]) with `HOME` at `dir` and no global configuration.
/// Nothing of the person's (a `GIT_DIR`, `GIT_INDEX_FILE`, their configuration,
/// attributes or ignore rules) can change a fixture.
fn git(dir: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .env_clear()
        .envs(clean_git_env::clean_git_env(dir, Path::new("/dev/null")))
        .arg("-C")
        .arg(dir);
    command
}

/// Runs `git -C dir args…`; its trimmed standard output, or a failure holding its standard
/// error.
fn run_git(dir: &Path, args: &[&str]) -> Result<String> {
    let output = git(dir)
        .args(args)
        .output()
        .map_err(|error| format!("cannot run git: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// True when `dir` is the top of a repository whose HEAD resolves.
fn is_repository(dir: &Path) -> bool {
    dir.is_dir()
        && run_git(dir, &["rev-parse", "--git-dir"]).is_ok_and(|git_dir| git_dir == ".git")
        && run_git(dir, &["rev-parse", "--verify", "--quiet", "HEAD"]).is_ok()
}

/// Builds a fixture in `<dir>.partial`, then renames it to `dir`. Skips
/// the work when `dir` already holds a repository.
fn generate(dir: &Path, build: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    if is_repository(dir) {
        eprintln!("{} already exists, skipping", dir.display());
        return Ok(());
    }
    let io_error = |error: io::Error| format!("{}: {error}", dir.display());
    if dir.exists() {
        let mut entries = dir.read_dir().map_err(io_error)?;
        if entries.next().is_some() {
            return Err(format!(
                "{} exists but is not a fixture repository; remove it first",
                dir.display()
            ));
        }
        std::fs::remove_dir(dir).map_err(io_error)?;
    }
    let name = dir
        .file_name()
        .ok_or_else(|| format!("{} has no directory name", dir.display()))?;
    let mut partial_name = name.to_os_string();
    partial_name.push(".partial");
    let partial: PathBuf = dir.with_file_name(partial_name);
    if partial.exists() {
        std::fs::remove_dir_all(&partial).map_err(io_error)?;
    }
    std::fs::create_dir_all(&partial).map_err(io_error)?;

    let started = Instant::now();
    run_git(
        &partial,
        &[
            "init",
            "--quiet",
            "--object-format=sha1",
            "--initial-branch=main",
        ],
    )?;
    build(&partial)?;
    std::fs::rename(&partial, dir).map_err(io_error)?;
    eprintln!(
        "generated {} in {:.1} s",
        dir.display(),
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

// ---------------------------------------------------------------- fast-import

/// A file's content in a commit of the stream.
enum Content<'a> {
    /// A blob written before, by its mark.
    Mark(u64),
    /// The bytes, written inline in the commit.
    Inline(&'a [u8]),
}

/// One commit to write.
struct Commit<'a> {
    /// The parents' marks: none for a root, two for a merge.
    parents: &'a [u64],
    /// An index into `AUTHORS`; author and committer alike.
    author: usize,
    /// Author and committer time, seconds since 1970, UTC.
    time: u64,
    /// The commit message, written by its exact length.
    message: &'a str,
    /// The files it sets, as path and content; every one mode `100644`.
    files: Vec<(&'a str, Content<'a>)>,
}

/// Writes a `git fast-import` stream. Commits all go to `refs/heads/main`
/// with explicit parents; final refs are set with `reset` afterwards.
struct Stream<W: Write> {
    /// Where the stream goes: `git fast-import`'s standard input.
    out: W,
    /// The last mark given out; marks start at 1.
    next_mark: u64,
}

impl<W: Write> Stream<W> {
    /// A new mark.
    fn mark(&mut self) -> u64 {
        self.next_mark += 1;
        self.next_mark
    }

    /// A `data` command holding `bytes`, by its exact length.
    fn data(&mut self, bytes: &[u8]) -> io::Result<()> {
        writeln!(self.out, "data {}", bytes.len())?;
        self.out.write_all(bytes)?;
        self.out.write_all(b"\n")
    }

    /// Writes a blob of `bytes`; its mark.
    fn blob(&mut self, bytes: &[u8]) -> io::Result<u64> {
        let mark = self.mark();
        writeln!(self.out, "blob\nmark :{mark}")?;
        self.data(bytes)?;
        Ok(mark)
    }

    /// Writes `commit` on `refs/heads/main` with its parents given explicitly; its mark.
    fn commit(&mut self, commit: &Commit) -> io::Result<u64> {
        let mark = self.mark();
        let (name, email) = AUTHORS[commit.author];
        let time = commit.time;
        writeln!(self.out, "commit refs/heads/main\nmark :{mark}")?;
        writeln!(self.out, "author {name} <{email}> {time} +0000")?;
        writeln!(self.out, "committer {name} <{email}> {time} +0000")?;
        self.data(commit.message.as_bytes())?;
        if let [first, rest @ ..] = commit.parents {
            writeln!(self.out, "from :{first}")?;
            for parent in rest {
                writeln!(self.out, "merge :{parent}")?;
            }
        }
        for (path, content) in &commit.files {
            match content {
                Content::Mark(blob) => writeln!(self.out, "M 100644 :{blob} {path}")?,
                Content::Inline(bytes) => {
                    writeln!(self.out, "M 100644 inline {path}")?;
                    self.data(bytes)?;
                }
            }
        }
        writeln!(self.out)?;
        Ok(mark)
    }

    /// Points ref `name` at the commit of `mark`.
    fn set_ref(&mut self, name: &str, mark: u64) -> io::Result<()> {
        writeln!(self.out, "reset {name}\nfrom :{mark}\n")
    }
}

/// Runs one `git fast-import` in `dir` and streams `write`'s output to it.
fn fast_import(
    dir: &Path,
    write: impl FnOnce(&mut Stream<BufWriter<std::process::ChildStdin>>) -> io::Result<()>,
) -> Result<()> {
    let mut child = git(dir)
        .args(["fast-import", "--quiet", "--done", "--date-format=raw"])
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|error| format!("cannot run git fast-import: {error}"))?;
    let stdin = child.stdin.take().expect("stdin is piped");
    let mut stream = Stream {
        out: BufWriter::with_capacity(1 << 20, stdin),
        next_mark: 0,
    };
    let written = write(&mut stream)
        .and_then(|()| stream.out.write_all(b"done\n"))
        .and_then(|()| stream.out.flush());
    drop(stream);
    let status = child
        .wait()
        .map_err(|error| format!("git fast-import: {error}"))?;
    if !status.success() {
        return Err(format!("git fast-import failed: {status}"));
    }
    written.map_err(|error| format!("writing to git fast-import: {error}"))
}

// ---------------------------------------------------------------- history

/// A branch open while the history is written.
struct Branch {
    /// Its name: `main`, or `feature/<topic>-<n>`.
    name: String,
    /// The mark of its last commit.
    tip: u64,
    /// Files changed on this branch since it left `main`: file index → blob mark.
    changes: BTreeMap<usize, u64>,
}

/// The path of source file `file`: `src/<module>/part_NN.rs`.
fn source_path(file: usize) -> String {
    let module = MODULES[file / FILES_PER_MODULE];
    format!("src/{module}/part_{:02}.rs", file % FILES_PER_MODULE)
}

/// Version `version` of a source file: 41 lines, a comment with its path and then 40
/// constants, of which those in a window of three chosen by the version differ from the
/// original (version 0 is the original; a window that starts at constant 38 or 39 holds
/// only two or one).
fn source_text(file: usize, version: u64) -> String {
    let changed = (version * 3 % 40) as usize;
    let mut text = format!("// {}\n", source_path(file));
    for line in 0..40 {
        let stamp = if version > 0 && (changed..changed + 3).contains(&line) {
            version
        } else {
            0
        };
        let value = hash3(file as u64, line as u64, stamp);
        writeln!(text, "pub const VALUE_{line:02}: u64 = 0x{value:016x};").unwrap();
    }
    text
}

/// The big text file. The `rewritten` version changes every second
/// original line and appends as many lines again, so its diff is 500 lines
/// removed and 1,500 added: 2,000 changed lines with an old and a new side.
fn big_text(rewritten: bool) -> String {
    let lines = if rewritten {
        2 * BIG_FILE_LINES
    } else {
        BIG_FILE_LINES
    };
    let mut text = String::with_capacity(lines * 24);
    for line in 0..lines {
        let stamp = u64::from(rewritten && line % 2 == 0);
        let value = hash3(0xb16, line as u64, stamp);
        writeln!(text, "row {line:04}: {value:016x}").unwrap();
    }
    text
}

/// Writes the history fixture into `dir`: a root commit with every file, then commits
/// spread over branches that fork and merge, the commit tagged `DIFF_TAG` halfway, and
/// the refs; then one pack and a checkout of `main`.
fn write_history(dir: &Path, options: &HistoryOptions) -> Result<()> {
    let mut rng = Rng(options.seed);
    let source_files = MODULES.len() * FILES_PER_MODULE;
    let diff_index = options.commits / 2;
    // Chance a non-merge commit starts a branch: enough to supply the merges.
    let fork_chance = (1.5 * options.merge_ratio / (1.0 - options.merge_ratio) + 0.02).min(1.0);

    fast_import(dir, |stream| {
        let mut live: Vec<Branch> = Vec::new();
        let mut dead: Vec<(String, u64)> = Vec::new();
        let mut commits: Vec<u64> = Vec::with_capacity(options.commits);
        let mut merges = 0usize;
        let mut branches_started = 0usize;
        let mut diff_commit = 0;

        for index in 0..options.commits {
            let time = START_TIME + 60 * index as u64;
            let author = rng.below(AUTHORS.len());

            if index == 0 {
                let texts: Vec<(String, String)> = (0..source_files)
                    .map(|file| (source_path(file), source_text(file, 0)))
                    .chain([(BIG_FILE.to_string(), big_text(false))])
                    .collect();
                let files = texts
                    .iter()
                    .map(|(path, text)| (path.as_str(), Content::Inline(text.as_bytes())))
                    .collect();
                let mark = stream.commit(&Commit {
                    parents: &[],
                    author,
                    time,
                    message: "Initial commit",
                    files,
                })?;
                live.push(Branch {
                    name: "main".to_string(),
                    tip: mark,
                    changes: BTreeMap::new(),
                });
                commits.push(mark);
                continue;
            }

            if index == diff_index {
                let text = big_text(true);
                let mark = stream.commit(&Commit {
                    parents: &[live[0].tip],
                    author,
                    time,
                    message: "data: regenerate big table",
                    files: vec![(BIG_FILE, Content::Inline(text.as_bytes()))],
                })?;
                live[0].tip = mark;
                diff_commit = mark;
                commits.push(mark);
                continue;
            }

            let due = merges as f64 + rng.unit() * 3.0 < options.merge_ratio * (index + 1) as f64;
            if live.len() >= 2 && due {
                // Merge a feature branch (never main) into main or another branch.
                let source = live.remove(1 + rng.below(live.len() - 1));
                let target = if rng.unit() < 0.7 {
                    0
                } else {
                    rng.below(live.len())
                };
                let message = format!("Merge branch '{}' into {}", source.name, live[target].name);
                let paths: Vec<String> = source.changes.keys().map(|&f| source_path(f)).collect();
                let files = paths
                    .iter()
                    .zip(source.changes.values())
                    .map(|(path, &blob)| (path.as_str(), Content::Mark(blob)))
                    .collect();
                let mark = stream.commit(&Commit {
                    parents: &[live[target].tip, source.tip],
                    author,
                    time,
                    message: &message,
                    files,
                })?;
                if target != 0 {
                    live[target].changes.extend(&source.changes);
                }
                live[target].tip = mark;
                dead.push((source.name, source.tip));
                merges += 1;
                commits.push(mark);
                continue;
            }

            let branch = if live.len() < options.max_live && rng.unit() < fork_chance {
                let parent = if rng.unit() < 0.8 {
                    0
                } else {
                    rng.below(live.len())
                };
                branches_started += 1;
                let topic = TOPICS[rng.below(TOPICS.len())];
                live.push(Branch {
                    name: format!("feature/{topic}-{branches_started}"),
                    tip: live[parent].tip,
                    changes: live[parent].changes.clone(),
                });
                live.len() - 1
            } else if rng.unit() < 0.35 {
                0
            } else {
                rng.below(live.len())
            };

            let changed: Vec<usize> = (0..1 + rng.below(3))
                .map(|_| rng.below(source_files))
                .collect();
            let mut files: Vec<(String, u64)> = Vec::new();
            for &file in &changed {
                let blob = stream.blob(source_text(file, index as u64).as_bytes())?;
                files.push((source_path(file), blob));
                if branch != 0 {
                    live[branch].changes.insert(file, blob);
                }
            }
            let module = MODULES[changed[0] / FILES_PER_MODULE];
            let message = format!("{module}: update values (change {index})");
            let mark = stream.commit(&Commit {
                parents: &[live[branch].tip],
                author,
                time,
                message: &message,
                files: files
                    .iter()
                    .map(|(path, blob)| (path.as_str(), Content::Mark(*blob)))
                    .collect(),
            })?;
            live[branch].tip = mark;
            commits.push(mark);
        }

        // Refs: every live branch, the diff tag, then stale merged branches
        // and release tags up to the requested total.
        for branch in &live {
            stream.set_ref(&format!("refs/heads/{}", branch.name), branch.tip)?;
        }
        stream.set_ref(&format!("refs/tags/{DIFF_TAG}"), diff_commit)?;
        let remaining = options.refs - live.len() - 1;
        let stale = (remaining / 4).min(dead.len());
        for index in rng.sample(dead.len(), stale) {
            let (name, tip) = &dead[index];
            stream.set_ref(&format!("refs/heads/{name}"), *tip)?;
        }
        for (number, index) in rng
            .sample(commits.len(), remaining - stale)
            .into_iter()
            .enumerate()
        {
            let name = format!("refs/tags/v{}.{}.0", number / 50 + 1, number % 50);
            stream.set_ref(&name, commits[index])?;
        }
        Ok(())
    })?;
    // One tidy pack, as a fresh clone has; no commit-graph, which a clone
    // also lacks.
    run_git(dir, &["repack", "-a", "-d", "--quiet"])?;
    run_git(dir, &["prune", "--expire=now"])?;
    run_git(dir, &["reset", "--hard", "--quiet"])?;
    Ok(())
}

// ---------------------------------------------------------------- tree

/// The file name extensions of the tree fixture, picked at random.
const EXTENSIONS: [&str; 5] = ["rs", "ts", "md", "json", "txt"];

/// One commit of `--files` files spread over directories up to `--depth`
/// deep, checked out, with `--modified` files then changed on disk.
fn write_tree(dir: &Path, options: &TreeOptions) -> Result<()> {
    let mut rng = Rng(options.seed);
    let mut paths = Vec::with_capacity(options.files);
    for file in 0..options.files {
        // The first file is always at full depth, so the depth is exact.
        let levels = if file == 0 {
            options.depth
        } else {
            1 + rng.below(options.depth)
        };
        let mut path = String::new();
        for level in 0..levels {
            write!(path, "d{level}_{}/", rng.below(5)).unwrap();
        }
        let extension = EXTENSIONS[rng.below(EXTENSIONS.len())];
        write!(path, "file_{file:05}.{extension}").unwrap();
        paths.push(path);
    }

    fast_import(dir, |stream| {
        let texts: Vec<String> = paths
            .iter()
            .enumerate()
            .map(|(file, path)| tree_text(file, path))
            .collect();
        let files = paths
            .iter()
            .zip(&texts)
            .map(|(path, text)| (path.as_str(), Content::Inline(text.as_bytes())))
            .collect();
        let mark = stream.commit(&Commit {
            parents: &[],
            author: 0,
            time: START_TIME,
            message: "Add tree fixture",
            files,
        })?;
        stream.set_ref("refs/heads/main", mark)
    })?;
    run_git(dir, &["reset", "--hard", "--quiet"])?;

    for file in rng.sample(options.files, options.modified) {
        let path = dir.join(&paths[file]);
        let mut text = tree_text(file, &paths[file]);
        text.push_str("modified by memegit-fixtures\n");
        std::fs::write(&path, text).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    Ok(())
}

/// The content of tree file `file`: its path, then eight fixed lines.
fn tree_text(file: usize, path: &str) -> String {
    let mut text = format!("{path}\n");
    for line in 0..8 {
        writeln!(text, "{line}: {:016x}", hash3(0x7ee, file as u64, line)).unwrap();
    }
    text
}
