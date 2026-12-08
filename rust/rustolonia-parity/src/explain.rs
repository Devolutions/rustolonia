//! `explain IAvnTextBox.SelectedText`: everything needed to close one parity
//! gap in one place — the IR entry, the ABI slots, both hosts' probe
//! readings, and where each host implements the member.

use crate::abi;
use crate::ir::{snake, Ir};
use serde_json::Value;
use std::path::{Path, PathBuf};

const MAX_HITS: usize = 12;

pub fn explain(query: &str, results: &Path, ir_path: &Path) -> Result<(), String> {
    let ir = Ir::load(ir_path)?;
    let (iface, member) = query
        .split_once('.')
        .ok_or("expected <Interface>.<Member>, e.g. IAvnTextBox.SelectedText")?;
    let iface = if iface.starts_with("IAvn") {
        iface.to_string()
    } else {
        format!("IAvn{iface}")
    };
    let desc = abi::iface(&iface).ok_or_else(|| format!("{iface} is not in the ABI header"))?;
    // Accept a slot name or a member name.
    let stem = ["get_", "set_", "advise_", "unadvise_"]
        .iter()
        .find_map(|p| member.strip_prefix(p))
        .map(str::to_string)
        .unwrap_or_else(|| {
            if member.contains('_') || member.chars().all(|c| c.is_ascii_lowercase()) {
                member.to_string()
            } else {
                snake(member)
            }
        });
    let slots: Vec<&abi::SlotDesc> = desc
        .slots
        .iter()
        .filter(|s| {
            s.name == stem
                || ["get_", "set_", "advise_", "unadvise_"]
                    .iter()
                    .any(|p| s.name.strip_prefix(p) == Some(stem.as_str()))
        })
        .collect();
    if slots.is_empty() {
        return Err(format!(
            "{iface} has no slot for {member} (looked for *{stem})"
        ));
    }

    // ----- IR
    println!("# {iface}.{member}\n");
    let ir_member = slots.iter().find_map(|s| ir.member(&iface, s.name));
    let managed_member = match &ir_member {
        Some(m) => {
            let name = m.json["name"].as_str().unwrap_or("?");
            let managed_type = ir.managed(&m.declared_by).unwrap_or("?");
            println!(
                "Projected {} `{name}`, declared by {} ({managed_type}).",
                m.what, m.declared_by
            );
            println!(
                "```json\n{}\n```",
                serde_json::to_string_pretty(m.json).unwrap()
            );
            Some((managed_type.to_string(), name.to_string()))
        }
        None => {
            println!("No IR entry (a hand-shaped or infrastructure slot).");
            None
        }
    };

    // ----- ABI
    println!("\n## ABI slots\n");
    for s in &slots {
        let params: Vec<String> = s
            .params
            .iter()
            .map(|p| format!("{} {}", p.c_type, p.name))
            .collect();
        println!(
            "- slot {}: `{} {}({}* self{}{})`",
            s.index,
            s.ret,
            s.name,
            iface,
            if params.is_empty() { "" } else { ", " },
            params.join(", ")
        );
    }

    // ----- probe readings
    println!("\n## Probe readings\n");
    for backend in ["dotnet", "rust"] {
        let path = results.join(format!("{backend}.json"));
        let Ok(text) = std::fs::read_to_string(&path) else {
            println!(
                "- {backend}: no results at {} (run rust/parity.ps1)",
                path.display()
            );
            continue;
        };
        let Ok(doc) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        let section = if doc["types"].get(&iface).is_some() {
            &doc["types"][&iface]
        } else {
            &doc["statics"][&iface]
        };
        println!(
            "### {backend} {}",
            doc["host"]["version"].as_str().unwrap_or("")
        );
        if section.is_null() {
            println!("(class not probed)");
            continue;
        }
        for s in &slots {
            if let Some(v) = section["members"].get(s.name) {
                println!("- `{}`: `{}`", s.name, v);
            }
        }
    }

    // ----- where each host implements it
    let root = crate::repo_root();
    let rust = root.join("rust");
    println!("\n## Rust host (rustolonia-host, rustolonia-core)\n");
    let mut needles: Vec<String> = slots.iter().map(|s| format!("\"{}\"", s.name)).collect();
    if let Some((_, name)) = &managed_member {
        needles.push(format!("\"{name}\""));
    }
    let hits = grep(
        &[
            rust.join("rustolonia-host").join("src"),
            rust.join("rustolonia-core").join("src"),
        ],
        &needles,
        |_| true,
    );
    print_hits(
        &root,
        &hits,
        "No Rust code names this member: the generic dispatcher maps it to a property by name.",
    );
    if let Some((_, name)) = &managed_member {
        let props = rust.join("rustolonia-core").join("src").join("props.rs");
        let decl = std::fs::read_to_string(&props).ok().and_then(|text| {
            text.lines().find_map(|l| {
                let (constant, rest) = l.trim().split_once(" = \"")?;
                (rest.split('"').next()? == name).then(|| constant.trim().to_string())
            })
        });
        match decl {
            Some(constant) => {
                println!("\nCore property `props::p::{constant}`; uses:");
                let hits = grep(
                    &[
                        rust.join("rustolonia-core").join("src"),
                        rust.join("rustolonia-host").join("src"),
                        // The fallback layer every theme loads.
                        rust.join("rustolonia-theme").join("src"),
                    ],
                    &[
                        format!("p::{constant}"),
                        format!("props::{constant}"),
                        format!("{{TemplateBinding {name}}}"),
                        format!("{{TemplateBinding {name},"),
                    ],
                    |p| !p.ends_with("props.rs"),
                );
                print_hits(
                    &root,
                    &hits,
                    "none: declared but nothing in the core reads it.",
                );
            }
            None => println!(
                "\nThe core declares no `{name}` property (rustolonia-core/src/props.rs): \
                 setting it is stored and never acted on."
            ),
        }
    }

    println!("\n## .NET host (Avalonia)\n");
    if let Some((managed_type, name)) = &managed_member {
        let class = managed_type
            .rsplit('.')
            .next()
            .unwrap_or(managed_type)
            .to_string();
        let Some(src) = avalonia_src(&root) else {
            println!(
                "avalonia-src is not checked out (`git submodule update --init avalonia-src`, or set                  RUSTOLONIA_AVALONIA_SRC): look up {managed_type}.{name} in the Avalonia sources."
            );
            return Ok(());
        };
        let hits = grep(&[src], std::slice::from_ref(name), |p| {
            let file = p.file_name().and_then(|f| f.to_str()).unwrap_or("");
            file == format!("{class}.cs") || file.starts_with(&format!("{class}."))
        });
        // Declarations: the property field, the CLR member, the event.
        let hits: Vec<_> = hits
            .into_iter()
            .filter(|(_, _, line)| {
                has_word(line, name)
                    && (line.contains("public ")
                        || line.contains("Property")
                        || line.contains("event "))
            })
            .collect();
        print_hits(
            &root,
            &hits,
            &format!(
                "not found in avalonia-src for {class}; search the Avalonia sources for {name}"
            ),
        );
        let host_hits = grep(
            &[root.join("host"), root.join("projection")],
            std::slice::from_ref(name),
            |p| {
                p.extension().is_some_and(|e| e == "cs")
                    && !p
                        .components()
                        .any(|c| c.as_os_str() == "obj" || c.as_os_str() == "bin")
            },
        );
        if !host_hits.is_empty() {
            println!("\nC# host and projection code naming `{name}`:");
            print_hits(&root, &host_hits, "");
        } else {
            println!("\nThe C# host serves it through the generated projection of {managed_type}.");
        }
    }
    Ok(())
}

