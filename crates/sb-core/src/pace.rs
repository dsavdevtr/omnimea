//! How much the app may do now: all of it with its window in front, less with another window in
//! front, next to nothing out of sight (a phone's battery, a laptop's fan). The window says which
//! (`set`); what repeats or streams goes by it.

use std::sync::LazyLock;
use std::time::{Duration, Instant};
use tokio::sync::watch;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Pace {
    #[default]
    Active,
    /// Another window has the focus; ours may be in sight.
    Aside,
    /// Minimized, or another app on the phone's screen.
    Hidden,
}

static NOW: LazyLock<watch::Sender<Pace>> = LazyLock::new(|| watch::Sender::new(Pace::Active));
/// The connections' pings fall on the same ticks counted from here: one wake of the radio for all.
static START: LazyLock<Instant> = LazyLock::new(Instant::now);

pub fn set(p: Pace) {
    NOW.send_if_modified(|now| std::mem::replace(now, p) != p);
}

pub fn watch() -> watch::Receiver<Pace> {
    NOW.subscribe()
}

impl Pace {
    /// An agent's text and steps go to the window together, at most this often. Out of sight below
    /// the 8 s of quiet that end an agent's own work there (`OWN_WORK_QUIET_MS`).
    pub fn chunks(self) -> Duration {
        Duration::from_millis(match self {
            Pace::Active => 100,
            Pace::Aside => 400,
            Pace::Hidden => 5000,
        })
    }

    /// A terminal's output likewise; at once while it may be watched.
    pub fn output(self) -> Duration {
        Duration::from_millis(if self == Pace::Hidden { 1000 } else { 0 })
    }

    /// How long a connection may be silent before it is asked whether it is alive.
    pub fn ping(self) -> Duration {
        Duration::from_secs(match self {
            Pace::Active => 15,
            Pace::Aside => 30,
            Pace::Hidden => 120,
        })
    }
}

/// The time to the next common tick of `every`.
pub fn to_tick(every: Duration) -> Duration {
    let ms = every.as_millis().max(1);
    let left = ms - START.elapsed().as_millis() % ms;
    Duration::from_millis(u64::try_from(left).unwrap_or(1000))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_are_common() {
        for s in [1, 15, 120] {
            let left = to_tick(Duration::from_secs(s));
            assert!(left > Duration::ZERO && left <= Duration::from_secs(s));
        }
        let at = |every| START.elapsed() + to_tick(every);
        let (a, b) = (at(Duration::from_secs(120)), at(Duration::from_secs(120)));
        assert!(a.abs_diff(b) < Duration::from_millis(50));
    }
}
