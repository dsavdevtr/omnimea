//! How hard a master password is to guess. Argon2id slows each guess, but whoever has a copy of the
//! vault file guesses offline, as fast as their hardware goes: a password from a list of common ones
//! falls in seconds whatever the cost of a guess.

use serde::Serialize;

/// Guesses a second taken for the time shown: a few modern graphics cards on Argon2id with 64 MiB
/// and 3 passes. An estimate on the attacker's side, not a promise.
const GUESSES_PER_SECOND: f64 = 10_000.0;
/// Below this a password is refused: hours at that speed.
const WEAK: f64 = 1e8;
/// From this on it is called strong: years at that speed.
const STRONG: f64 = 1e12;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Weak,
    Fair,
    Strong,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Strength {
    pub level: Level,
    /// Half the guesses needed, at `GUESSES_PER_SECOND`.
    pub seconds: f64,
}

/// A Russian word typed on the Latin layout and back: «пароль» is `gfhjkm`, a common password too.
fn other_layout(password: &str) -> Option<String> {
    const RU: &str = "йцукенгшщзхъфывапролджэячсмитьбюё";
    const EN: &str = "qwertyuiop[]asdfghjkl;'zxcvbnm,.`";
    let swap = |c: char| RU.chars().position(|r| r == c).and_then(|i| EN.chars().nth(i));
    let out: String = password.to_lowercase().chars().map(|c| swap(c).unwrap_or(c)).collect();
    (out != password.to_lowercase()).then_some(out)
}

fn guesses(password: &str) -> f64 {
    // Long ones are strong by what their beginning holds; the estimate slows down with length.
    let head: String = password.chars().take(64).collect();
    let of = |p: &str| zxcvbn::zxcvbn(p, &["omnimea", "shellbridge"]).guesses_log10();
    let log10 = other_layout(&head).map_or_else(|| of(&head), |o| of(&head).min(of(&o)));
    10f64.powf(log10.clamp(0.0, 60.0))
}

/// `strong_kdf`: the vault's key is derived with `Kdf::strong`, each guess that much dearer.
pub fn strength(password: &str, strong_kdf: bool) -> Strength {
    let guesses = guesses(password);
    let level = match guesses {
        g if g < WEAK || password.chars().count() < 8 => Level::Weak,
        g if g < STRONG => Level::Fair,
        _ => Level::Strong,
    };
    let cost = if strong_kdf { sbvault::Kdf::strong().relative_cost() } else { 1.0 };
    Strength { level, seconds: guesses / 2.0 / GUESSES_PER_SECOND * cost }
}

/// Whether `password` may lock a vault: 8 characters, and not one guessed in hours. With a key file
/// it is not guessable without that file, so only the length is asked.
pub fn check(password: &str, keyfile: bool) -> Result<(), &'static str> {
    if password.chars().count() < 8 {
        return Err("the password needs at least 8 characters");
    }
    if !keyfile && strength(password, false).level == Level::Weak {
        return Err("the password is too easy to guess: use several unrelated words or a longer one");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_passwords_are_refused() {
        for p in ["password1", "Password123!", "omnimea2026", "qwerty2026", "пароль123", "ghbdtnghbdtn", "short"]
        {
            assert!(check(p, false).is_err(), "{p}");
        }
        assert!(check("password1", true).is_ok(), "a key file is what protects then");
        assert!(check("short", true).is_err());
        for p in ["long enough password", "tR7!pLz9qW", "зелёный трактор читает газету"] {
            assert!(check(p, false).is_ok(), "{p}");
        }
    }

    #[test]
    fn a_suggested_passphrase_is_strong() {
        let p = sbvault::passphrase();
        assert_eq!(p.split('-').count(), 6);
        assert_eq!(strength(&p, false).level, Level::Strong);
        assert_ne!(*p, *sbvault::passphrase());
        assert!(strength(&p, true).seconds > 5.0 * strength(&p, false).seconds);
    }
}
