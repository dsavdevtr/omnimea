//! The connection log: the steps of the last connections to each host (resolving, TCP, the
//! server's key, sign-in), for the user to see why one does not work. Kept in memory only, cleared
//! when the vault locks; no secrets in it (addresses, fingerprints, method names, errors).

use sb_core::ssh::Step;
use std::collections::{HashMap, VecDeque};
use std::sync::{LazyLock, Mutex};

/// Steps kept per host: a few attempts.
const KEEP: usize = 300;

static LOGS: LazyLock<Mutex<HashMap<String, VecDeque<Step>>>> = LazyLock::new(Mutex::default);

fn logs() -> std::sync::MutexGuard<'static, HashMap<String, VecDeque<Step>>> {
    LOGS.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn push(host_id: &str, step: Step) {
    let mut logs = logs();
    let log = logs.entry(host_id.to_string()).or_default();
    if log.len() >= KEEP {
        log.pop_front();
    }
    log.push_back(step);
}

/// The host's steps, oldest first.
pub fn get(host_id: &str) -> Vec<Step> {
    logs().get(host_id).map(|l| l.iter().cloned().collect()).unwrap_or_default()
}

pub fn clear() {
    logs().clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_last_steps_per_host() {
        let step = |n: usize| Step { at: n as u64, host: "h".into(), step: "tcp", detail: n.to_string() };
        for n in 0..KEEP + 5 {
            push("log-test", step(n));
        }
        let got = get("log-test");
        assert_eq!(got.len(), KEEP);
        assert_eq!(got[0].detail, "5");
        assert!(get("log-test-other").is_empty());
    }
}
