//! Renders each AXAML scene in `scenes/` on the core `RUSTOLONIA_CORE` selects
//! and writes, per scene, `<name>.json` (the laid-out visual tree) and
//! `<name>.png` (the window at scale 1), plus `run.json`. Run it on both
//! cores through `rust/parity-scenes.ps1`, which compares the outputs.
//!
//! Usage: parity-scenes --out <dir> [--scene <name>[,<name>...]] [--settle-ms <ms>]
//! [--theme <FluentTheme|SimpleTheme>]

use rustolonia::{App, AppScope, Core, ShutdownMode, ThemeVariant, Window};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub struct Scene {
    pub name: &'static str,
    pub build: fn(&AppScope) -> rustolonia::Result<Window>,
}

include!(concat!(env!("OUT_DIR"), "/scenes.rs"));

struct Options {
    out: PathBuf,
    scenes: Vec<&'static Scene>,
    settle: Duration,
    theme: Option<String>,
}

fn parse_args() -> Result<Options, String> {
    let mut out = None;
    let mut filter: Option<Vec<String>> = None;
    let mut settle = Duration::from_millis(400);
    let mut theme = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--out" => out = args.next().map(PathBuf::from),
            "--scene" => {
                filter = args
                    .next()
                    .map(|v| v.split(',').map(|s| s.trim().to_string()).collect())
            }
            "--settle-ms" => {
                let ms = args
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or("--settle-ms needs a number")?;
                settle = Duration::from_millis(ms);
            }
            "--theme" => theme = Some(args.next().ok_or("--theme needs a theme name")?),
            "--list" => {
                for scene in SCENES {
                    println!("{}", scene.name);
                }
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let out = out.ok_or("--out <dir> is required")?;
    let scenes: Vec<&'static Scene> = match &filter {
        Some(names) => {
            let mut picked = Vec::new();
            for name in names {
                let scene = SCENES
                    .iter()
                    .find(|s| s.name.eq_ignore_ascii_case(name))
                    .ok_or_else(|| format!("no scene named {name}"))?;
                picked.push(scene);
            }
            picked
        }
        None => SCENES.iter().collect(),
    };
    Ok(Options {
        out,
        scenes,
        settle,
        theme,
    })
}

fn main() {
    let options = match parse_args() {
        Ok(options) => options,
        Err(message) => {
            eprintln!("parity-scenes: {message}");
            std::process::exit(2);
        }
    };
    if let Err(error) = run(options) {
        eprintln!("parity-scenes: {error}");
        std::process::exit(1);
    }
}

fn run(options: Options) -> rustolonia::Result<()> {
    std::fs::create_dir_all(&options.out).map_err(|e| rustolonia::Error::Load(e.to_string()))?;
    let core = Core::select()?;
    App::load_core(core)?.run(move |scope| {
        scope.set_shutdown_mode(ShutdownMode::OnExplicitShutdown)?;
        scope.set_requested_theme_variant(ThemeVariant::Light)?;
        if let Some(theme) = &options.theme {
            scope.set_theme(theme)?;
        }
        let task_scope = scope.clone();
        scope.spawn_local(async move {
            let mut results = Vec::new();
            for scene in &options.scenes {
                let outcome = render_scene(&task_scope, scene, &options.out, options.settle).await;
                if let Err(error) = &outcome {
                    eprintln!("parity-scenes: {}: {error}", scene.name);
                }
                results.push((scene.name, outcome));
            }
            write_run(&options.out, core, &results);
            let _ = task_scope.shutdown();
        })
    })
}

/// Shows the scene, waits until two dumps in a row agree (layout and
/// templates settled), then writes the tree and the pixels.
async fn render_scene(
    scope: &AppScope,
    scene: &Scene,
    out: &Path,
    settle: Duration,
) -> rustolonia::Result<usize> {
    let window = (scene.build)(scope)?;
    scope.show_window(&window, false)?;
    let mut previous = String::new();
    let mut attempts = 0;
    let tree = loop {
        scope.delay_async(settle).await?;
        let tree = scope.describe_visual_tree(&window)?;
        attempts += 1;
        if tree == previous || attempts >= 10 {
            break tree;
        }
        previous = tree;
    };
    std::fs::write(out.join(format!("{}.json", scene.name)), &tree)
        .map_err(|e| rustolonia::Error::Load(e.to_string()))?;
    scope.capture_window(&window, &out.join(format!("{}.png", scene.name)))?;
    window.close()?;
    Ok(attempts)
}

fn write_run(out: &Path, core: Core, results: &[(&str, rustolonia::Result<usize>)]) {
    let mut text = format!("{{\"core\":\"{}\",\"scenes\":[", core.name());
    for (i, (name, outcome)) in results.iter().enumerate() {
        if i > 0 {
            text.push(',');
        }
        match outcome {
            Ok(attempts) => text.push_str(&format!(
                "{{\"name\":{},\"ok\":true,\"settleAttempts\":{attempts}}}",
                json_string(name)
            )),
            Err(error) => text.push_str(&format!(
                "{{\"name\":{},\"ok\":false,\"error\":{}}}",
                json_string(name),
                json_string(&error.to_string())
            )),
        }
    }
    text.push_str("]}");
    let _ = std::fs::write(out.join("run.json"), text);
}

fn json_string(s: &str) -> String {
    let mut out = String::from("\"");
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
