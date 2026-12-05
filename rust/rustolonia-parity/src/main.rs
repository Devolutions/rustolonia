//! `rustolonia-parity`: compares the .NET NativeAOT host and the Rust host
//! through the COM ABI both serve.
//!
//! ```text
//! rustolonia-parity probe --backend rust|dotnet [--host-lib PATH] [--out FILE]
//!                         [--type IAvnButton]... [--no-effects] [--like REFERENCE.json]
//! rustolonia-parity diff REFERENCE.json CANDIDATE.json [--type IAvnX]...
//!                        [--category NAME]... [--limit N] [--md FILE] [--json FILE]
//!                        [--fail-on CATEGORY,...]
//! rustolonia-parity explain IAvnTextBox.SelectedText [--results DIR]
//! rustolonia-parity coverage RUSTOLONIA_HOST_COVERAGE.jsonl
//! ```
//!
//! See `rust/PARITY.md`.

mod abi;
mod explain;
mod handler;
mod ir;
mod probe;
mod report;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

fn usage() -> ! {
    eprintln!(
        "usage:\n  rustolonia-parity probe --backend rust|dotnet [--host-lib PATH] [--out FILE] [--type IAvnX]... [--no-effects] [--like REFERENCE.json]\n  \
         rustolonia-parity diff REFERENCE.json CANDIDATE.json [--type IAvnX]... [--category NAME]... [--limit N] [--md FILE] [--json FILE] [--fail-on CATEGORY,...]\n  \
         rustolonia-parity explain <IAvnType.Member> [--results DIR]\n  \
         rustolonia-parity coverage <log.jsonl>...\n\nSee rust/PARITY.md."
    );
    std::process::exit(2)
}

/// The repository root (this crate lives in `rust/rustolonia-parity`).
pub fn repo_root() -> PathBuf {
    std::env::var_os("RUSTOLONIA_REPO")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(".."))
}

/// Where the wrapper script keeps probe results by default.
pub fn default_results_dir() -> PathBuf {
    repo_root().join("rust").join("target").join("parity")
}

struct Args {
    positional: Vec<String>,
    options: Vec<(String, String)>,
    flags: Vec<String>,
}

impl Args {
    fn parse(raw: impl Iterator<Item = String>, with_value: &[&str]) -> Args {
        let mut a = Args {
            positional: Vec::new(),
            options: Vec::new(),
            flags: Vec::new(),
        };
        let mut raw = raw.peekable();
        while let Some(arg) = raw.next() {
            if let Some(name) = arg.strip_prefix("--") {
                if with_value.contains(&name) {
                    let Some(value) = raw.next() else { usage() };
                    a.options.push((name.to_string(), value));
                } else {
                    a.flags.push(name.to_string());
                }
            } else {
                a.positional.push(arg);
            }
        }
        a
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.options
            .iter()
            .rev()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    fn all(&self, name: &str) -> Vec<String> {
        self.options
            .iter()
            .filter(|(n, _)| n == name)
            .flat_map(|(_, v)| v.split(',').map(|s| s.trim().to_string()))
            .filter(|s| !s.is_empty())
            .collect()
    }

    fn flag(&self, name: &str) -> bool {
        self.flags.iter().any(|f| f == name)
    }
}

fn main() {
    let mut raw = std::env::args().skip(1);
    let Some(command) = raw.next() else { usage() };
    let result = match command.as_str() {
        "probe" => {
            let a = Args::parse(raw, &["backend", "host-lib", "out", "type", "ir", "like"]);
            run_probe(&a)
        }
        "diff" => {
            let a = Args::parse(raw, &["type", "category", "limit", "md", "json", "fail-on"]);
            if a.positional.len() != 2 {
                usage()
            }
            report::diff(
                Path::new(&a.positional[0]),
                Path::new(&a.positional[1]),
                &report::Options {
                    types: a.all("type"),
                    categories: a.all("category"),
                    limit: a.get("limit").and_then(|l| l.parse().ok()).unwrap_or(40),
                    md: a.get("md").map(PathBuf::from),
                    json: a.get("json").map(PathBuf::from),
                    fail_on: a.all("fail-on"),
                },
            )
        }
        "explain" => {
            let a = Args::parse(raw, &["results", "ir"]);
            let [member] = a.positional.as_slice() else {
                usage()
            };
            let results = a
                .get("results")
                .map(PathBuf::from)
                .unwrap_or_else(default_results_dir);
            explain::explain(member, &results, &ir_path(&a))
        }
        "coverage" => {
            let a = Args::parse(raw, &[]);
            if a.positional.is_empty() {
                usage()
            }
            report::coverage(&a.positional)
        }
        _ => usage(),
    };
    if let Err(e) = result {
        eprintln!("rustolonia-parity: {e}");
        std::process::exit(1);
    }
}

fn ir_path(a: &Args) -> PathBuf {
    a.get("ir")
        .map(PathBuf::from)
        .unwrap_or_else(|| repo_root().join("rust").join("projection.ir.json"))
}

#[cfg(windows)]
const HOST_FILE: &str = "rustolonia_host.dll";
#[cfg(target_os = "macos")]
const HOST_FILE: &str = "librustolonia_host.dylib";
#[cfg(all(unix, not(target_os = "macos")))]
const HOST_FILE: &str = "librustolonia_host.so";

fn rid() -> String {
    let os = if cfg!(windows) {
        "win"
    } else if cfg!(target_os = "macos") {
        "osx"
    } else {
        "linux"
    };
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    };
    format!("{os}-{arch}")
}

