//! Three-way reconciliation of GUI edits with writes by other processes.
//! Compare persisted fields, not entire task snapshots. A conflicting field
//! never wins by timing. Keep the GUI edit in memory until the user resolves it.
use super::AppData;
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};

const CONFLICT: &str = "Concurrent edit to the same data";
type Result<T> = std::result::Result<T, &'static str>;

pub(super) fn reconcile(base: &AppData, local: &AppData, disk: &AppData) -> Result<AppData> {
    if base == disk {
        return Ok(local.clone());
    }
    if base == local {
        return Ok(disk.clone());
    }
    let encode = |data| serde_json::to_value(data).map_err(|_| CONFLICT);
    let merged = merge("", &encode(base)?, &encode(local)?, &encode(disk)?)?;
    let result: AppData = serde_json::from_value(merged).map_err(|_| CONFLICT)?;
    // Two independent next-pass creations must never fork a series.
    let mut passes = HashSet::new();
    for m in &result.missions {
        if !passes.insert((m.group_key(), m.effective_pass_number())) {
            return Err(CONFLICT);
        }
        if m.repo_id.is_some_and(|id| {
            !result.repos.iter().any(|r| r.id == id) && base.repos.iter().any(|r| r.id == id)
        }) || m.playbook_id.is_some_and(|id| {
            !result.playbooks.iter().any(|p| p.id == id)
                && base.playbooks.iter().any(|p| p.id == id)
        }) {
            return Err(CONFLICT);
        }
    }
    Ok(result)
}

fn merge(field: &str, base: &Value, local: &Value, disk: &Value) -> Result<Value> {
    if local == base {
        return Ok(disk.clone());
    }
    if disk == base || local == disk {
        return Ok(local.clone());
    }
    match (base, local, disk) {
        (Value::Object(b), Value::Object(l), Value::Object(d)) => {
            let mut result = Map::new();
            for key in b
                .keys()
                .chain(l.keys())
                .chain(d.keys())
                .collect::<HashSet<_>>()
            {
                let value = merge(key, &base[key], &local[key], &disk[key])?;
                // Serde omits default fields, including empty vectors.
                if !value.is_null() || (l.contains_key(key) && d.contains_key(key)) {
                    result.insert(key.clone(), value);
                }
            }
            Ok(Value::Object(result))
        }
        (Value::Array(b), Value::Array(l), Value::Array(d))
            if matches!(field, "missions" | "repos" | "playbooks" | "reports") =>
        {
            merge_records(b, l, d)
        }
        _ => Err(CONFLICT),
    }
}

fn merge_records(base: &[Value], local: &[Value], disk: &[Value]) -> Result<Value> {
    fn index(rows: &[Value]) -> Result<(Vec<&str>, HashMap<&str, &Value>)> {
        let mut order = Vec::new();
        let mut records = HashMap::new();
        for row in rows {
            let id = row["id"].as_str().ok_or(CONFLICT)?;
            order.push(id);
            if records.insert(id, row).is_some() {
                return Err(CONFLICT);
            }
        }
        Ok((order, records))
    }
    let (b, old) = index(base)?;
    let (l, mine) = index(local)?;
    let (d, theirs) = index(disk)?;
    let mut order = if l == b || d == l {
        d.clone()
    } else if d == b {
        l.clone()
    } else if l.starts_with(&b) && d.starts_with(&b) {
        let mut ids = d.clone();
        ids.extend(l.iter().filter(|id| !theirs.contains_key(**id)));
        ids
    } else {
        return Err(CONFLICT);
    };
    for id in b {
        if !mine.contains_key(id) && theirs.get(id).is_some_and(|row| *row != old[id])
            || !theirs.contains_key(id) && mine.get(id).is_some_and(|row| *row != old[id])
        {
            return Err(CONFLICT);
        }
    }
    let mut rows = Vec::with_capacity(order.len());
    for id in order.drain(..) {
        let get = |map: &HashMap<&str, &Value>| map.get(id).copied().cloned().unwrap_or_default();
        rows.push(merge("", &get(&old), &get(&mine), &get(&theirs))?);
    }
    Ok(Value::Array(rows))
}
