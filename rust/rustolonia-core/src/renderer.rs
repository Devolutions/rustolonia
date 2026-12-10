//! Which renderer draws: an ordered list of [`Renderer`]s, the first usable
//! one winning.
//!
//! The list comes from [`ENV_VAR`] (`RUSTOLONIA_RENDERER`) if it is set,
//! otherwise from [`set_renderers`], otherwise [`DEFAULT`]. It is fixed for
//! the process the first time anything draws or [`renderers`] is called.
//!
//! - A window draws with the first entry. When that is
//!   [`Renderer::SkiaGpu`] and the window gets no OpenGL context (or is
//!   transparent), it draws with the next CPU entry instead.
//! - Pixmaps (offscreen views, transparent windows, the CPU path of a
//!   window) draw with the first CPU entry, or with Skia on the CPU when the
//!   list has only [`Renderer::SkiaGpu`].
//! - Entries that are not available (not compiled in, no libnskia for the
//!   target) are skipped. A list with none available is an error:
//!   [`renderers`] reports it and the platform refuses to start, so a list
//!   without `software` fails rather than quietly drawing with tiny-skia.

use crate::canvas::Backend;
use std::fmt;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};

/// The environment variable that overrides the list: renderer names
/// separated by commas, such as `skia-gpu,software`. See [`parse_list`].
pub const ENV_VAR: &str = "RUSTOLONIA_RENDERER";

/// A renderer, and whether it draws on the CPU or the GPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Renderer {
    /// tiny-skia on the CPU, built into every target.
    Software,
    /// Skia (NSkia) on the CPU (feature `skia`, on targets with a static
    /// libnskia).
    SkiaCpu,
    /// Skia on the GPU through OpenGL, in windows (feature `skia` with
    /// `windowing`, on Windows, macOS and Linux glibc).
    SkiaGpu,
}

/// The list without [`ENV_VAR`] or [`set_renderers`]: the best renderer
/// compiled in.
pub const DEFAULT: [Renderer; 3] = [Renderer::SkiaGpu, Renderer::SkiaCpu, Renderer::Software];

impl Renderer {
    /// Every renderer.
    pub const ALL: [Renderer; 3] = [Renderer::Software, Renderer::SkiaCpu, Renderer::SkiaGpu];

    /// The name [`ENV_VAR`] takes for this renderer.
    pub const fn name(self) -> &'static str {
        match self {
            Renderer::Software => "software",
            Renderer::SkiaCpu => "skia-cpu",
            Renderer::SkiaGpu => "skia-gpu",
        }
    }

    /// Whether it draws on the GPU.
    pub const fn is_gpu(self) -> bool {
        matches!(self, Renderer::SkiaGpu)
    }

    /// The canvas that draws its pixmaps.
    pub(crate) const fn backend(self) -> Backend {
        match self {
            Renderer::Software => Backend::Software,
            Renderer::SkiaCpu | Renderer::SkiaGpu => Backend::Skia,
        }
    }

    /// Whether this build can draw with it.
    pub fn is_available(self) -> bool {
        self.unavailable_reason().is_none()
    }

    /// Why this build cannot draw with it, or `None` when it can.
    pub fn unavailable_reason(self) -> Option<String> {
        match self {
            Renderer::Software => None,
            Renderer::SkiaCpu => skia_unavailable_reason(),
            Renderer::SkiaGpu => skia_unavailable_reason().or_else(|| {
                (!cfg!(rustolonia_skia_gpu)).then(|| {
                    "Skia on the GPU needs the `windowing` feature on Windows, macOS or Linux"
                        .to_string()
                })
            }),
        }
    }

    fn from_index(i: u8) -> Option<Renderer> {
        Renderer::ALL.get(i.checked_sub(1)? as usize).copied()
    }

    fn index(self) -> u8 {
        Renderer::ALL.iter().position(|r| *r == self).unwrap_or(0) as u8 + 1
    }
}

fn skia_unavailable_reason() -> Option<String> {
    #[cfg(rustolonia_skia)]
    {
        (!crate::skia::available()).then(|| crate::skia::load_error().unwrap_or_default())
    }
    #[cfg(not(rustolonia_skia))]
    {
        Some(if cfg!(feature = "skia") {
            "this target has no static libnskia".into()
        } else {
            "built without the `skia` feature".into()
        })
    }
}

