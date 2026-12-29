//! Record model helpers (docs/records.md).

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Live records as returned by `Vault::records`: id -> field -> value.
pub type Records = BTreeMap<String, BTreeMap<String, Value>>;

/// Fields a group passes down to its hosts and subgroups.
pub const INHERITED: [&str; 5] = ["user", "identity", "key", "jump", "theme"];

/// Fields of record `id` with inherited values from its group chain filled in.
/// Null means "not set"; a cycle or a reference to a missing group ends the chain.
pub fn effective(records: &Records, id: &str) -> BTreeMap<String, Value> {
    let Some(rec) = records.get(id) else { return BTreeMap::new() };
    let mut out: BTreeMap<String, Value> =
        rec.iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.clone(), v.clone())).collect();
    let mut seen = BTreeSet::from([id]);
    let mut parent = rec.get("group");
    while let Some(Value::String(gid)) = parent {
        let Some(group) = records.get(gid).filter(|g| g.get("kind").and_then(Value::as_str) == Some("group")) else {
            break;
        };
        if !seen.insert(gid) {
            break;
        }
        for f in INHERITED {
            if let Some(v) = group.get(f).filter(|v| !v.is_null()) {
                out.entry(f.to_string()).or_insert_with(|| v.clone());
            }
        }
        parent = group.get("group");
    }
    out
}

/// Id of the first live record of `kind` whose `name` is `name`.
pub fn find(records: &Records, kind: &str, name: &str) -> Option<String> {
    records
        .iter()
        .find(|(_, r)| {
            r.get("kind").and_then(Value::as_str) == Some(kind) && r.get("name").and_then(Value::as_str) == Some(name)
        })
        .map(|(id, _)| id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rec(fields: Value) -> BTreeMap<String, Value> {
        serde_json::from_value(fields).unwrap()
    }

    #[test]
    fn inheritance_nearest_group_wins_and_host_overrides() {
        let records: Records = BTreeMap::from([
            ("top".into(), rec(json!({"kind": "group", "user": "root", "theme": "nord", "key": "k1"}))),
            ("mid".into(), rec(json!({"kind": "group", "group": "top", "user": "admin", "key": null}))),
            ("h".into(), rec(json!({"kind": "host", "group": "mid", "address": "192.0.2.1", "theme": "dracula"}))),
        ]);
        let e = effective(&records, "h");
        assert_eq!(e["user"], json!("admin")); // nearest group
        assert_eq!(e["theme"], json!("dracula")); // host's own
        assert_eq!(e["key"], json!("k1")); // null in mid means "not set"
        assert_eq!(e["address"], json!("192.0.2.1"));
        assert!(!e.contains_key("group") || e["group"] == json!("mid"));
    }

    #[test]
    fn group_cycle_and_missing_parent_stop() {
        let records: Records = BTreeMap::from([
            ("a".into(), rec(json!({"kind": "group", "group": "b", "user": "ua"}))),
            ("b".into(), rec(json!({"kind": "group", "group": "a", "theme": "tb"}))),
            ("h".into(), rec(json!({"kind": "host", "group": "a"}))),
            ("orphan".into(), rec(json!({"kind": "host", "group": "gone"}))),
        ]);
        let e = effective(&records, "h");
        assert_eq!((e["user"].clone(), e["theme"].clone()), (json!("ua"), json!("tb")));
        assert_eq!(effective(&records, "orphan").len(), 2);
        assert!(effective(&records, "nope").is_empty());
        assert_eq!(find(&records, "group", "x"), None);
    }
}
