//! Lookups in `projection.ir.json`: which projected member a vtable slot is,
//! its kind, managed type and enum values, so the probe can pick meaningful
//! values and the reports can name the Avalonia member behind a slot.

use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

pub struct Ir {
    /// By short interface name (`IAvnButton`).
    types: HashMap<String, Value>,
    /// By full name (`Avalonia.Host.Com.IAvnButton`) to short name.
    full_to_short: HashMap<String, String>,
    /// By managed full name (`Avalonia.Controls.ClickMode`).
    enums: HashMap<String, Value>,
    /// By statics interface short name.
    attached: HashMap<String, Vec<Value>>,
}

/// A projected member a slot belongs to.
pub struct Member<'a> {
    /// The interface that declares it (`IAvnControl` for `Opacity`).
    pub declared_by: String,
    pub json: &'a Value,
    /// `property`, `method`, `event` or `attached`.
    pub what: &'static str,
}

/// `IsHitTestVisible` -> `is_hit_test_visible`, as the ABI names slots.
pub fn snake(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            let prev = chars[i - 1];
            let next_lower = chars.get(i + 1).is_some_and(|n| n.is_ascii_lowercase());
            if prev.is_ascii_lowercase()
                || prev.is_ascii_digit()
                || (prev.is_ascii_uppercase() && next_lower)
            {
                out.push('_');
            }
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

fn short(full: &str) -> &str {
    full.rsplit('.').next().unwrap_or(full)
}

impl Ir {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let json: Value =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut types = HashMap::new();
        let mut full_to_short = HashMap::new();
        for t in json["types"].as_array().into_iter().flatten() {
            let name = t["name"].as_str().unwrap_or_default().to_string();
            if let Some(full) = t["fullName"].as_str() {
                full_to_short.insert(full.to_string(), name.clone());
            }
            types.insert(name, t.clone());
        }
        let mut enums = HashMap::new();
        for e in json["enums"].as_array().into_iter().flatten() {
            if let Some(full) = e["fullName"].as_str() {
                enums.insert(full.to_string(), e.clone());
            }
        }
        let mut attached: HashMap<String, Vec<Value>> = HashMap::new();
        for a in json["attachedProperties"].as_array().into_iter().flatten() {
            let statics = short(a["staticsInterfaceName"].as_str().unwrap_or_default());
            attached
                .entry(statics.to_string())
                .or_default()
                .push(a.clone());
        }
        Ok(Ir {
            types,
            full_to_short,
            enums,
            attached,
        })
    }

    /// The interface and its bases, most derived first.
    pub fn chain(&self, iface: &str) -> Vec<&Value> {
        let mut out = Vec::new();
        let mut current = self.types.get(iface);
        while let Some(t) = current {
            out.push(t);
            current = t["baseFullName"]
                .as_str()
                .and_then(|b| self.full_to_short.get(b))
                .and_then(|s| self.types.get(s));
        }
        out
    }

    pub fn iid(&self, iface: &str) -> Option<&str> {
        self.types.get(iface)?["iid"].as_str()
    }

    pub fn class_names(&self) -> impl Iterator<Item = &String> {
        self.types.keys()
    }

    pub fn enum_of(&self, managed: &str) -> Option<&Value> {
        self.enums.get(managed)
    }

    /// The projected member behind slot `slot` of `iface`.
    pub fn member(&self, iface: &str, slot: &str) -> Option<Member<'_>> {
        let stem = slot
            .strip_prefix("get_")
            .or_else(|| slot.strip_prefix("set_"))
            .or_else(|| slot.strip_prefix("advise_"))
            .or_else(|| slot.strip_prefix("unadvise_"));
        if let Some(list) = self.attached.get(iface) {
            let stem = stem.unwrap_or(slot);
            return list
                .iter()
                .find(|a| snake(a["name"].as_str().unwrap_or_default()) == stem)
                .map(|json| Member {
                    declared_by: iface.to_string(),
                    json,
                    what: "attached",
                });
        }
        for t in self.chain(iface) {
            let declared_by = t["name"].as_str().unwrap_or_default().to_string();
            if let Some(stem) = stem {
                let is_event = slot.starts_with("advise_") || slot.starts_with("unadvise_");
                let (list, what) = if is_event {
                    ("events", "event")
                } else {
                    ("properties", "property")
                };
                if let Some(json) = t[list]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|p| snake(p["name"].as_str().unwrap_or_default()) == stem)
                {
                    return Some(Member {
                        declared_by,
                        json,
                        what,
                    });
                }
            }
            if let Some(json) = t["methods"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|m| snake(m["name"].as_str().unwrap_or_default()) == slot)
            {
                return Some(Member {
                    declared_by,
                    json,
                    what: "method",
                });
            }
        }
        None
    }

    /// `Avalonia.Controls.Button` for `IAvnButton`.
    pub fn managed(&self, iface: &str) -> Option<&str> {
        self.types.get(iface)?["managedFullName"].as_str()
    }
}