impl fmt::Display for Renderer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl std::str::FromStr for Renderer {
    type Err = String;

    /// One renderer by its [`name`](Renderer::name), ignoring case and
    /// surrounding spaces. `tiny-skia` is also `software`.
    fn from_str(s: &str) -> Result<Renderer, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "software" | "tiny-skia" => Ok(Renderer::Software),
            "skia-cpu" => Ok(Renderer::SkiaCpu),
            "skia-gpu" => Ok(Renderer::SkiaGpu),
            other => Err(format!(
                "unknown renderer '{other}' (expected software, skia, skia-cpu or skia-gpu)"
            )),
        }
    }
}

/// Parses a list of renderers: names separated by commas, in order of
/// preference. `skia` stands for `skia-gpu,skia-cpu`; `auto`, or a list
/// with no names, is [`DEFAULT`]. A renderer named twice keeps its first
/// place.
pub fn parse_list(s: &str) -> Result<Vec<Renderer>, String> {
    let mut out = Vec::new();
    for name in s.split(',').map(str::trim).filter(|n| !n.is_empty()) {
        let names: &[Renderer] = match name.to_ascii_lowercase().as_str() {
            "auto" => &DEFAULT,
            "skia" => &[Renderer::SkiaGpu, Renderer::SkiaCpu],
            _ => &[name.parse::<Renderer>()?],
        };
        for r in names {
            if !out.contains(r) {
                out.push(*r);
            }
        }
    }
    if out.is_empty() {
        out.extend(DEFAULT);
    }
    Ok(out)
}

/// The list the process draws with, once fixed.
struct Selection {
    /// The available entries of the requested list, in order; empty when
    /// `error` is set.
    usable: Vec<Renderer>,
    error: Option<String>,
}

static REQUESTED: Mutex<Option<Vec<Renderer>>> = Mutex::new(None);
static SELECTION: OnceLock<Selection> = OnceLock::new();
/// The renderer of the last frame ([`Renderer::index`]), 0 before any.
static ACTIVE: AtomicU8 = AtomicU8::new(0);
static LOGGED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Sets the list from code. [`ENV_VAR`] still overrides it, so a tester can
/// force a renderer without rebuilding. Fails when the list is empty, has
/// no renderer this build can use, or is already fixed (something has
/// drawn).
pub fn set_renderers(list: &[Renderer]) -> Result<(), String> {
    if SELECTION.get().is_some() {
        return Err("the renderers are already chosen: set them before anything draws".into());
    }
    if list.is_empty() {
        return Err("the renderer list is empty".into());
    }
    if !list.iter().any(|r| r.is_available()) {
        return Err(none_available(list));
    }
    *REQUESTED.lock().unwrap_or_else(|e| e.into_inner()) = Some(list.to_vec());
    Ok(())
}

/// Whether the list is fixed: something has drawn or [`renderers`] was
/// called, so [`set_renderers`] fails.
pub fn is_fixed() -> bool {
    SELECTION.get().is_some()
}

fn none_available(list: &[Renderer]) -> String {
    let reasons: Vec<String> = list
        .iter()
        .map(|r| format!("{r}: {}", r.unavailable_reason().unwrap_or_default()))
        .collect();
    format!(
        "no renderer of the list is available ({})",
        reasons.join("; ")
    )
}

fn selection() -> &'static Selection {
    SELECTION.get_or_init(|| {
        let requested = match std::env::var(ENV_VAR) {
            Ok(v) => parse_list(&v).map_err(|e| format!("{ENV_VAR}={v}: {e}")),
            Err(_) => Ok(REQUESTED
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
                .unwrap_or_else(|| DEFAULT.to_vec())),
        };
        let requested = match requested {
            Ok(list) => list,
            Err(error) => {
                return Selection {
                    usable: Vec::new(),
                    error: Some(error),
                }
            }
        };
        let usable: Vec<Renderer> = requested
            .iter()
            .copied()
            .filter(|r| r.is_available())
            .collect();
        if usable.is_empty() {
            return Selection {
                usable,
                error: Some(none_available(&requested)),
            };
        }
        for r in requested.iter().filter(|r| !r.is_available()) {
            log_once(format!(
                "{r} is unavailable, skipped: {}",
                r.unavailable_reason().unwrap_or_default()
            ));
        }
        Selection {
            usable,
            error: None,
        }
    })
}

