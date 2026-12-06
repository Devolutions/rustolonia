//! Compares two probe results (a reference host, normally .NET, and a
//! candidate, normally Rust) and summarises Rust host coverage logs.

use crate::ir::Ir;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

pub struct Options {
    pub types: Vec<String>,
    pub categories: Vec<String>,
    pub limit: usize,
    pub md: Option<PathBuf>,
    pub json: Option<PathBuf>,
    /// Categories that make the command fail (for CI).
    pub fail_on: Vec<String>,
}

/// Finding categories, most severe first, with what each means.
pub const CATEGORIES: &[(&str, &str)] = &[
    ("create-failed", "the candidate cannot create the class"),
    ("not-implemented", "the candidate returns E_NOTIMPL where the reference succeeds"),
    ("fails", "the candidate fails where the reference succeeds"),
    (
        "silent",
        "the candidate accepts the member but its core declares no such property: stored, never acted on",
    ),
    (
        "unread",
        "the core declares the property but no core or host code reads it: stored, never acted on",
    ),
    ("readback", "after setting the same value, reading it back differs"),
    ("default", "a fresh object reports a different value"),
    ("effects", "setting the member changes other properties differently"),
    ("event", "subscribing to the event behaves differently"),
    ("method", "a method returns different results"),
    ("reference-fails", "the reference fails where the candidate succeeds (informational)"),
    (
        "stored-only",
        "unread, but the reference only stores it too as far as the ABI can reach (informational; see the note)",
    ),
    ("unprobed", "the member was probed on one side only"),
];

struct Finding {
    category: &'static str,
    iface: String,
    member: String,
    reference: Value,
    candidate: Value,
    note: String,
}

fn load(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn hr_failed(v: &Value) -> bool {
    v.get("hr")
        .and_then(Value::as_str)
        .and_then(|h| u32::from_str_radix(h.trim_start_matches("0x"), 16).ok())
        .is_some_and(|h| (h as i32) < 0)
}

fn hr_of(v: &Value) -> &str {
    v.get("hr").and_then(Value::as_str).unwrap_or("?")
}

/// Equality with a tolerance for doubles.
pub fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => match (x.as_f64(), y.as_f64()) {
            (Some(x), Some(y)) => (x - y).abs() <= 1e-6 * x.abs().max(y.abs()).max(1.0),
            _ => x == y,
        },
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| same(a, b))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w)))
        }
        _ => a == b,
    }
}

fn short(v: &Value) -> String {
    let s = match v {
        Value::Null => "null".to_string(),
        other => other.to_string(),
    };
    if s.chars().count() > 90 {
        format!("{}…", s.chars().take(90).collect::<String>())
    } else {
        s
    }
}

/// Core properties (`props.rs` name to constant) that are declared but
/// that no code in `rustolonia-core/src` or `rustolonia-host/src` names
/// outside `props.rs`, by constant (`p::X`, `props::X`) or by name
/// (`prop("Name")`).
pub fn unread_properties(rust: &Path) -> BTreeMap<String, String> {
    fn sources(dir: &Path, out: &mut String) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                sources(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs")
                && p.file_name().is_some_and(|f| f != "props.rs")
            {
                if let Ok(t) = std::fs::read_to_string(&p) {
                    out.push_str(&t);
                    out.push('\n');
                }
            }
        }
    }
    fn names_ident(text: &str, needle: &str) -> bool {
        text.match_indices(needle).any(|(i, _)| {
            !text[i + needle.len()..]
                .chars()
                .next()
                .is_some_and(|c| c.is_alphanumeric() || c == '_')
        })
    }
    let mut text = String::new();
    sources(&rust.join("rustolonia-core").join("src"), &mut text);
    sources(&rust.join("rustolonia-host").join("src"), &mut text);
    let Ok(props) =
        std::fs::read_to_string(rust.join("rustolonia-core").join("src").join("props.rs"))
    else {
        return BTreeMap::new();
    };
    let mut out = BTreeMap::new();
    for line in props.lines() {
        let Some((constant, rest)) = line.trim().split_once(" = \"") else {
            continue;
        };
        let constant = constant.trim();
        if constant.is_empty()
            || !constant
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        {
            continue;
        }
        let Some(name) = rest.split('"').next() else {
            continue;
        };
        let read = names_ident(&text, &format!("p::{constant}"))
            || names_ident(&text, &format!("props::{constant}"))
            || text.contains(&format!("prop(\"{name}\")"))
            // A template in the core's theme binding to it.
            || text.contains(&format!("{{TemplateBinding {name}}}"))
            || text.contains(&format!("{{TemplateBinding {name},"));
        if !read {
            out.insert(name.to_string(), constant.to_string());
        }
    }
    out
}

