//! Mergeable state: HLC timestamps and per-field LWW with short history (spec sections 5–6).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt;

/// Hybrid logical clock stamp. Field order gives the spec's total order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Hlc {
    pub ms: u64,
    pub ctr: u32,
    pub dev: u64,
}

const MAX_MS: u64 = (1 << 48) - 1; // 12 hex digits

impl Hlc {
    /// Next stamp of device `dev`, later than `last` (everything seen so far).
    pub fn next(last: Hlc, dev: u64, wall_ms: u64) -> Hlc {
        if wall_ms > last.ms {
            return Hlc { ms: wall_ms.min(MAX_MS), ctr: 0, dev };
        }
        match last.ctr.checked_add(1) {
            Some(ctr) => Hlc { ms: last.ms, ctr, dev },
            // shortcut: a stamp at MAX_MS (year 10889 or a hostile file) stops advancing; revisit with rekey.
            None => Hlc { ms: (last.ms + 1).min(MAX_MS), ctr: 0, dev },
        }
    }
}

impl fmt::Display for Hlc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:012x}-{:08x}-{:016x}", self.ms, self.ctr, self.dev)
    }
}

impl From<Hlc> for String {
    fn from(h: Hlc) -> String {
        h.to_string()
    }
}

impl TryFrom<String> for Hlc {
    type Error = String;
    fn try_from(s: String) -> Result<Hlc, String> {
        let part =
            |r: std::ops::Range<usize>| s.get(r).filter(|p| p.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')));
        // `get`, not indexing: the text comes from an unauthenticated header and may be non-ASCII.
        let parsed = (s.len() == 38 && s.get(12..13) == Some("-") && s.get(21..22) == Some("-"))
            .then(|| {
                Some(Hlc {
                    ms: u64::from_str_radix(part(0..12)?, 16).ok()?,
                    ctr: u32::from_str_radix(part(13..21)?, 16).ok()?,
                    dev: u64::from_str_radix(part(22..38)?, 16).ok()?,
                })
            })
            .flatten();
        parsed.ok_or_else(|| format!("bad HLC stamp {s:?}"))
    }
}

/// One element of the state: field `f` of record `r` set to `v` at time `t`.
// Values are plain serde_json::Value: their copies are wiped when freed by `WipeOnFree`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub r: String,
    pub f: String,
    pub t: Hlc,
    pub v: Value,
}

impl Entry {
    pub fn is_valid(&self) -> bool {
        (1..=64).contains(&self.r.len()) && (1..=128).contains(&self.f.len())
    }
    fn is_tombstone(&self) -> bool {
        self.f == "deleted" && self.v == Value::Bool(true)
    }
}

/// Elements kept per (record, field): the value and 3 previous ones.
pub const KEEP: usize = 4;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// record id -> field -> elements, newest first.
    records: BTreeMap<String, BTreeMap<String, Vec<(Hlc, Value)>>>,
}

impl State {
    /// Merge one element. Union + retention rule, so order of inserts does not matter.
    pub fn insert(&mut self, e: Entry) {
        let rec = self.records.entry(e.r.clone()).or_default();
        let dead = is_dead(rec);
        if e.is_tombstone() {
            // A deleted record shrinks to its newest tombstone (spec section 6).
            if !dead || rec["deleted"][0].0 < e.t {
                *rec = BTreeMap::from([(e.f, vec![(e.t, e.v)])]);
            }
            return;
        }
        if dead {
            return;
        }
        let list = rec.entry(e.f).or_default();
        list.push((e.t, e.v));
        // Equal stamps only come from a faulty client: keep the larger JSON text deterministically.
        list.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.to_string().cmp(&a.1.to_string())));
        list.dedup_by_key(|x| x.0);
        list.truncate(KEEP);
    }

    pub fn entries(&self) -> impl Iterator<Item = Entry> + '_ {
        self.records.iter().flat_map(|(r, fields)| {
            fields.iter().flat_map(move |(f, list)| {
                list.iter().map(move |(t, v)| Entry { r: r.clone(), f: f.clone(), t: *t, v: v.clone() })
            })
        })
    }

    /// Current value of a field of a record.
    pub fn current(&self, id: &str, field: &str) -> Option<&Value> {
        self.records.get(id)?.get(field)?.first().map(|(_, v)| v)
    }

    pub fn is_live(&self, id: &str) -> bool {
        self.records.get(id).is_some_and(|rec| !is_dead(rec))
    }

    /// Current value of every field of every live record.
    pub fn records(&self) -> BTreeMap<String, BTreeMap<String, Value>> {
        self.records
            .iter()
            .filter(|(_, rec)| !is_dead(rec))
            .map(|(r, rec)| (r.clone(), rec.iter().map(|(f, l)| (f.clone(), l[0].1.clone())).collect()))
            .collect()
    }

    /// Value and previous values of a field, newest first.
    pub fn history(&self, id: &str, field: &str) -> &[(Hlc, Value)] {
        self.records.get(id).and_then(|r| r.get(field)).map_or(&[], |l| l.as_slice())
    }
}

