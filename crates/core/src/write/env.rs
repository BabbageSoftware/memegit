//! The environment `git` children start from: the user's login-shell environment,
//! looked up once in the background, or the inherited one if that fails (§7.2).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;

use crate::platform;

/// How long the login shell may take before memegit uses the inherited environment.
pub const LOOKUP_TIMEOUT: Duration = Duration::from_secs(5);

/// Variables that describe the lookup shell's own session, not the user's setup.
const SHELL_SESSION_VARS: [&str; 4] = ["PWD", "OLDPWD", "SHLVL", "_"];

/// The environment for `git` children, available once the lookup has finished.
/// Cheap to clone; every clone sees the same result.
#[derive(Clone)]
pub struct EnvSource {
    rx: watch::Receiver<Option<Resolved>>,
}

#[derive(Clone)]
struct Resolved {
    env: Arc<HashMap<String, String>>,
    /// Why the inherited environment is used, if it is.
    fallback: Option<String>,
}

impl EnvSource {
    /// Begins asking the user's login shell for its environment, on a thread of its
    /// own; gives up after [`LOOKUP_TIMEOUT`].
    pub fn start() -> EnvSource {
        Self::spawn(|| platform::login_shell_env(LOOKUP_TIMEOUT))
    }

    /// [`EnvSource::start`] with a given shell and time limit.
    pub fn from_shell(shell: impl Into<PathBuf>, timeout: Duration) -> EnvSource {
        let shell = shell.into();
        Self::spawn(move || platform::login_shell_env_from(&shell, timeout))
    }

    /// An environment known up front; no shell is asked.
    pub fn fixed(env: HashMap<String, String>) -> EnvSource {
        let (_tx, rx) = watch::channel(Some(Resolved {
            env: Arc::new(env),
            fallback: None,
        }));
        EnvSource { rx }
    }

    /// Waits for the lookup. If it failed or the lookup thread was lost, the
    /// environment memegit was started with.
    pub async fn get(&self) -> Arc<HashMap<String, String>> {
        let mut rx = self.rx.clone();
        match rx.wait_for(Option::is_some).await {
            Ok(resolved) => resolved.as_ref().map(|r| r.env.clone()).unwrap_or_default(),
            Err(_) => Arc::new(inherited()),
        }
    }

    /// [`EnvSource::get`] for a thread that may block, never an async task: waits for the
    /// lookup by checking every 10 ms.
    pub fn get_blocking(&self) -> Arc<HashMap<String, String>> {
        let mut rx = self.rx.clone();
        loop {
            // Closed first, then the value: a lookup that sent its answer and ended between
            // the two looks is still seen (B133).
            let closed = rx.has_changed().is_err();
            if let Some(resolved) = rx.borrow_and_update().as_ref() {
                return resolved.env.clone();
            }
            if closed {
                return Arc::new(inherited());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// True once the lookup has ended in falling back to the inherited environment.
    pub fn fell_back(&self) -> bool {
        self.fallback_reason().is_some()
    }

    /// Why the inherited environment is used; `None` while the lookup runs or when
    /// it succeeded.
    pub fn fallback_reason(&self) -> Option<String> {
        if self.rx.has_changed().is_err() && self.rx.borrow().is_none() {
            return Some("the lookup stopped before it finished".into());
        }
        self.rx.borrow().as_ref().and_then(|r| r.fallback.clone())
    }

    fn spawn(
        lookup: impl FnOnce() -> crate::Result<HashMap<String, String>> + Send + 'static,
    ) -> EnvSource {
        let (tx, rx) = watch::channel(None);
        let thread = std::thread::Builder::new()
            .name("memegit-shell-env".into())
            .spawn(move || {
                let resolved = match lookup() {
                    Ok(mut env) => {
                        for var in SHELL_SESSION_VARS {
                            env.remove(var);
                        }
                        Resolved {
                            env: Arc::new(env),
                            fallback: None,
                        }
                    }
                    Err(e) => Resolved {
                        env: Arc::new(inherited()),
                        fallback: Some(e.message),
                    },
                };
                let _ = tx.send(Some(resolved));
            });
        // Without a thread the sender is dropped, and `get` falls back at once.
        drop(thread);
        EnvSource { rx }
    }
}

/// The environment this process was started with; entries that are not valid
/// UTF-8 are left out.
fn inherited() -> HashMap<String, String> {
    std::env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// B133: an answer sent just before the lookup ended is used, never the inherited
    /// environment, however the blocking wait interleaves with it.
    #[test]
    fn get_blocking_sees_an_answer_sent_as_the_lookup_ends() {
        for _ in 0..50 {
            let (tx, rx) = watch::channel(None);
            let source = EnvSource { rx };
            let lookup = std::thread::spawn(move || {
                let env = HashMap::from([("B133".to_string(), "1".to_string())]);
                let _ = tx.send(Some(Resolved {
                    env: Arc::new(env),
                    fallback: None,
                }));
            });
            let env = source.get_blocking();
            lookup.join().unwrap();
            assert_eq!(env.get("B133").map(String::as_str), Some("1"));
        }
    }
}