/// The renderers the process draws with: the available entries of the
/// list, in order. Fixes the list. An error when the list names no
/// available renderer or [`ENV_VAR`] does not parse; drawing then uses
/// tiny-skia, but the platform refuses to start.
pub fn renderers() -> Result<&'static [Renderer], String> {
    let s = selection();
    match &s.error {
        Some(e) => Err(e.clone()),
        None => Ok(&s.usable),
    }
}

/// The canvas that draws pixmaps: the first CPU entry, or Skia when the
/// list has only Skia on the GPU.
pub(crate) fn cpu_backend() -> Backend {
    let list = renderers().unwrap_or(&[Renderer::Software]);
    list.iter()
        .find(|r| !r.is_gpu())
        .or(list.first())
        .map_or(Backend::Software, |r| r.backend())
}

/// Whether windows should try Skia on the GPU: it comes before every CPU
/// entry of the list.
pub fn windows_use_gpu() -> bool {
    renderers()
        .ok()
        .and_then(|list| list.first())
        .is_some_and(|r| r.is_gpu())
}

/// The renderer that drew the last frame (a window's, or a pixmap's), or
/// `None` before any frame.
pub fn active() -> Option<Renderer> {
    Renderer::from_index(ACTIVE.load(Ordering::Relaxed))
}

/// Records the renderer of a frame.
pub(crate) fn drew_with(r: Renderer) {
    ACTIVE.store(r.index(), Ordering::Relaxed);
}

/// Reports a fallback on standard error, once per message.
pub(crate) fn log_once(message: String) {
    let mut logged = LOGGED.lock().unwrap_or_else(|e| e.into_inner());
    if !logged.contains(&message) {
        eprintln!("[rustolonia-core] {message}");
        logged.push(message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_parse_in_order() {
        use Renderer::*;
        assert_eq!(parse_list("software").unwrap(), [Software]);
        assert_eq!(parse_list(" Tiny-Skia ").unwrap(), [Software]);
        assert_eq!(parse_list("skia").unwrap(), [SkiaGpu, SkiaCpu]);
        assert_eq!(
            parse_list("skia-cpu, software").unwrap(),
            [SkiaCpu, Software]
        );
        assert_eq!(
            parse_list("software,skia").unwrap(),
            [Software, SkiaGpu, SkiaCpu]
        );
        assert_eq!(parse_list("skia-gpu,skia").unwrap(), [SkiaGpu, SkiaCpu]);
        assert_eq!(parse_list("auto").unwrap(), DEFAULT);
        assert_eq!(parse_list(" , ").unwrap(), DEFAULT);
        assert!(parse_list("vulkan").is_err());
        assert!(parse_list("gpu").is_err());
    }

    #[test]
    fn names_round_trip() {
        for r in Renderer::ALL {
            assert_eq!(r.name().parse::<Renderer>().unwrap(), r);
            assert_eq!(Renderer::from_index(r.index()), Some(r));
        }
        assert_eq!(Renderer::from_index(0), None);
    }

    #[test]
    fn lists_without_a_usable_renderer_are_refused() {
        assert!(set_renderers(&[]).is_err());
        if !Renderer::SkiaCpu.is_available() {
            assert!(set_renderers(&[Renderer::SkiaGpu, Renderer::SkiaCpu]).is_err());
        }
    }

    #[test]
    fn software_is_always_available() {
        assert!(Renderer::Software.is_available());
        assert_eq!(
            Renderer::SkiaCpu.is_available(),
            cfg!(rustolonia_skia) && Renderer::SkiaCpu.unavailable_reason().is_none()
        );
        if !Renderer::SkiaCpu.is_available() {
            assert!(!Renderer::SkiaGpu.is_available());
        }
    }
}