fn is_dead(rec: &BTreeMap<String, Vec<(Hlc, Value)>>) -> bool {
    rec.get("deleted").is_some_and(|l| l.iter().any(|(_, v)| *v == Value::Bool(true)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn e(r: &str, f: &str, ms: u64, dev: u64, v: Value) -> Entry {
        Entry { r: r.into(), f: f.into(), t: Hlc { ms, ctr: 0, dev }, v }
    }

    #[test]
    fn hlc_text_form() {
        let h = Hlc { ms: 0x193a0f5e2c1, ctr: 7, dev: 0x9f86d081884c7d65 };
        assert_eq!(h.to_string(), "0193a0f5e2c1-00000007-9f86d081884c7d65");
        assert_eq!(Hlc::try_from(h.to_string()).unwrap(), h);
        assert!(Hlc::try_from("0193a0f5e2c1-0000000+-9f86d081884c7d65".to_string()).is_err());
        assert!(Hlc::try_from("0193A0F5E2C1-00000007-9f86d081884c7d65".to_string()).is_err());
        assert!(Hlc::try_from("short".to_string()).is_err());
        // String order equals tuple order.
        let a = Hlc { ms: 5, ctr: 0xffff_ffff, dev: 9 };
        let b = Hlc { ms: 6, ctr: 0, dev: 1 };
        assert!(a < b && a.to_string() < b.to_string());
    }

    #[test]
    fn hlc_next_is_monotonic() {
        let last = Hlc { ms: 1000, ctr: 3, dev: 2 };
        assert_eq!(Hlc::next(last, 1, 900), Hlc { ms: 1000, ctr: 4, dev: 1 }); // clock behind
        assert_eq!(Hlc::next(last, 1, 2000), Hlc { ms: 2000, ctr: 0, dev: 1 });
        let full = Hlc { ms: 1000, ctr: u32::MAX, dev: 2 };
        assert!(Hlc::next(full, 1, 0) > full);
    }

    #[test]
    fn lww_with_history_and_tie_break() {
        let mut s = State::default();
        for i in 1..=6 {
            s.insert(e("h", "name", i, 1, json!(format!("v{i}"))));
        }
        s.insert(e("h", "name", 3, 1, json!("v3"))); // duplicate is a no-op
        let h: Vec<_> = s.history("h", "name").iter().map(|x| x.1.clone()).collect();
        assert_eq!(h, vec![json!("v6"), json!("v5"), json!("v4"), json!("v3")]);
        // Same stamp, different values: larger JSON text wins regardless of order.
        let (mut a, mut b) = (State::default(), State::default());
        a.insert(e("x", "f", 1, 1, json!("a")));
        a.insert(e("x", "f", 1, 1, json!("b")));
        b.insert(e("x", "f", 1, 1, json!("b")));
        b.insert(e("x", "f", 1, 1, json!("a")));
        assert_eq!(a, b);
        assert_eq!(a.records()["x"]["f"], json!("b"));
    }

    #[test]
    fn delete_is_final_and_purges_history() {
        let mut s = State::default();
        s.insert(e("h", "password", 1, 1, json!("secret")));
        s.insert(e("h", "deleted", 2, 1, json!(true)));
        s.insert(e("h", "password", 3, 2, json!("late edit"))); // concurrent edit after delete
        s.insert(e("h", "deleted", 4, 2, json!(false)));
        assert!(!s.is_live("h"));
        assert!(s.records().is_empty());
        assert_eq!(s.entries().count(), 1);
        assert!(!s.entries().any(|x| x.v == json!("secret")));
    }

    /// Tiny deterministic PRNG so the test needs no extra crate.
    fn rng(seed: &mut u64) -> u64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *seed
    }

    #[test]
    fn merge_is_order_independent() {
        let mut seed = 0x2545_f491_4f6c_dd1d;
        for _ in 0..200 {
            let mut ops: Vec<Entry> = (0..40)
                .map(|_| {
                    let r = format!("r{}", rng(&mut seed) % 3);
                    let f = ["name", "port", "deleted"][(rng(&mut seed) % 7).min(2) as usize];
                    let v = if f == "deleted" {
                        json!(rng(&mut seed).is_multiple_of(2))
                    } else {
                        json!(rng(&mut seed) % 5)
                    };
                    e(&r, f, rng(&mut seed) % 20, rng(&mut seed) % 3, v)
                })
                .collect();
            let mut forward = State::default();
            ops.iter().cloned().for_each(|x| forward.insert(x));
            // Shuffle, and merge via two partial states like two devices would.
            for i in (1..ops.len()).rev() {
                ops.swap(i, (rng(&mut seed) % (i as u64 + 1)) as usize);
            }
            let (mut a, mut b) = (State::default(), State::default());
            for (i, x) in ops.iter().enumerate() {
                if i % 2 == 0 { a.insert(x.clone()) } else { b.insert(x.clone()) }
            }
            b.entries().collect::<Vec<_>>().into_iter().for_each(|x| a.insert(x));
            assert_eq!(a, forward);
            // Idempotent.
            forward.entries().collect::<Vec<_>>().into_iter().for_each(|x| a.insert(x));
            assert_eq!(a, forward);
        }
    }
}
