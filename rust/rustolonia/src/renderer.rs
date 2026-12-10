//! Choosing the renderer: an ordered list of [`Renderer`]s, the first
//! available one drawing.
//!
//! [`App::with_renderers`](crate::App::with_renderers) sets the list through the host ABI
//! (`IAvnApplication::SetRenderers`), so both cores take it, and
//! [`RENDERER_ENV_VAR`] (`RUSTOLONIA_RENDERER`) overrides it, so a tester
//! can force a renderer without rebuilding. Without either, each core draws
//! with the best renderer it has. A list that names no available renderer is
//! an error, so a list without `software` fails rather than falls back.
//!
//! - The Rust core: the Cargo features decide which renderers are built in,
//!   tiny-skia ([`Renderer::Software`]) always, and with `skia` Skia on the
//!   CPU and, in windows, on the GPU. A window that cannot get an OpenGL
//!   context draws with the next CPU renderer of the list.
//! - The .NET core always draws with Skia: `software` and `skia-cpu` select
//!   Avalonia's software mode, and `skia-gpu` its GPU modes (ANGLE EGL then
//!   WGL on Windows, GLX then EGL on X11, Metal then OpenGL on macOS). Its
//!   browser, mobile and direct-display hosts return `E_NOTIMPL`.

use crate::{Error, Result};
use std::fmt;

/// The environment variable that orders the renderers: names separated by
/// commas, such as `skia-gpu,software`. `skia` stands for
/// `skia-gpu,skia-cpu`, and `auto` for the default order. It overrides
/// [`App::with_renderers`](crate::App::with_renderers).
pub const RENDERER_ENV_VAR: &str = "RUSTOLONIA_RENDERER";

/// A renderer of the Rust core, and whether it draws on the CPU or the GPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Renderer {
    /// tiny-skia on the CPU, always built in.
    Software,
    /// Skia (NSkia) on the CPU (feature `skia`, where libnskia is built).
    SkiaCpu,
    /// Skia on the GPU through OpenGL, in windows (feature `skia`, on
    /// Windows, macOS and Linux glibc).
    SkiaGpu,
}

impl Renderer {
    /// Every renderer.
    pub const ALL: [Renderer; 3] = [Renderer::Software, Renderer::SkiaCpu, Renderer::SkiaGpu];

    /// The name [`RENDERER_ENV_VAR`] takes for this renderer.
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

    /// Whether this build can draw with it.
    pub fn is_available(self) -> bool {
        self.unavailable_reason().is_none()
    }

    /// Why this build cannot draw with it, or `None` when it can. On the
    /// Rust core: when the renderer is not compiled in for this target. On
    /// the .NET core: when its host for this target takes no renderer list,
    /// or (the static Linux musl host) has no GPU mode.
    pub fn unavailable_reason(self) -> Option<String> {
        #[cfg(feature = "rust-core")]
        {
            self.to_core().unavailable_reason()
        }
        #[cfg(not(feature = "rust-core"))]
        {
            let desktop = cfg!(any(windows, target_os = "macos", target_os = "linux"));
            if !desktop || cfg!(feature = "linux-drm") {
                Some("this .NET host takes no renderer list".into())
            } else if self.is_gpu() && cfg!(target_env = "musl") {
                Some("the static Linux musl host draws on the CPU only".into())
            } else {
                None
            }
        }
    }

    /// The renderer that drew the Rust core's last frame, or `None` before
    /// any frame (and on the .NET core).
    pub fn active() -> Option<Renderer> {
        #[cfg(feature = "rust-core")]
        {
            rustolonia_host::renderer::active().map(Renderer::from_core)
        }
        #[cfg(not(feature = "rust-core"))]
        {
            None
        }
    }

    #[cfg(feature = "rust-core")]
    fn to_core(self) -> rustolonia_host::renderer::Renderer {
        use rustolonia_host::renderer::Renderer as R;
        match self {
            Renderer::Software => R::Software,
            Renderer::SkiaCpu => R::SkiaCpu,
            Renderer::SkiaGpu => R::SkiaGpu,
        }
    }

    #[cfg(feature = "rust-core")]
    fn from_core(r: rustolonia_host::renderer::Renderer) -> Renderer {
        use rustolonia_host::renderer::Renderer as R;
        match r {
            R::Software => Renderer::Software,
            R::SkiaCpu => Renderer::SkiaCpu,
            R::SkiaGpu => Renderer::SkiaGpu,
        }
    }
}

impl fmt::Display for Renderer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl std::str::FromStr for Renderer {
    type Err = Error;

    /// One renderer by its [`name`](Renderer::name), ignoring case.
    /// `tiny-skia` is also `software`.
    fn from_str(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "software" | "tiny-skia" => Ok(Renderer::Software),
            "skia-cpu" => Ok(Renderer::SkiaCpu),
            "skia-gpu" => Ok(Renderer::SkiaGpu),
            _ => Err(Error::InvalidValue(format!(
                "unknown renderer '{value}' (expected software, skia-cpu or skia-gpu)"
            ))),
        }
    }
}

/// The list as `IAvnApplication::SetRenderers` takes it.
pub(crate) fn list_text(renderers: &[Renderer]) -> String {
    renderers
        .iter()
        .map(|r| r.name())
        .collect::<Vec<_>>()
        .join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for r in Renderer::ALL {
            assert_eq!(r.name().parse::<Renderer>().unwrap(), r);
            assert_eq!(r.to_string(), r.name());
        }
        assert_eq!(
            " Tiny-Skia ".parse::<Renderer>().unwrap(),
            Renderer::Software
        );
        assert!(
            "skia".parse::<Renderer>().is_err(),
            "a list name, not one renderer"
        );
        assert!("gpu".parse::<Renderer>().is_err());
    }

    #[test]
    fn software_is_available_on_desktops() {
        if cfg!(any(windows, target_os = "macos", target_os = "linux")) {
            assert!(Renderer::Software.is_available());
        }
    }

    #[test]
    fn lists_cross_the_abi_by_name() {
        assert_eq!(
            list_text(&[Renderer::SkiaGpu, Renderer::Software]),
            "skia-gpu,software"
        );
    }

    #[cfg(feature = "rust-core")]
    #[test]
    fn the_core_names_the_same_renderers() {
        for r in Renderer::ALL {
            assert_eq!(Renderer::from_core(r.to_core()), r);
            assert_eq!(r.to_core().name(), r.name());
            assert_eq!(r.to_core().is_gpu(), r.is_gpu());
        }
    }
}