/// Core properties Avalonia itself only stores, as far as the ABI can
/// reach: what reads them cannot be created through it. They are reported
/// as `stored-only` instead of `unread`, with the reason.
pub const REFERENCE_STORES_ONLY: &[(&str, &str)] = &[
    (
        "BASELINE_OFFSET",
        "Avalonia reads TextBlock.BaselineOffset only to place an InlineUIContainer's control on the text baseline; the ABI has no InlineUIContainer",
    ),
    (
        "ICON_TEMPLATE",
        "Avalonia's TabItem templates ignore Icon and IconTemplate; only TabbedPage's tab template shows them, and the ABI has no TabbedPage",
    ),
];

/// The core property a member sets when it is declared but unread.
type Unread<'a> = &'a dyn Fn(&str, &str) -> Option<String>;

/// `volatile` holds the type's getters whose default differs between two
/// fresh objects on either side: their changes are not setter effects.
fn compare_member(
    iface: &str,
    member: &str,
    r: &Value,
    c: &Value,
    unread: Unread,
    volatile: &std::collections::HashSet<&str>,
    out: &mut Vec<Finding>,
) {
    let mut push = |category, reference: Value, candidate: Value, note: String| {
        out.push(Finding {
            category,
            iface: iface.to_string(),
            member: member.to_string(),
            reference,
            candidate,
            note,
        })
    };
    if r.get("skipped").is_some() || c.get("skipped").is_some() {
        return;
    }
    let kind = r.get("kind").and_then(Value::as_str).unwrap_or("");
    let route = c.get("route").and_then(Value::as_str).unwrap_or("");
    let error = c
        .get("error")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    // Whether the core acts on what a setter stores does not depend on the
    // probe's value being valid: check it before comparing outcomes.
    if kind == "set" && route == "prop-declared" {
        if let Some(constant) = unread(iface, member) {
            match REFERENCE_STORES_ONLY.iter().find(|(c, _)| *c == constant) {
                Some((_, why)) => push("stored-only", Value::Null, json!(route), why.to_string()),
                None => push(
                    "unread",
                    r.get("readback")
                        .and_then(|v| v.get("value"))
                        .cloned()
                        .unwrap_or(Value::Null),
                    json!(route),
                    format!("props::p::{constant} is never read"),
                ),
            }
        }
    }
    if kind == "set" && route == "prop-dynamic" {
        push(
            "silent",
            r.get("readback")
                .and_then(|v| v.get("value"))
                .cloned()
                .unwrap_or(Value::Null),
            json!(route),
            format!("sent {}", short(c.get("sent").unwrap_or(&Value::Null))),
        );
    }
    match (hr_failed(r), hr_failed(c)) {
        (false, true) => {
            let category = if hr_of(c) == "0x80004001" {
                "not-implemented"
            } else {
                "fails"
            };
            push(category, json!(hr_of(r)), json!(hr_of(c)), error);
            return;
        }
        (true, false) => {
            let e = r
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            push("reference-fails", json!(hr_of(r)), json!(hr_of(c)), e);
            return;
        }
        (true, true) => return,
        (false, false) => {}
    }

    match kind {
        "get" => {
            let volatile = r.get("volatile").is_some() || c.get("volatile").is_some();
            let (a, b) = (r.get("value"), c.get("value"));
            if !volatile && !same(a.unwrap_or(&Value::Null), b.unwrap_or(&Value::Null)) {
                push(
                    "default",
                    a.cloned().unwrap_or(Value::Null),
                    b.cloned().unwrap_or(Value::Null),
                    route.to_string(),
                );
            }
        }
        "set" => {
            let rb = |v: &Value| v.get("readback").cloned().unwrap_or(Value::Null);
            let (ra, ca) = (rb(r), rb(c));
            if !hr_failed(&ra) && !hr_failed(&ca) {
                let (a, b) = (ra.get("value"), ca.get("value"));
                if !same(a.unwrap_or(&Value::Null), b.unwrap_or(&Value::Null)) {
                    push(
                        "readback",
                        a.cloned().unwrap_or(Value::Null),
                        b.cloned().unwrap_or(Value::Null),
                        format!(
                            "sent {}; {route}",
                            short(r.get("sent").unwrap_or(&Value::Null))
                        ),
                    );
                }
            }
            let empty = json!({});
            let (re, ce) = (
                r.get("effects").unwrap_or(&empty),
                c.get("effects").unwrap_or(&empty),
            );
            if !same(re, ce) {
                let mut diffs = Vec::new();
                let (re, ce) = (re.as_object().unwrap(), ce.as_object().unwrap());
                for (k, v) in re {
                    if volatile.contains(k.as_str()) {
                        continue;
                    }
                    match ce.get(k) {
                        None => diffs.push(format!("{k} only in reference → {}", short(&v["to"]))),
                        Some(w) if !same(&v["to"], &w["to"]) => diffs.push(format!(
                            "{k}: reference → {}, candidate → {}",
                            short(&v["to"]),
                            short(&w["to"])
                        )),
                        _ => {}
                    }
                }
                for (k, v) in ce {
                    if !re.contains_key(k) && !volatile.contains(k.as_str()) {
                        diffs.push(format!("{k} only in candidate → {}", short(&v["to"])));
                    }
                }
                if !diffs.is_empty() {
                    push("effects", json!(re), json!(ce), diffs.join("; "));
                }
            }
        }
        "event" => {
            if r.get("unadviseHr") != c.get("unadviseHr") {
                push(
                    "event",
                    r.get("unadviseHr").cloned().unwrap_or(Value::Null),
                    c.get("unadviseHr").cloned().unwrap_or(Value::Null),
                    "unadvise result".into(),
                );
            }
        }
        "method" => {
            let (a, b) = (r.get("outputs"), c.get("outputs"));
            if !same(a.unwrap_or(&Value::Null), b.unwrap_or(&Value::Null)) {
                push(
                    "method",
                    a.cloned().unwrap_or(Value::Null),
                    b.cloned().unwrap_or(Value::Null),
                    route.to_string(),
                );
            }
        }
        _ => {}
    }
}