type Hit = (PathBuf, usize, String);

fn grep(roots: &[PathBuf], needles: &[String], keep: impl Fn(&Path) -> bool) -> Vec<Hit> {
    let mut out = Vec::new();
    let mut stack: Vec<PathBuf> = roots.to_vec();
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                let name = p.file_name().and_then(|f| f.to_str()).unwrap_or("");
                if !matches!(name, "target" | "bin" | "obj" | "node_modules" | ".git") {
                    stack.push(p);
                }
                continue;
            }
            let is_source = p
                .extension()
                .and_then(|x| x.to_str())
                .is_some_and(|x| matches!(x, "rs" | "cs"));
            if !is_source || !keep(&p) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&p) else {
                continue;
            };
            for (i, line) in text.lines().enumerate() {
                if needles.iter().any(|n| line.contains(n.as_str())) {
                    out.push((p.clone(), i + 1, line.trim().to_string()));
                }
            }
        }
    }
    out.sort();
    out
}

fn print_hits(root: &Path, hits: &[Hit], none: &str) {
    if hits.is_empty() {
        if !none.is_empty() {
            println!("{none}");
        }
        return;
    }
    for (p, line, text) in hits.iter().take(MAX_HITS) {
        let rel = p.strip_prefix(root).unwrap_or(p);
        let text: String = text.chars().take(120).collect();
        println!(
            "- {}:{line}: `{text}`",
            rel.display().to_string().replace('\\', "/")
        );
    }
    if hits.len() > MAX_HITS {
        println!("- … {} more", hits.len() - MAX_HITS);
    }
}

/// The Avalonia sources: `RUSTOLONIA_AVALONIA_SRC`, this checkout's
/// submodule, or, in a git worktree, the main checkout's submodule.
fn avalonia_src(root: &Path) -> Option<PathBuf> {
    let has_src = |p: &Path| p.join("src").is_dir().then(|| p.join("src"));
    if let Some(p) = std::env::var_os("RUSTOLONIA_AVALONIA_SRC") {
        return has_src(Path::new(&p));
    }
    if let Some(p) = has_src(&root.join("avalonia-src")) {
        return Some(p);
    }
    // A worktree's `.git` is a file: `gitdir: <main>/.git/worktrees/<name>`.
    let gitdir = std::fs::read_to_string(root.join(".git")).ok()?;
    let gitdir = PathBuf::from(gitdir.trim().strip_prefix("gitdir:")?.trim());
    let main = gitdir.parent()?.parent()?.parent()?;
    has_src(&main.join("avalonia-src"))
}

fn has_word(line: &str, word: &str) -> bool {
    line.match_indices(word).any(|(i, _)| {
        let before = line[..i].chars().next_back();
        let after = line[i + word.len()..].chars().next();
        !before.is_some_and(|c| c.is_alphanumeric() || c == '_')
            && !after.is_some_and(|c| c.is_alphanumeric() || c == '_')
    })
}