/// The .NET host to compare against: `--host-lib`, `RUSTOLONIA_HOST_LIB`, a
/// host published by `rust/build.ps1`, or the downloaded release host.
fn dotnet_host(a: &Args) -> Result<PathBuf, String> {
    if let Some(p) = a.get("host-lib") {
        return Ok(PathBuf::from(p));
    }
    if let Some(p) = std::env::var_os("RUSTOLONIA_HOST_LIB").filter(|p| !p.is_empty()) {
        return Ok(PathBuf::from(p));
    }
    let rid = rid();
    let mut candidates = vec![repo_root()
        .join("rust")
        .join("target")
        .join(format!("dotnet-{rid}"))
        .join("publish")
        .join("Avalonia.Host")
        .join(format!("release_{rid}"))
        .join(HOST_FILE)];
    let cache = std::env::var_os("RUSTOLONIA_CACHE_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            let base = if cfg!(windows) {
                std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
            } else if cfg!(target_os = "macos") {
                std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Caches"))
            } else {
                std::env::var_os("XDG_CACHE_HOME")
                    .map(PathBuf::from)
                    .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
            };
            base.map(|b| b.join("rustolonia").join("host"))
        });
    if let Some(cache) = cache {
        candidates.push(
            cache
                .join(env!("CARGO_PKG_VERSION"))
                .join(&rid)
                .join(HOST_FILE),
        );
    }
    candidates
        .iter()
        .find(|c| c.is_file())
        .cloned()
        .ok_or_else(|| {
            format!(
                "no .NET host found (tried {}); build one with `pwsh rust/build.ps1` or pass --host-lib",
                candidates
                    .iter()
                    .map(|c| c.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })
}

fn run_probe(a: &Args) -> Result<(), String> {
    let backend = a.get("backend").unwrap_or("rust").to_string();
    let ir = ir::Ir::load(&ir_path(a))?;
    let (host, path) = match backend.as_str() {
        "rust" => {
            // SAFETY: the Rust host's exports are static functions of the
            // declared ABI and live for the whole process.
            let host = unsafe { rustolonia_sys::Host::from_in_process(rustolonia_host::exports()) }
                .map_err(|e| format!("cannot start the Rust host: {e}"))?;
            (host, None)
        }
        "dotnet" => {
            let path = dotnet_host(a)?;
            let host = rustolonia_sys::Host::load(&path).map_err(|e| {
                format!(
                    "cannot load the .NET host {}: {e}\n(a host built from another ABI header is \
                     refused: rebuild it with `pwsh rust/build.ps1`)",
                    path.display()
                )
            })?;
            (host, Some(path))
        }
        other => return Err(format!("unknown backend {other:?} (rust or dotnet)")),
    };
    let out = a
        .get("out")
        .map(PathBuf::from)
        .unwrap_or_else(|| default_results_dir().join(format!("{backend}.json")));
    if let Some(dir) = out.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let info = host.info().clone();
    let activation = host
        .activation_factory()
        .map_err(|e| format!("activation factory: {e}"))?;
    let application = activation
        .create_application()
        .map_err(|e| format!("create_application: {e}"))?;
    let controls = activation
        .create_control_factory()
        .map_err(|e| format!("create_control_factory: {e}"))?;

    // The callback runs on the UI thread while `run` blocks this one; raw
    // pointers carry what it needs across the `Send` bound.
    let host_ptr = &host as *const rustolonia_sys::Host as usize;
    let ir_ptr = &ir as *const ir::Ir as usize;
    let factory_ptr = controls.as_raw() as usize;
    let like: Option<serde_json::Value> = match a.get("like") {
        Some(p) => Some(
            std::fs::read_to_string(p)
                .map_err(|e| format!("{p}: {e}"))
                .and_then(|t| serde_json::from_str(&t).map_err(|e| format!("{p}: {e}")))?,
        ),
        None => None,
    };
    let like_ptr = like
        .as_ref()
        .map(|l| l as *const serde_json::Value as usize);
    let filter = a.all("type");
    let effects = !a.flag("no-effects");
    let is_rust = backend == "rust";
    let header = serde_json::json!({
        "backend": backend,
        "version": info.version,
        "abiFingerprint": info.abi_fingerprint,
        "path": path.map(|p| p.display().to_string()),
        "effects": effects,
        "filter": filter,
        "like": a.get("like"),
    });
    let out2 = out.clone();
    let handler = rustolonia_sys::app_handler(move || {
        // SAFETY: `host`, `ir` and `controls` outlive `run`, which blocks
        // until this callback has returned and the application has shut down.
        let host = unsafe { &*(host_ptr as *const rustolonia_sys::Host) };
        let ir = unsafe { &*(ir_ptr as *const ir::Ir) };
        let last_error = || host.last_error();
        let route_rust = || rustolonia_host::coverage::last_route().map(|r| r.as_str());
        let route_none = || None;
        let env = probe::Env {
            ir,
            factory: abi::Obj {
                ptr: factory_ptr as *mut std::ffi::c_void,
                iface: abi::iface("IAvnControlFactory").expect("IAvnControlFactory in the ABI"),
            },
            last_error: &last_error,
            route: if is_rust { &route_rust } else { &route_none },
            filter: &filter,
            effects,
            // SAFETY: `like` outlives `run`.
            like: like_ptr.map(|p| unsafe { &*(p as *const serde_json::Value) }),
        };
        let started = std::time::Instant::now();
        let mut result = unsafe { env.run() };
        result["host"] = header;
        result["seconds"] = serde_json::json!(started.elapsed().as_secs_f64());
        // Exit from the UI thread once the results are written: the two
        // hosts end their run loops differently, and nothing else is left.
        match std::fs::write(&out2, serde_json::to_string_pretty(&result).unwrap()) {
            Ok(()) => {
                eprintln!("wrote {}", out2.display());
                std::process::exit(0)
            }
            Err(e) => {
                eprintln!("cannot write {}: {e}", out2.display());
                std::process::exit(1)
            }
        }
    });
    application.run(&handler).map_err(|e| format!("run: {e}"))?;
    Err("the host returned from run before the probe ran".into())
}