fn compare(
    reference: &Value,
    candidate: &Value,
    opts: &Options,
    unread: Unread,
) -> (Vec<Finding>, usize) {
    let mut out = Vec::new();
    let mut compared = 0;
    for section in ["types", "statics"] {
        let empty = serde_json::Map::new();
        let rs = reference[section].as_object().unwrap_or(&empty);
        let cs = candidate[section].as_object().unwrap_or(&empty);
        let names: std::collections::BTreeSet<&String> = rs.keys().chain(cs.keys()).collect();
        for iface in names {
            if !opts.types.is_empty() && !opts.types.iter().any(|t| t.eq_ignore_ascii_case(iface)) {
                continue;
            }
            let (r, c) = (&rs.get(iface.as_str()), &cs.get(iface.as_str()));
            let (Some(r), Some(c)) = (r, c) else {
                out.push(Finding {
                    category: "unprobed",
                    iface: iface.clone(),
                    member: "*".into(),
                    reference: json!(r.is_some()),
                    candidate: json!(c.is_some()),
                    note: "class probed on one side only".into(),
                });
                continue;
            };
            if !hr_failed(&r["create"]) && hr_failed(&c["create"]) {
                out.push(Finding {
                    category: "create-failed",
                    iface: iface.clone(),
                    member: "create".into(),
                    reference: r["create"]["hr"].clone(),
                    candidate: c["create"]["hr"].clone(),
                    note: c["create"]["error"].as_str().unwrap_or("").to_string(),
                });
                continue;
            }
            let rm = r["members"].as_object().unwrap_or(&empty);
            let cm = c["members"].as_object().unwrap_or(&empty);
            let volatile: std::collections::HashSet<&str> = rm
                .iter()
                .chain(cm.iter())
                .filter(|(_, v)| v.get("volatile").is_some())
                .map(|(k, _)| k.as_str())
                .collect();
            for (member, rv) in rm {
                match cm.get(member) {
                    Some(cv) => {
                        compared += 1;
                        compare_member(iface, member, rv, cv, unread, &volatile, &mut out);
                    }
                    None => out.push(Finding {
                        category: "unprobed",
                        iface: iface.clone(),
                        member: member.clone(),
                        reference: json!(true),
                        candidate: json!(false),
                        note: String::new(),
                    }),
                }
            }
        }
    }
    if !opts.categories.is_empty() {
        out.retain(|f| opts.categories.iter().any(|c| c == f.category));
    }
    (out, compared)
}

/// Findings that differ only by the class they were seen on, folded into one.
struct Group<'a> {
    first: &'a Finding,
    ifaces: Vec<&'a str>,
}

