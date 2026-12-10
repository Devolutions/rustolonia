//! Choosing the renderer of the Rust core: an ordered list of [`Renderer`]s,
//! the first available one drawing.
//!
//! The Cargo features decide which renderers are built in: tiny-skia
//! ([`Renderer::Software`]) always, and with `skia` Skia on the CPU and, in
//! windows, on the GPU. At run time, [`App::with_renderers`] sets the list,
//! and [`RENDERER_ENV_VAR`] (`RUSTOLONIA_RENDERER`) overrides it, so a
//! tester can force a renderer without rebuilding. Without either, the core
//! draws with the best renderer built in: `skia-gpu`, `skia-cpu`, then
//! `software`.
//!
//! A window that cannot get an OpenGL context draws with the next CPU
//! renderer of the list. A list that names no available renderer is an
//! error, so a list without `software` fails rather than draws with
//! tiny-skia.
//!
//! The .NET core draws with Avalonia's own renderer and does not take a
//! list: [`App::with_renderers`] returns `E_NOTIMPL` there.

use crate::{App, Error, Result};
#[cfg(not(feature = "rust-core"))]
use rustolonia_sys as sys;
use std::fmt;

/// The environment variable that orders the renderers: names separated by
/// commas, such as `skia-gpu,software`. `skia` stands for
/// `skia-gpu,skia-cpu`, and `auto` for the default order. It overrides
/// [`App::with_renderers`].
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

    /// Whether this build can draw with it: the Rust core is compiled in,
    /// and so is the renderer, for this target.
    pub fn is_available(self) -> bool {
        self.unavailable_reason().is_none()
    }

    /// Why this build cannot draw with it, or `None` when it can.
    pub fn unavailable_reason(self) -> Option<String> {
        #[cfg(feature = "rust-core")]
        {
            self.to_core().unavailable_reason()
        }
        #[cfg(not(feature = "rust-core"))]
        {
            Some("the .NET core draws with Avalonia's own renderer".into())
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

impl App {
    /// Orders the renderers the Rust core draws with, before the
    /// application starts: the first available one draws, and a window
    /// without an OpenGL context draws with the next CPU one.
    /// [`RENDERER_ENV_VAR`], if set, overrides this list.
    ///
    /// Fails when the list is empty, names no renderer this build can use,
    /// or something has already drawn. The .NET core returns `E_NOTIMPL`.
    pub fn with_renderers(self, renderers: &[Renderer]) -> Result<Self> {
        #[cfg(feature = "rust-core")]
        {
            let list: Vec<_> = renderers.iter().map(|r| r.to_core()).collect();
            rustolonia_host::renderer::set_renderers(&list).map_err(Error::InvalidValue)?;
            Ok(self)
        }
        #[cfg(not(feature = "rust-core"))]
        {
            let _ = renderers;
            Err(sys::Error(sys::E_NOTIMPL).into())
        }
    }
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
    fn software_is_available_on_the_rust_core_only() {
        assert_eq!(
            Renderer::Software.is_available(),
            cfg!(feature = "rust-core")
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