fn group<'a>(findings: &'a [Finding], ir: Option<&Ir>) -> BTreeMap<&'static str, Vec<Group<'a>>> {
    let mut by: BTreeMap<(&str, String, String, String, String), Group> = BTreeMap::new();
    let mut order = Vec::new();
    for f in findings {
        // The same slot name on unrelated classes is a different member.
        let owner = ir
            .and_then(|ir| ir.member(&f.iface, &f.member))
            .map_or_else(|| f.iface.clone(), |m| m.declared_by);
        let key = (
            f.category,
            format!("{owner}.{}", f.member),
            f.reference.to_string(),
            f.candidate.to_string(),
            f.note.clone(),
        );
        if !by.contains_key(&key) {
            order.push(key.clone());
        }
        by.entry(key)
            .or_insert(Group {
                first: f,
                ifaces: Vec::new(),
            })
            .ifaces
            .push(&f.iface);
    }
    let mut out: BTreeMap<&'static str, Vec<Group>> = BTreeMap::new();
    for key in order {
        let g = by.remove(&key).unwrap();
        out.entry(g.first.category).or_default().push(g);
    }
    out
}

fn label(host: &Value) -> String {
    format!(
        "{} {}",
        host["backend"].as_str().unwrap_or("?"),
        host["version"].as_str().unwrap_or("?")
    )
}

pub fn diff(reference: &Path, candidate: &Path, opts: &Options) -> Result<(), String> {
    let (r, c) = (load(reference)?, load(candidate)?);
    if r["host"]["abiFingerprint"] != c["host"]["abiFingerprint"] {
        eprintln!(
            "warning: the hosts were built from different ABI headers ({} vs {})",
            r["host"]["abiFingerprint"], c["host"]["abiFingerprint"]
        );
    }
    let ir = Ir::load(&crate::repo_root().join("rust").join("projection.ir.json")).ok();
    let unread_props = unread_properties(&crate::repo_root().join("rust"));
    let unread = |iface: &str, member: &str| -> Option<String> {
        let m = ir.as_ref()?.member(iface, member)?;
        let name = m.json["name"].as_str()?;
        if m.what == "attached" {
            let owner = match ir.as_ref()?.managed(&m.declared_by) {
                Some(t) => t.rsplit('.').next().unwrap_or(t),
                None => iface.strip_prefix("IAvn").unwrap_or(iface),
            };
            let owner = owner.strip_suffix("Statics").unwrap_or(owner);
            if let Some(c) = unread_props.get(&format!("{owner}.{name}")) {
                return Some(c.clone());
            }
        }
        unread_props.get(name).cloned()
    };
    let (findings, compared) = compare(&r, &c, opts, &unread);
    let groups = group(&findings, ir.as_ref());
    let (rl, cl) = (label(&r["host"]), label(&c["host"]));

    let mut md = String::new();
    let _ = writeln!(
        md,
        "# Host parity: {cl} (candidate) against {rl} (reference)\n"
    );
    let _ = writeln!(
        md,
        "{} classes and {} statics interfaces; {compared} members compared on both sides.\n",
        r["types"].as_object().map_or(0, |m| m.len()),
        r["statics"].as_object().map_or(0, |m| m.len())
    );
    md.push_str("| category | findings | distinct | meaning |\n|---|---:|---:|---|\n");
    for (name, meaning) in CATEGORIES {
        let n = findings.iter().filter(|f| f.category == *name).count();
        let d = groups.get(name).map_or(0, Vec::len);
        if n > 0 {
            let _ = writeln!(md, "| {name} | {n} | {d} | {meaning} |");
        }
    }
    md.push('\n');
    let mut json_groups = Vec::new();
    for (name, _) in CATEGORIES {
        let Some(list) = groups.get(name) else {
            continue;
        };
        let _ = writeln!(md, "## {name} ({} distinct)\n", list.len());
        for (i, g) in list.iter().enumerate() {
            let f = g.first;
            let declared = ir
                .as_ref()
                .and_then(|ir| ir.member(&f.iface, &f.member))
                .map(|m| {
                    let managed = ir
                        .as_ref()
                        .and_then(|ir| ir.managed(&m.declared_by))
                        .unwrap_or("?");
                    let name = m.json["name"].as_str().unwrap_or("?");
                    (m.declared_by.clone(), format!("{managed}.{name}"))
                });
            let mut ifaces = g.ifaces.clone();
            ifaces.sort();
            let on = if ifaces.len() <= 3 {
                ifaces.join(", ")
            } else {
                format!(
                    "{} types: {}, … (+{})",
                    ifaces.len(),
                    ifaces[..3].join(", "),
                    ifaces.len() - 3
                )
            };
            let owner = declared
                .as_ref()
                .map(|(d, _)| d.as_str())
                .unwrap_or(&f.iface);
            json_groups.push(json!({
                "category": f.category,
                "member": format!("{owner}.{}", f.member),
                "slot": f.member,
                "managed": declared.as_ref().map(|(_, m)| m),
                "types": ifaces,
                "reference": f.reference,
                "candidate": f.candidate,
                "note": f.note,
            }));
            if i >= opts.limit {
                continue;
            }
            let managed = declared
                .as_ref()
                .map(|(_, m)| format!(" ({m})"))
                .unwrap_or_default();
            let _ = writeln!(
                md,
                "- `{owner}.{}`{managed} on {on}: reference {} · candidate {}{}",
                f.member,
                short(&f.reference),
                short(&f.candidate),
                if f.note.is_empty() {
                    String::new()
                } else {
                    format!(" · {}", f.note)
                }
            );
        }
        if list.len() > opts.limit {
            let _ = writeln!(
                md,
                "- … {} more (raise --limit or use --json)",
                list.len() - opts.limit
            );
        }
        md.push('\n');
    }
    md.push_str(
        "Explain one: `rustolonia-parity explain <Interface>.<Member>` shows the IR entry, ABI slots, \
         both probe readings and where each host implements it.\n",
    );
    match &opts.md {
        Some(p) => {
            std::fs::write(p, &md).map_err(|e| format!("{}: {e}", p.display()))?;
            // The summary table on stdout; the details are in the file.
            let head: String = md.split("\n## ").next().unwrap_or("").to_string();
            println!("{head}\nFull report: {}", p.display());
        }
        None => print!("{md}"),
    }
    if let Some(p) = &opts.json {
        let doc = json!({
            "reference": r["host"],
            "candidate": c["host"],
            "compared": compared,
            "categories": CATEGORIES.iter().map(|(n, m)| json!({"name": n, "meaning": m})).collect::<Vec<_>>(),
            "findings": json_groups,
        });
        std::fs::write(p, serde_json::to_string_pretty(&doc).unwrap())
            .map_err(|e| format!("{}: {e}", p.display()))?;
        println!("Findings as JSON: {}", p.display());
    }
    let failing: Vec<String> = opts
        .fail_on
        .iter()
        .filter_map(|c| {
            let n = findings.iter().filter(|f| f.category == c.as_str()).count();
            (n > 0).then(|| format!("{c}: {n}"))
        })
        .collect();
    if !failing.is_empty() {
        return Err(format!(
            "parity findings in failing categories ({})",
            failing.join(", ")
        ));
    }
    Ok(())
}

/// Summarises `RUSTOLONIA_HOST_COVERAGE` logs: what an application used that
/// the Rust host did not implement.
pub fn coverage(paths: &[String]) -> Result<(), String> {
    let mut routes: BTreeMap<(String, String), BTreeMap<String, ()>> = BTreeMap::new();
    for p in paths {
        let text = std::fs::read_to_string(p).map_err(|e| format!("{p}: {e}"))?;
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let v: Value = serde_json::from_str(line).map_err(|e| format!("{p}: {e}"))?;
            let key = (
                v["iface"].as_str().unwrap_or("?").to_string(),
                v["member"].as_str().unwrap_or("?").to_string(),
            );
            routes
                .entry(key)
                .or_default()
                .insert(v["route"].as_str().unwrap_or("?").to_string(), ());
        }
    }
    let ir = Ir::load(&crate::repo_root().join("rust").join("projection.ir.json")).ok();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for r in routes.values() {
        for k in r.keys() {
            *counts.entry(k.clone()).or_default() += 1;
        }
    }
    println!("{} distinct members used.", routes.len());
    for (route, n) in &counts {
        println!("  {route}: {n}");
    }
    for (title, route) in [
        ("Not implemented (E_NOTIMPL)", "not-implemented"),
        ("Failed", "failed"),
        ("Silent: the core declares no such property", "prop-dynamic"),
    ] {
        let hits: Vec<_> = routes
            .iter()
            .filter(|(_, r)| r.contains_key(route))
            .collect();
        if hits.is_empty() {
            continue;
        }
        println!("\n{title} ({}):", hits.len());
        for ((iface, member), _) in hits {
            let managed = ir
                .as_ref()
                .and_then(|ir| {
                    let m = ir.member(iface, member)?;
                    Some(format!(
                        " ({}.{})",
                        ir.managed(&m.declared_by).unwrap_or("?"),
                        m.json["name"].as_str().unwrap_or("?")
                    ))
                })
                .unwrap_or_default();
            println!("  {iface}.{member}{managed}");
        }
    }
    Ok(())
}
